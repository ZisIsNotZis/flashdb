"""Functional atomic-program comparison at equivalent declared schemas."""
import copy
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import psycopg

REPO=Path(__file__).resolve().parents[2]
sys.path.insert(0,str(REPO/'harness'))
from flashdb_harness.logical_model_sql import LogicalSQL
from flashdb_harness.native_postgres import native_postgres
from flashdb_harness.read_request_sql import quote

ROOT=Path(__file__).parent
RUN=ROOT/f'atomic-demo-{os.getpid()}'
RUN.mkdir()
SCHEMA=json.loads((REPO/'examples/place-order-schema.json').read_text())
SEED=json.loads((REPO/'examples/place-order-seed.json').read_text())
PROGRAM=json.loads((REPO/'examples/place-order.json').read_text())
BACKEND=os.environ.get('FLASHDB_STORAGE_BACKEND','legacy')
assert BACKEND in ('legacy','btree')
CLI=Path(os.environ.get('FLASHDB_CLI',REPO/'target/debug/flashdb-db.exe'))
INSTANCE=RUN/'instance'


def call(*args):
    result=subprocess.run([str(CLI),*map(str,args)],cwd=REPO,capture_output=True,text=True,encoding='utf-8',timeout=40)
    if result.returncode:
        raise RuntimeError(result.stderr)
    return json.loads(result.stdout)


def snapshot():
    blocks={}
    for entity,spec in SCHEMA['entities'].items():
        order=next(iter(spec.get('unique',{}).values()),[f for f,s in spec['fields'].items() if s['type']!='json'][:1])
        blocks[entity]={'find':{'entity':entity,'select':list(spec['fields']),'order_by':order,'limit':1000}}
    path=RUN/'snapshot.json';path.write_text(json.dumps({'version':1,'blocks':blocks}))
    result=call('read',INSTANCE,path)
    return {entity:sorted(rows,key=lambda row:json.dumps(row,sort_keys=True)) for entity,rows in result.items()}


call('create-btree' if BACKEND=='btree' else 'create',INSTANCE,REPO/'examples/place-order-schema.json')
sqlite=sqlite3.connect(RUN/'sqlite.db')
assert sqlite.execute('PRAGMA journal_mode=WAL').fetchone()[0]=='wal'
sqlite.execute('PRAGMA synchronous=FULL')
sqlite_settings={key:sqlite.execute('PRAGMA '+key).fetchone()[0] for key in ('journal_mode','synchronous','wal_autocheckpoint')}
assert sqlite_settings['synchronous']==2 and sqlite_settings['wal_autocheckpoint']==1000
sqlite_model=LogicalSQL(sqlite,SCHEMA,'sqlite');sqlite_model.create()
records=[]
with native_postgres() as config:
    database='flashdb_atomic_'+str(os.getpid())
    with psycopg.connect(dbname='postgres',**config) as admin:
        admin.execute('CREATE DATABASE '+quote(database))
        try:
            with psycopg.connect(dbname=database,**config) as connection:
                postgres_model=LogicalSQL(connection,SCHEMA,'postgres');postgres_model.create()
                settings={key:connection.execute('SHOW '+key).fetchone()[0] for key in ('server_version','fsync','synchronous_commit')}
                for name,program in [('seed',None),('success',copy.deepcopy(PROGRAM)),('fallback',copy.deepcopy(PROGRAM)),('repeated_key',copy.deepcopy(PROGRAM)),('constraint',copy.deepcopy(PROGRAM))]:
                    if program is None:
                        path=REPO/'examples/place-order-seed.json';prepared=SEED
                    else:
                        if name=='fallback':program['params']['order_no']='O5'
                        elif name=='repeated_key':
                            program['params']['order_no']='O6';program['params']['lines']=[{'sku':'A','loc':'X','qty':1},{'sku':'A','loc':'X','qty':2}]
                        elif name=='constraint':program['params']['lines']=[{'sku':'A','loc':'X','qty':1}]
                        path=RUN/(name+'.json');path.write_text(json.dumps(program));prepared=call('prepare',path)
                    native=call('atomic',INSTANCE,path)
                    normalized={key:(value['status'] if key in ('main','on_condition_miss') else value) for key,value in native.items()}
                    sqlite_status=sqlite_model.execute(prepared);postgres_status=postgres_model.execute(prepared)
                    assert normalized==sqlite_status==postgres_status,(name,normalized,sqlite_status,postgres_status)
                    state=snapshot();assert state==sqlite_model.snapshot()==postgres_model.snapshot(),name
                    records.append({'case':name,'status':normalized,'equal_state':True,'state':state})
                batch=[]
                for index in range(20):
                    program=copy.deepcopy(PROGRAM)
                    program['params']['order_no']='B'+str(index)
                    program['params']['lines']=[{'sku':'A','loc':'X','qty':1}]
                    path=RUN/('batch-item-'+str(index)+'.json');path.write_text(json.dumps(program))
                    batch.append(call('prepare',path))
                path=RUN/'batch.json';path.write_text(json.dumps(batch))
                native_batch=call('batch',INSTANCE,path)
                normalized=[{key:(value['status'] if key in ('main','on_condition_miss') else value) for key,value in item.items()} for item in native_batch['requests']]
                assert normalized==sqlite_model.execute_batch(batch)==postgres_model.execute_batch(batch)
                assert native_batch['durability_groups']==2
                state=snapshot();assert state==sqlite_model.snapshot()==postgres_model.snapshot()
                records.append({'case':'ready_batch_20','status':normalized,'equal_state':True,'state':state})
        finally:
            admin.execute('DROP DATABASE '+quote(database))
sqlite.close()
record={'scope':'native Windows functional parity, not throughput/latency evidence','storage_backend':BACKEND,
        'native_executable_sha256':hashlib.sha256(CLI.read_bytes()).hexdigest(),
        'schema_sha256':hashlib.sha256((REPO/'examples/place-order-schema.json').read_bytes()).hexdigest(),
        'program_sha256':hashlib.sha256((REPO/'examples/place-order.json').read_bytes()).hexdigest(),
        'postgres':settings,'sqlite_version':sqlite3.sqlite_version,'sqlite':sqlite_settings,'cases':records}
Path(os.environ.get('FLASHDB_ATOMIC_RECORD',ROOT/'atomic-parity.json')).write_text(json.dumps(record,indent=2),encoding='utf-8')
print(json.dumps({'cases':[{'case':r['case'],'equal_state':True} for r in records],'postgres':settings,'sqlite':sqlite_settings},indent=2))
