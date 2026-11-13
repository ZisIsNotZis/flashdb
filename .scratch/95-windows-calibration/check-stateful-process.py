"""Actual API / owned-process termination proof; no performance claim."""
import copy
import hashlib
import json
import pathlib
import subprocess
import sys
import time

repo=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(repo/'harness'))
from flashdb_harness.native_session import NativeSession

root=pathlib.Path(__file__).parent/('stateful-process-'+str(time.time_ns()))
root.mkdir()
creator=repo/'target/release/flashdb-db.exe'
executable=repo/'target/release/flashdb-session.exe'
schema_path=repo/'examples/server-priced-order-schema.json'
schema=json.loads(schema_path.read_text())
program_path=repo/'examples/server-priced-order.json'
program=json.loads(program_path.read_text())
query={'version':1,'blocks':{entity:{'find':{'entity':entity,
    'select':['_ref',*definition['fields']],'order_by':['_ref'],'limit':1000}}
    for entity,definition in schema['entities'].items()}}
def snapshot(session):return session.call({'op':'read','request':query})['blocks']
def atomic(session,mutations):return session.call({'op':'atomic','request':{'mutations':mutations}})
def killed(session):
    session.abort()
    session.process.wait(timeout=30)
    session.process.stdin.close();session.process.stdout.close();session.stderr.close()

records=[]
for backend in ('legacy','btree'):
    instance=root/backend
    subprocess.run([str(creator),'create-btree' if backend=='btree' else 'create',str(instance),str(schema_path)],capture_output=True,check=True,timeout=60)
    subprocess.run([str(creator),'atomic',str(instance),str(repo/'examples/server-priced-order-seed.json')],capture_output=True,check=True,timeout=60)
    session=NativeSession(executable,instance,root/(backend+'-ack.stderr'))
    try:
        result=session.call({'op':'atomic','request':program})
        assert result['main']['status']=='committed',result
        assert result['returned']['order'][0]['total']==1095
        expected=snapshot(session)
    finally:killed(session)
    with NativeSession(executable,instance,root/(backend+'-reopen.stderr')) as session:
        assert snapshot(session)==expected
        order=expected['Order'][0]['_ref']
        blocked=atomic(session,[{'op':'delete','entity':'Order','reference':order}])
        assert blocked['main']['status']=='constraint_violation',blocked
        # Parent-first order is valid when the same final state deletes sources.
        mutations=[{'op':'delete','entity':'Order','reference':order}]+[
            {'op':'delete','entity':'Line','reference':row['_ref']} for row in expected['Line']]
        assert atomic(session,mutations)['main']['status']=='committed'
        for product in expected['Product']:
            row={field:product[field] for field in schema['entities']['Product']['fields']}
            row['stock']=100_000
            assert atomic(session,[{'op':'replace','entity':'Product','reference':product['_ref'],'row':row}])['main']['status']=='committed'
    outcomes=[]
    for ordinal,delay in enumerate((0,0.002,0.01)):
        with NativeSession(executable,instance,root/(backend+f'-before-{ordinal}.stderr')) as session:
            before=snapshot(session)
        intent=copy.deepcopy(program)
        intent['params']['order_no']='unack-'+str(ordinal)
        intent['params']['lines']=[{'sku':'A','qty':1} for _ in range(499)]
        session=NativeSession(executable,instance,root/(backend+f'-interrupted-{ordinal}.stderr'))
        try:
            data=json.dumps({'op':'atomic','request':intent},separators=(',',':')).encode()+b'\n'
            session.process.stdin.write(data);session.process.stdin.flush()
            time.sleep(delay)
        finally:killed(session)
        with NativeSession(executable,instance,root/(backend+f'-recovered-{ordinal}.stderr')) as session:
            after=snapshot(session)
            orders=[row for row in after['Order'] if row['order_no']==intent['params']['order_no']]
            if not orders:
                assert after==before,'partial unacknowledged intent'
                outcome='original_state'
            else:
                assert len(orders)==1 and orders[0]['total']==125*499
                identity=orders[0]['_ref']
                lines=[row for row in after['Line'] if row['order_ref']==identity]
                assert len(lines)==499
                assert all(row['unit_price']==125 and row['total']==125 and row['qty']==1 for row in lines)
                old_a=next(row for row in before['Product'] if row['sku']=='A')
                new_a=next(row for row in after['Product'] if row['sku']=='A')
                assert new_a['stock']==old_a['stock']-499
                blocked=atomic(session,[{'op':'delete','entity':'Order','reference':identity}])
                assert blocked['main']['status']=='constraint_violation','source/reverse recovery diverged'
                # Keep the next bounded read below its public 1000-row limit.
                assert atomic(session,[{'op':'delete','entity':'Order','reference':identity}]+[
                    {'op':'delete','entity':'Line','reference':row['_ref']} for row in lines])['main']['status']=='committed'
                outcome='complete_atomic_state'
            outcomes.append({'delay_seconds':delay,'recovered':outcome})
    records.append({'backend':backend,'acknowledged_reopen_exact':True,'reverse_restriction_after_reopen':True,'unacknowledged':outcomes})
result={'scope':'native process termination and API correctness, not physical power loss',
    'timing_valid_for_performance_claim':False,'goal_complete':False,'root':str(root),
    'sha256':{str(path.relative_to(repo)):hashlib.sha256(path.read_bytes()).hexdigest() for path in (creator,executable,schema_path,program_path)},'backends':records}
path=pathlib.Path(__file__).with_name('stateful-process.json')
path.write_text(json.dumps(result,indent=2),encoding='utf-8')
print(json.dumps({'result':str(path),'backends':[record['backend'] for record in records]}))
