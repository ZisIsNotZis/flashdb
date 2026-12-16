"""Client-visible ordered lookup of 50 orders, including response decoding."""
import argparse
import contextlib
import copy
import json
import os
from pathlib import Path
import shutil
import sqlite3
import sys
import tempfile
import time

import psycopg

from measure_steady import QUERY, seed_instance

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/"priced-order"))
from compare import NativeSession, cluster

ARMS = ("default", "ram", "sqlite", "postgres")
QUERY_SQL = 'SELECT order_no,customer_id FROM orders WHERE customer_id={} ORDER BY order_no LIMIT 100'
ROWS = [(f"O{i}", f"C{i%100}", "open", "[]") for i in range(5000)]


def seed_sql(client, sqlite):
    client.execute("CREATE TABLE orders (id INTEGER PRIMARY KEY, order_no TEXT NOT NULL UNIQUE,"
                   " customer_id TEXT NOT NULL, status TEXT NOT NULL, lines " +
                   ("TEXT" if sqlite else "JSONB") + " NOT NULL)")
    marker = "?" if sqlite else "%s"
    with contextlib.closing(client.cursor()) as cursor:
        cursor.executemany("INSERT INTO orders VALUES (" + ",".join([marker]*5) + ")",
                           [(i,*row) for i,row in enumerate(ROWS)])
    client.commit()
    start = time.perf_counter_ns()
    client.execute("CREATE INDEX customer_orders ON orders(customer_id,order_no)")
    client.commit()
    build = time.perf_counter_ns()-start
    if not sqlite:
        client.autocommit = True
    client.execute("ANALYZE" if sqlite else "VACUUM ANALYZE orders")
    return build


def run(client, arm, keys):
    native = arm in ("default", "ram")
    sqlite = arm == "sqlite"
    sql = QUERY_SQL.format("?" if sqlite else "%s")
    if native:
        client.call(dict(op="inspect"))
    else:
        client.execute("SELECT 1").fetchone()
    times, paths = [], []
    query = copy.deepcopy(QUERY)
    answers = {key: sorted((n,c) for n,c,_,_ in ROWS if c == key) for key in set(keys)}
    for key in keys:
        expected = answers[key]
        query["request"]["blocks"]["q"]["find"]["where"]["customer_id"]["value"] = key
        start = time.perf_counter_ns()
        if native:
            result = client.call(query)
            rows = [(r["order_no"],r["customer_id"]) for r in result["blocks"]["q"]]
        elif sqlite:
            rows = client.execute(sql, (key,)).fetchall()
        else:
            rows = client.execute(sql, (key,), prepare=True).fetchall()
        times.append(time.perf_counter_ns()-start)
        if rows != expected:
            raise ValueError((arm, key, rows[:2]))
        if native:
            paths.append(result["work"]["q"]["access_path"])
    if native:
        plan = client.call(dict(op="inspect"))["physical"]
    else:
        prefix = "EXPLAIN QUERY PLAN " if sqlite else "EXPLAIN "
        plan = client.execute(prefix+sql, ("C7",)).fetchall()
    return dict(ns=times, plan=plan, paths=paths)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["bin-dir","pg-bin","work"]:
        parser.add_argument("--"+name, type=Path, required=True)
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=args.work.resolve()) as tmp:
        root = Path(tmp)
        seed = seed_instance(args.bin_dir, root/"seed", len(ROWS), root)
        with cluster(root, args.pg_bin) as pg:
            builds = {}
            with contextlib.closing(sqlite3.connect(root/"sql.db")) as db:
                db.execute("PRAGMA journal_mode=WAL")
                builds["sqlite"] = seed_sql(db, True)
            with psycopg.connect(**pg) as db:
                builds["postgres"] = seed_sql(db, False)
            for r in range(1 if args.smoke else 4):
                for case in ("fixed","varying"):
                    keys = ["C7" if case=="fixed" else f"C{(7+37*i)%100}"
                            for i in range(8 if args.smoke else 160)]
                    for position in range(4):
                        arm = ARMS[(position+r)%4]
                        if arm == "sqlite":
                            ctx = contextlib.closing(sqlite3.connect(root/"sql.db"))
                        elif arm == "postgres":
                            ctx = psycopg.connect(**pg, autocommit=True)
                        else:
                            path = root/f"{case}_{r}_{arm}"
                            shutil.copytree(seed,path)
                            flags = ["--no-disk-adaptation"] if arm=="ram" else []
                            ctx = NativeSession(args.bin_dir/"flashdb-session",path,root/"stderr",*flags)
                        with ctx as client:
                            load = os.getloadavg()
                            result = run(client,arm,keys)
                        print(json.dumps(dict(arm=arm, case=case, round=r, position=position,
                                              load=load, index_build_ns=builds.get(arm), **result)),
                              flush=True)


if __name__ == "__main__":
    main()
