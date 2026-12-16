"""Single-client durable server-priced orders in explicitly sized ready groups."""
import argparse
import contextlib
import hashlib
import itertools
import json
import pathlib
import sqlite3
import subprocess
import sys
import tempfile
import time

import psycopg

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "harness"))
from flashdb_harness.native_session import NativeSession
from flashdb_harness.priced_order_sql import (
    FIELDS, create, execute_postgres, execute_sqlite, normalize_native, params as validate_params,
)

PROGRAM = json.loads((ROOT / "examples/server-priced-order.json").read_text())
PRODUCTS = [("A", 125, 1000000), ("B", 240, 1000000)]


def workload(n):
    state = {k: [] for k in FIELDS}
    orders = []
    stock = 1000000
    for i in range(n):
        number = f"W-{i}"
        reject = i % 16 == 15
        items = [("A", 2), ("B", 3), ("A", 1000000 if reject else 1)]
        params = dict(order_no=number, lines=[dict(sku=s, qty=q) for s, q in items])
        if reject:
            state["Rejected"].append(dict(order_no=number, stock_seen=stock))
            expected = dict(status="condition_failed", returned=dict(order=[], lines=[]))
        else:
            stock -= 3
            order = dict(order_no=number, total=1095)
            lines = [dict(line_no=j, sku=s, qty=q, unit_price=p, total=t)
                     for j, (s, q, p, t) in enumerate(
                         [("A", 2, 125, 250), ("B", 3, 240, 720), ("A", 1, 125, 125)])]
            state["Order"].append(order)
            state["Line"].extend(dict(line, order_no=number) for line in lines)
            expected = dict(status="committed", returned=dict(order=[order], lines=lines))
        orders.append((params, expected))
    state["Product"] = [dict(sku=s, price=p, stock=stock) for s, p, _ in PRODUCTS]
    return orders, state


def canonical(state):
    return {k: sorted(json.dumps(row, sort_keys=True) for row in rows)
            for k, rows in state.items()}


def snapshot(client, native):
    state = {}
    for entity, fields in FIELDS.items():
        names = [*fields, "_ref"]
        if native:
            find = dict(entity=entity, select=names, order_by=["_ref"], limit=1000)
            find["after"] = {"param": "cursor"}
            state[entity] = []
            cursor = None
            while True:
                request = dict(version=1, params={"cursor": cursor}, blocks={"q": dict(find=find)})
                result = client.call(dict(op="read", request=request))
                page = result["blocks"]["q"]
                if page and state[entity] and page[0]["_ref"] <= state[entity][-1]["_ref"]:
                    raise ValueError("snapshot failed to advance")
                state[entity].extend(page)
                cursor = result.get("continuations", {}).get("q")
                if cursor is None:
                    break
                if not page:
                    raise ValueError("empty snapshot page with continuation")
        else:
            columns = ", ".join([*(f'"{f}"' for f in fields), "_handle"])
            state[entity] = [dict(zip(names, row)) for row in
                             client.execute(f'SELECT {columns} FROM "{entity}"')]
    ids = {row["_ref"]: row["order_no"] for row in state["Order"]}
    for row in state["Line"]:
        row["order_no"] = ids[row.pop("order_ref")]
    for rows in state.values():
        for row in rows:
            del row["_ref"]
    return canonical(state)


def measure(orders, execute, execute_batch, batch, schedule):
    if schedule is not None:
        return schedule(orders, execute, execute_batch)
    times = []
    for start in range(0, len(orders), batch):
        chunk = orders[start:start+batch]
        begin = time.perf_counter_ns()
        actual = [execute(chunk[0][0])] if batch == 1 else execute_batch(chunk)
        times.append(time.perf_counter_ns() - begin)
        if actual != [expected for _, expected in chunk]:
            raise ValueError(f"business mismatch at {start}")
    return times


def flashdb(path, binaries, orders, batch=1, resources=False, *, schedule=None):
    schema = ROOT / "examples/server-priced-order-schema.json"
    subprocess.run([binaries/"flashdb-db", "create", path, schema], check=True,
                   capture_output=True, timeout=60)

    def session():
        return NativeSession(binaries/"flashdb-session", path, path.parent/"stderr")

    with session() as client:
        mutations = [dict(op="insert", entity="Product", row=dict(sku=s, price=p, stock=n))
                     for s, p, n in PRODUCTS]
        seed = client.call(dict(op="atomic", request=dict(mutations=mutations)))
        if seed["main"]["status"] != "committed":
            raise ValueError(seed)

        def execute(params):
            result = client.call(dict(op="atomic", request=dict(PROGRAM, params=params)))
            return normalize_native(result)

        before = client.call({"op": "inspect"})["physical"]["authoritative_commit_ns"]
        if resources:
            from linux_cost import Observation
            observation = Observation(path, "flashdb", client)
        def execute_batch(chunk):
            result = client.call(dict(op="batch", requests=[dict(PROGRAM, params=p) for p, _ in chunk]))
            if result["durability_groups"] != 1:
                raise ValueError("unexpected durability group count")
            return [normalize_native(row) for row in result["requests"]]

        times = measure(orders, execute, execute_batch, batch, schedule)
        costs = observation.finish() if resources else None
        settings = client.call({"op": "inspect"})["physical"]
        if resources:
            settings["costs"] = costs
        settings["timed_commit_ns"] = settings["authoritative_commit_ns"] - before
    with session() as client:
        return times, settings, snapshot(client, True)


