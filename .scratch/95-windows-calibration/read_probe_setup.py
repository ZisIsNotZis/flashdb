"""Shared bounded fixture provisioning for direct-API assessments."""
import json,pathlib,subprocess,sys
repo=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(repo/'harness'))
from flashdb_harness.native_session import NativeSession
from flashdb_harness.logical_model_sql import LogicalSQL
from flashdb_harness.read_request_sql import quote

def provision(rows,payload):
    export=subprocess.run([sys.executable,str(pathlib.Path(__file__).with_name('compare-session-reads.py')),'--export-only','--rows',str(rows),'--payload',str(payload)],capture_output=True,text=True,check=True,timeout=60)
    root=pathlib.Path(json.loads(export.stdout)['root'])
    return root,json.loads((root/'schema.json').read_text()),json.loads((root/'case.json').read_text())

def rows(case):
    for tenant,expected in enumerate(case['expected']):
        for group in expected['groups']:yield 'Group',{'tenant':'T'+str(tenant),'group':group['group']}
    for n in range(case['rows']):yield 'Row',{'n':n,'group':n%256,'payload':'x'*case['payload_bytes']}

def native(root,case):
    creator=repo/'target/release/flashdb-db.exe';session=repo/'target/release/flashdb-session.exe'
    subprocess.run([str(creator),'create-btree',str(root/'base-native'),str(root/'schema.json')],capture_output=True,check=True,timeout=60)
    with NativeSession(session,root/'base-native',root/'seed.stderr') as client:
        batch=[];ready=[]
        for entity,row in rows(case):
            batch.append({'op':'insert','entity':entity,'row':row})
            if len(batch)==4:ready.append({'mutations':batch});batch=[]
            if len(ready)==16:
                result=client.call({'op':'batch','requests':ready})
                assert all(r['main']['status']=='committed' for r in result['requests']);ready=[]
        assert not batch
        if ready:
            result=client.call({'op':'batch','requests':ready})
            assert all(r['main']['status']=='committed' for r in result['requests'])

def sql(connection,dialect,schema,case):
    LogicalSQL(connection,schema,dialect).create()
    tx=connection if dialect=='sqlite' else connection.transaction()
    placeholder='?' if dialect=='sqlite' else '%s'
    with tx:
        for entity,row in rows(case):
            fields=list(schema['entities'][entity]['fields'])
            connection.execute('INSERT INTO '+quote(entity)+' ('+','.join(map(quote,fields))+') VALUES ('+','.join([placeholder]*len(fields))+')',tuple(row[f] for f in fields))
        connection.execute('CREATE INDEX groups_tenant ON "Group" (tenant,"group")')
        connection.execute('CREATE INDEX rows_group ON "Row" ("group",n)')
    connection.execute('ANALYZE' if dialect=='sqlite' else 'VACUUM (ANALYZE)')

def bytes_in(path):return sum(p.stat().st_size for p in path.rglob('*') if p.is_file())
