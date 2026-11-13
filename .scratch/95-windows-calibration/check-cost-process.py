"""Real native cost-policy lifecycle proof, deliberately not a timing verdict."""
import hashlib
import json
import pathlib
import sys
import subprocess
import time

repo=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(repo/'harness'))
from flashdb_harness.native_session import NativeSession

root=pathlib.Path(__file__).parent/('cost-process-'+str(time.time_ns()))
root.mkdir()
instance=root/'instance'
creator=repo/'target/release/flashdb-db.exe'
executable=repo/'target/release/flashdb-session.exe'
schema={'version':1,'entities':{'E':{'fields':{'n':{'type':'integer'},'g':{'type':'integer'},'cold':{'type':'text'}},'unique':{'n':['n']}}}}
schema_path=root/'schema.json';schema_path.write_text(json.dumps(schema),encoding='utf-8')
subprocess.run([str(creator),'create-btree',str(instance),str(schema_path)],capture_output=True,check=True,timeout=60)
query={'version':1,'blocks':{'q':{'find':{'entity':'E','where':{'g':{'value':1}},'select':['n'],'order_by':['n'],'limit':10}}}}
with NativeSession(executable,instance,root/'seed.stderr') as session:
    ready=[]
    for first in range(0,256,4):
        ready.append({'mutations':[{'op':'insert','entity':'E','row':{'n':n,'g':n%8,'cold':'x'*8192}} for n in range(first,first+4)]})
        if len(ready)==16:
            result=session.call({'op':'batch','requests':ready})
            assert all(item['main']['status']=='committed' for item in result['requests']);ready=[]
    assert not ready

snapshots=[]
options=('--ram-budget=0','--disk-policy=cost')
with NativeSession(executable,instance,root/'cost.stderr',*options) as session:
    initial=session.call({'op':'inspect'})['physical']
    assert initial['policy']=='cost' and initial['cost_samples']==0
    assert initial['observed_commit_ns'] is None
    expected=[{'n':n} for n in range(1,1+8*10,8)]
    for reads in range(1,4097):
        result=session.call({'op':'read','request':query})
        assert result['blocks']['q']==expected
        if reads%8==0:
            stats=session.call({'op':'inspect'})['physical']
            snapshots.append({'reads':reads,'physical':stats})
            if stats['ready']:
                break
    else:
        (root/'not-admitted.json').write_text(json.dumps(snapshots,indent=2),encoding='utf-8')
        raise AssertionError('no completed cost-policy layout within the bounded functional run; inspect model evidence')
    assert stats['cost_admissions']>0 and stats['cost_probes']>0
    assert stats['observed_commit_ns']>0
    learned=session.call({'op':'read','request':query})
    assert learned['work']['q']['access_path']=='learned_covering'
    assert learned['work']['q']['rows_examined']<=11
    change={'mutations':[{'op':'replace_one','entity':'E','where':{'n':10},'row':{'n':10,'g':1,'cold':'x'*8192}}]}
    assert session.call({'op':'atomic','request':change})['main']['status']=='committed'
    expected=[{'n':n} for n in [1,9,10,17,25,33,41,49,57,65]]
    assert session.call({'op':'read','request':query})['blocks']['q']==expected
    # No more read benefit: repeated cold-field changes still pay decode and
    # projection maintenance. The cost policy must eventually stop that work.
    for writes in range(16,32769,16):
        requests=[{'mutations':[{'op':'replace_one','entity':'E','where':{'n':0},'row':{'n':0,'g':0,'cold':('x' if ordinal%2 else 'y')*8192}}]} for ordinal in range(writes-16,writes)]
        result=session.call({'op':'batch','requests':requests})
        assert all(item['main']['status']=='committed' for item in result['requests'])
        stats=session.call({'op':'inspect'})['physical']
        if stats['cost_evictions']:
            break
    else:
        raise AssertionError('unused write-heavy layout never exhausted its bounded credit')
    assert stats['ready']==0
    retired=stats
    # Change the actual indexed key after retirement, then close after ack.
    change['mutations'][0]['row']['g']=0
    assert session.call({'op':'atomic','request':change})['main']['status']=='committed'
    final_expected=[{'n':n} for n in range(1,1+8*10,8)]
    assert session.call({'op':'read','request':query})['blocks']['q']==final_expected
    final=session.call({'op':'inspect'})['physical']
    assert final['retry_holds']>0

with NativeSession(executable,instance,root/'reopen.stderr',*options) as session:
    assert session.call({'op':'read','request':query})['blocks']['q']==final_expected
with NativeSession(executable,instance,root/'disabled.stderr','--no-adaptation') as session:
    assert session.call({'op':'read','request':query})['blocks']['q']==final_expected

result={'scope':'functional admission/maintenance/write-pressure retirement/reopen, not performance',
    'timing_valid_for_performance_claim':False,'goal_complete':False,'root':str(root),
    'queries_until_ready':reads,'writes_until_retirement':writes,'initial':initial,
    'admission_samples':snapshots,'retired':retired,'final':final,
    'sha256':{str(path.relative_to(repo)):hashlib.sha256(path.read_bytes()).hexdigest() for path in (creator,executable,pathlib.Path(__file__))}}
output=pathlib.Path(__file__).with_name('cost-process.json')
output.write_text(json.dumps(result,indent=2),encoding='utf-8')
print(json.dumps({'result':str(output),'queries_until_ready':reads,'writes_until_retirement':writes}))