def sql(path, engine, orders, pg, batch=1, resources=False, *, schedule=None):
    sqlite = engine == "sqlite"
    if not sqlite:
        with psycopg.connect(**pg, autocommit=True) as admin:
            admin.execute(f'CREATE DATABASE "{path.name}"')

    def connect():
        if sqlite:
            return contextlib.closing(sqlite3.connect(path))
        return psycopg.connect(**dict(pg, dbname=path.name), autocommit=True)

    with connect() as client:
        create(client, engine)
        if sqlite:
            client.execute("PRAGMA journal_mode=WAL")
            client.execute("PRAGMA synchronous=FULL")
            client.execute("PRAGMA foreign_keys=ON")
            client.executemany('INSERT INTO "Product"(sku,price,stock) VALUES(?,?,?)', PRODUCTS)
            client.commit()
            settings = {k: client.execute("PRAGMA " + k).fetchone()[0] for k in
                        ["journal_mode", "synchronous", "foreign_keys", "wal_autocheckpoint", "cache_size"]}
            settings["version"] = sqlite3.sqlite_version
            if (settings["journal_mode"], settings["synchronous"], settings["foreign_keys"]) != ("wal", 2, 1):
                raise ValueError(settings)

            def execute(params):
                with client:
                    client.execute("BEGIN IMMEDIATE")
                    return execute_sqlite(client, params)
        else:
            for row in PRODUCTS:
                client.execute('INSERT INTO "Product"(sku,price,stock) VALUES(%s,%s,%s)', row)
            settings = {k: client.execute("SHOW " + k).fetchone()[0] for k in
                        ["server_version", "shared_buffers", "fsync", "synchronous_commit", "full_page_writes"]}
            if any(settings[k] != "on" for k in ["fsync", "synchronous_commit", "full_page_writes"]):
                raise ValueError(settings)

            def execute(params):
                return execute_postgres(client, params)

        if resources:
            from linux_cost import Observation
            observation = Observation(path, engine, client)
        def execute_batch(chunk):
            if sqlite:
                with client:
                    client.execute("BEGIN IMMEDIATE")
                    actual = [execute_sqlite(client, p) for p, _ in chunk]
            else:
                with client.transaction():
                    with client.pipeline():
                        cursors = []
                        for p, _ in chunk:
                            number, lines = validate_params(p)
                            cursors.append(client.execute(
                                "SELECT flashdb_priced_order(%s,%s::jsonb)",
                                (number, json.dumps(lines)), prepare=True))
                    actual = [cursor.fetchone()[0] for cursor in cursors]
            return actual

        times = measure(orders, execute, execute_batch, batch, schedule)
        if resources:
            settings["costs"] = observation.finish()
    with connect() as client:
        return times, settings, snapshot(client, False)


@contextlib.contextmanager
def cluster(root, pg_bin):
    data = root/"data"
    subprocess.run([pg_bin/"initdb", "-D", data, "-A", "trust", "--locale=C", "-E", "UTF8"],
                   check=True, stdout=sys.stderr, timeout=120)
    # Private 0700 temporary directory, Unix sockets only.
    with (data/"postgresql.conf").open("a") as conf:
        conf.write("\nlisten_addresses = ''\nunix_socket_directories = '" +
                   str(root).replace("'", "''") + "'\n")
    ctl = [pg_bin/"pg_ctl", "-D", data, "-w"]
    subprocess.run([*ctl, "-l", root/"pg.log", "start"], check=True, stdout=sys.stderr)
    try:
        yield dict(host=str(root), dbname="postgres", port=5432)
    finally:
        subprocess.run([*ctl, "-m", "fast", "stop"], check=True, stdout=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ["bin-dir", "pg-bin", "work"]:
        parser.add_argument("--" + key, required=True, type=pathlib.Path)
    parser.add_argument("--smoke", action="store_true")
    parser.add_argument("--resources", action="store_true", help="Linux process and file observations")
    parser.add_argument("--batch", type=int, choices=(1, 4, 16), default=1)
    args = parser.parse_args()
    orders, expected = workload(16 if args.smoke else 256)
    schedules = list(itertools.permutations(["flashdb", "sqlite", "postgres"]))
    with tempfile.TemporaryDirectory(dir=args.work.resolve()) as tmp:
        root = pathlib.Path(tmp)
        with cluster(root, args.pg_bin) as pg:
            for i, schedule in enumerate(schedules[:1] if args.smoke else schedules):
                for engine in schedule:
                    path = root/f"{engine}_{i}"
                    if engine == "flashdb":
                        result = flashdb(path, args.bin_dir, orders, args.batch, args.resources)
                    else:
                        result = sql(path, engine, orders, pg, args.batch, args.resources)
                    times, settings, actual = result
                    if actual != canonical(expected):
                        raise ValueError(f"{engine} state mismatch")
                    digest = hashlib.sha256(json.dumps(actual, sort_keys=True).encode()).hexdigest()
                    print(json.dumps(dict(engine=engine, round=i, batch=args.batch, settings=settings,
                                          ns=times, state_sha256=digest)), flush=True)


if __name__ == "__main__":
    main()
