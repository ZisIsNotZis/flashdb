"""Native Rust API floor experiment using the exact same frozen read case.

Uses ordinary typed SQL tables/indexes and cached prepared statements. This is
single-caller service analysis, not an open-loop capacity verdict.
"""
import argparse
import hashlib
import json
import os
import pathlib
import shutil
import sqlite3
import subprocess
import sys

import _sqlite3
import psycopg

repo=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(repo/"harness"))
from flashdb_harness.logical_model_sql import LogicalSQL
from flashdb_harness.native_session import NativeSession
from flashdb_harness.native_postgres import native_postgres
from flashdb_harness.read_request_sql import quote

parser=argparse.ArgumentParser()
parser.add_argument("--rows",type=int,default=2048)
parser.add_argument("--payload",type=int,default=512)
parser.add_argument("--count",type=int,default=256)
args=parser.parse_args()
assert 1<=args.count<=100_000
export=subprocess.run([sys.executable,str(pathlib.Path(__file__).with_name("compare-session-reads.py")),"--export-only","--rows",str(args.rows),"--payload",str(args.payload)],capture_output=True,text=True,check=True,timeout=60)
root=pathlib.Path(json.loads(export.stdout)["root"])
case=json.loads((root/"case.json").read_text())
schema=json.loads((root/"schema.json").read_text())
session=repo/"target/release/flashdb-session.exe"
creator=repo/"target/release/flashdb-db.exe"
probe=repo/"target/release/flashdb-direct-read-probe.exe"
sqlite_library=pathlib.Path(_sqlite3.__file__).parent/"sqlite3.dll"
count=args.count

def rows():
    for tenant,expected in enumerate(case["expected"]):
        for group in expected["groups"]:
            yield "Group",{"tenant":"T"+str(tenant),"group":group["group"]}
    for n in range(case["rows"]):
        yield "Row",{"n":n,"group":n%256,"payload":"x"*case["payload_bytes"]}

subprocess.run([str(creator),"create-btree",str(root/"base-native"),str(root/"schema.json")],capture_output=True,check=True,timeout=60)
with NativeSession(session,root/"base-native",root/"seed.stderr") as native:
    request=[];ready=[]
    for entity,row in rows():
        request.append({"op":"insert","entity":entity,"row":row})
        if len(request)==4:
            ready.append({"mutations":request});request=[]
        if len(ready)==16:
            result=native.call({"op":"batch","requests":ready})
            assert all(r["main"]["status"]=="committed" for r in result["requests"])
            ready=[]
    assert not request
    if ready:
        result=native.call({"op":"batch","requests":ready})
        assert all(r["main"]["status"]=="committed" for r in result["requests"])

records=[]
def run(config):
    config.update(case=str(root/"case.json"),count=count)
    path=root/(config["backend"]+"-"+config.get("mode","")+".json")
    path.write_text(json.dumps(config),encoding="utf-8")
    result=subprocess.run([str(probe),str(path)],capture_output=True,text=True,encoding="utf-8",timeout=300)
    (root/(path.stem+"-process.json")).write_text(json.dumps({"exit_code":result.returncode,"stdout":result.stdout,"stderr":result.stderr},indent=2),encoding="utf-8")
    assert result.returncode==0,(result.returncode,result.stderr)
    record=json.loads(result.stdout)
    records.append(record)
    (root/(path.stem+"-result.json")).write_text(json.dumps(record,indent=2),encoding="utf-8")

for mode in ("disabled","ram","disk","adaptive","cost"):
    database=root/("native-"+mode)
    shutil.copytree(root/"base-native",database)
    run({"backend":"native","mode":mode,"database":str(database)})

def seed_sql(connection,dialect):
    model=LogicalSQL(connection,schema,dialect);model.create()
    tx=connection if dialect=="sqlite" else connection.transaction()
    placeholder="?" if dialect=="sqlite" else "%s"
    with tx:
        for entity,row in rows():
            fields=list(schema["entities"][entity]["fields"])
            connection.execute("INSERT INTO "+quote(entity)+" ("+",".join(map(quote,fields))+") VALUES ("+",".join([placeholder]*len(fields))+")",tuple(row[f] for f in fields))
        connection.execute('CREATE INDEX groups_tenant ON "Group" (tenant,"group")')
        connection.execute('CREATE INDEX rows_group ON "Row" ("group",n)')
    connection.execute("ANALYZE" if dialect=="sqlite" else "VACUUM (ANALYZE)")

sqlite_path=root/"sqlite.db"
with sqlite3.connect(sqlite_path) as connection:
    connection.execute("PRAGMA journal_mode=WAL")
    connection.execute("PRAGMA synchronous=FULL")
    seed_sql(connection,"sqlite")
run({"backend":"sqlite","database":str(sqlite_path),"library":str(sqlite_library)})

with native_postgres(data_directory=root/"pgdata") as config:
    database="flashdb_direct_"+str(os.getpid())
    with psycopg.connect(dbname="postgres",**config) as admin:
        admin.execute("CREATE DATABASE "+quote(database))
        try:
            with psycopg.connect(dbname=database,**config) as connection:
                seed_sql(connection,"postgres")
            dsn=" ".join(f"{k}={v}" for k,v in config.items() if k!="autocommit")+" dbname="+database
            run({"backend":"postgres","database":dsn})
        finally:
            admin.execute("DROP DATABASE "+quote(database))

assert len({r["result_sha256"] for r in records})==1
result={"scope":"native direct-API service experiment; no offered-load capacity claim",
        "goal_complete":False,"timing_valid_for_performance_claim":False,
        "case_sha256":hashlib.sha256((root/"case.json").read_bytes()).hexdigest(),
        "executable_sha256":hashlib.sha256(probe.read_bytes()).hexdigest(),
        "sqlite_library_sha256":hashlib.sha256(sqlite_library.read_bytes()).hexdigest(),
        "records":records}
(root/"direct-results.json").write_text(json.dumps(result,indent=2),encoding="utf-8")
print(json.dumps({"result":str(root/"direct-results.json"),"all_seven_arms_equal":True}))
