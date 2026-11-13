"""Shared bounded-client whole-intent read comparison; default is functional only.

SQL uses typed tables, ordinary predicate/order indexes, and one compiled CTE
statement per whole request. No client-side relational join is imposed on SQL.
"""
import argparse
import hashlib
import json
import pathlib
import sqlite3
import subprocess
import sys
import time

repo = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(repo / "harness"))
from flashdb_harness.native_session import NativeSession
from flashdb_harness.native_postgres import native_postgres
from flashdb_harness.read_request_sql import execute as read_sql, quote, compile_request
from flashdb_harness.session_pacer import Limits, run

parser = argparse.ArgumentParser()
parser.add_argument("--rows", type=int, default=2048)
parser.add_argument("--payload", type=int, default=512)
parser.add_argument("--requests", type=int, default=8)
parser.add_argument("--rps", type=float, default=10)
parser.add_argument("--output", type=pathlib.Path)
parser.add_argument("--export-only", action="store_true")
args = parser.parse_args()
assert 256 <= args.rows <= 100_000 and args.rows % 256 == 0
assert 0 <= args.payload <= 8192 and 1 <= args.requests <= 100_000 and args.rps > 0
root = pathlib.Path(__file__).parent / ("session-comparison-" + str(time.time_ns()))
root.mkdir()
output = args.output or root / "result.json"
exe, create = repo / "target/release/flashdb-session.exe", repo / "target/release/flashdb-db.exe"
schema = {"version": 1, "entities": {
    "Group": {"fields": {"tenant": {"type": "text"}, "group": {"type": "integer"}},
              "unique": {"group": ["group"]}},
    "Row": {"fields": {"n": {"type": "integer"}, "group": {"type": "integer"},
                       "payload": {"type": "text"}}, "unique": {"n": ["n"]}}}}
catalog = {entity: {field: {"integer": "BIGINT", "text": "TEXT"}[spec["type"]]
                    for field, spec in definition["fields"].items()}
           for entity, definition in schema["entities"].items()}
(root / "schema.json").write_text(json.dumps(schema), encoding="utf-8")


def request(index):
    return {"version": 1, "params": {"tenant": "T" + str(index % 64)}, "blocks": {
        "groups": {"find": {"entity": "Group", "where": {"tenant": {"param": "tenant"}},
                             "select": ["group"], "order_by": ["group"], "limit": 4}},
        "rows": {"needs": ["groups"], "find": {"entity": "Row", "join": {
            "from": "groups", "on": {"group": "group"}}, "select": ["n"],
            "order_by": ["n"], "limit": 1000}}}}


def seeds():
    for group in range(256):
        yield "Group", {"tenant": "T" + str(group // 4), "group": group}
    for n in range(args.rows):
        yield "Row", {"n": n, "group": n % 256, "payload": "x" * args.payload}


expected = [{"groups": [{"group": group} for group in range(tenant * 4, tenant * 4 + 4)],
             "rows": [{"n": n} for n in range(args.rows) if (n % 256) // 4 == tenant][:1000]}
            for tenant in range(64)]
sqlite_sql,sqlite_parameters=compile_request(request(0),"sqlite",catalog)
postgres_sql,postgres_parameters=compile_request(request(0),"postgres",catalog)
assert len(sqlite_parameters)==len(postgres_parameters)==1
case={"request":request(0),"sqlite_sql":sqlite_sql,
      "postgres_sql":postgres_sql.replace("%s","$1"),"expected":expected,
      "rows":args.rows,"payload_bytes":args.payload}
(root/"case.json").write_text(json.dumps(case),encoding="utf-8")
if args.export_only:
    print(json.dumps({"root":str(root.resolve()),"case":str((root/"case.json").resolve())}))
    raise SystemExit(0)
records = []


def measure(name, execute, abort, diagnostics):
    digest = hashlib.sha256()
    initial = diagnostics()

    def verify(indices, results):
        for index, result in zip(indices, results):
            assert result == expected[index % 64], (name, index, result)
            digest.update(json.dumps(result, sort_keys=True, separators=(",", ":")).encode())

    record = run([i * 1_000_000 / args.rps for i in range(args.requests)],
                 (request(i) for i in range(args.requests)), execute,
                 limits=Limits(batch=1), abort=abort, on_results=verify)
    record.update(name=name, result_sha256=digest.hexdigest(), initial_diagnostics=initial,
                  diagnostics=diagnostics())
    records.append(record)
    assert record["failure"] is None, record


for name, options in [("native-disabled", ["--no-adaptation"]),
                      ("native-ram", ["--no-disk-adaptation"]),
                      ("native-disk", ["--ram-budget=0"]), ("native-adaptive", [])]:
    instance = root / name
    subprocess.run([str(create), "create-btree", str(instance), str(root / "schema.json")],
                   check=True, capture_output=True, timeout=60)
    with NativeSession(exe, instance, root / (name + ".stderr"), *options) as session:
        batch, ready = [], []
        # Bounded seed staging; 4 KiB benchmark rows also fit well below the
        # 64 KiB atomic-input limit at four rows per request.
        for entity, row in seeds():
            batch.append({"op": "insert", "entity": entity, "row": row})
            if len(batch) == 4:
                ready.append({"mutations": batch})
                batch = []
                if len(ready) == 16:
                    result=session.call({"op":"batch","requests":ready})
                    assert all(item["main"]["status"]=="committed" for item in result["requests"])
                    ready=[]
        assert not batch
        if ready:
            result=session.call({"op":"batch","requests":ready})
            assert all(item["main"]["status"]=="committed" for item in result["requests"])
        measure(name, lambda requests: [session.call({"op": "read", "request": r})["blocks"]
                                        for r in requests], session.abort,
                lambda: session.call({"op": "inspect"}))


def seed_sql(connection, dialect):
    placeholder = "?" if dialect == "sqlite" else "%s"
    identity = "INTEGER PRIMARY KEY" if dialect == "sqlite" else "BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY"
    tx = connection if dialect == "sqlite" else connection.transaction()
    with tx:
        for entity, definition in schema["entities"].items():
            columns = ["_handle " + identity]
            columns += [quote(field) + " " + catalog[entity][field] + " NOT NULL" for field in definition["fields"]]
            columns += ["UNIQUE (" + ",".join(map(quote, fields)) + ")" for fields in definition["unique"].values()]
            connection.execute("CREATE TABLE " + quote(entity) + " (" + ",".join(columns) + ")")
        for entity, row in seeds():
            columns = list(schema["entities"][entity]["fields"])
            sql = "INSERT INTO " + quote(entity) + " (" + ",".join(map(quote, columns)) + ") VALUES (" + ",".join([placeholder] * len(columns)) + ")"
            connection.execute(sql, tuple(row[field] for field in columns))
        connection.execute('CREATE INDEX groups_tenant ON "Group" (tenant,"group")')
        connection.execute('CREATE INDEX rows_group ON "Row" ("group",n)')
    connection.execute("ANALYZE" if dialect == "sqlite" else "VACUUM (ANALYZE)")


with sqlite3.connect(root / "sqlite.db", check_same_thread=False) as connection:
    assert connection.execute("PRAGMA journal_mode=WAL").fetchone()[0] == "wal"
    connection.execute("PRAGMA synchronous=FULL")
    connection.execute("PRAGMA cache_size=-32768")
    seed_sql(connection, "sqlite")
    settings = {key: connection.execute("PRAGMA " + key).fetchone()[0] for key in
                ("journal_mode", "synchronous", "wal_autocheckpoint", "cache_size")}
    assert settings["wal_autocheckpoint"] == 1000 and settings["synchronous"] == 2
    measure("sqlite", lambda requests: [read_sql(connection, r, "sqlite", catalog) for r in requests],
            connection.interrupt, lambda: {"settings": settings, "version": sqlite3.sqlite_version})

import psycopg
with native_postgres(data_directory=root/"pgdata") as config:
    database = "flashdb_session_" + str(time.time_ns())
    with psycopg.connect(dbname="postgres", **config) as admin:
        admin.execute("CREATE DATABASE " + quote(database))
        try:
            with psycopg.connect(dbname=database, **config) as connection:
                seed_sql(connection, "postgres")
                settings = {key: connection.execute("SHOW " + key).fetchone()[0] for key in
                            ("server_version", "fsync", "synchronous_commit", "shared_buffers", "work_mem")}
                measure("postgres", lambda requests: [read_sql(connection, r, "postgres", catalog) for r in requests],
                        connection.cancel, lambda: {"settings": settings})
        finally:
            admin.execute("DROP DATABASE " + quote(database))

all_accepted = all(r["accepted"] == args.requests and r["completed"] == args.requests for r in records)
if all_accepted:
    assert len({r["result_sha256"] for r in records}) == 1
result = {"scope": "shared bounded-client functional whole-intent comparison",
          "timing_valid_for_performance_claim": False, "goal_complete": False,
          "all_accepted": all_accepted, "rows": args.rows, "payload_bytes": args.payload,
          "requests": args.requests, "rps": args.rps, "arms": records,
          "native_session_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
          "source_sha256": hashlib.sha256(pathlib.Path(__file__).read_bytes()).hexdigest(),
          "support_source_sha256": {str(path.relative_to(repo)):hashlib.sha256(path.read_bytes()).hexdigest()
              for path in [repo/"harness/flashdb_harness"/(name+".py") for name in
                  ("session_pacer","native_session","read_request_sql","native_postgres")]},
          "note": "No host quiet gate, paired randomization, repetition or engine/client resource separation yet."}
output.write_text(json.dumps(result, indent=2), encoding="utf-8")
print(json.dumps({"result": str(output), "all_accepted": all_accepted, "arms": [r["name"] for r in records]}))
