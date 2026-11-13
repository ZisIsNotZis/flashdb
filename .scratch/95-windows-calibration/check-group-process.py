"""Native grouping CLI/reopen proof. Host load invalidates timing conclusions."""
import hashlib,json,pathlib,subprocess,sys,time
repo=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(repo/'harness'))
from flashdb_harness.native_session import NativeSession
root=pathlib.Path(__file__).parent/('group-process-'+str(time.time_ns()));root.mkdir()
creator=repo/'target/release/flashdb-db.exe';executable=repo/'target/release/flashdb-session.exe'
schema={'version':1,'entities':{'E':{'fields':{'n':{'type':'integer'},'payload':{'type':'text'}},'unique':{'n':['n']}}}}
sp=root/'schema.json';sp.write_text(json.dumps(schema),encoding='utf-8')
query={'version':1,'blocks':{'q':{'find':{'entity':'E','select':['n'],'order_by':['n'],'limit':1000}}}}
records=[]
for policy in ('fixed16','adaptive'):
    path=root/('native-'+policy)
    subprocess.run([str(creator),'create-btree',str(path),str(sp)],check=True,capture_output=True,timeout=60)
    waves=[];n=0
    with NativeSession(executable,path,root/(policy+'.stderr'),'--no-adaptation','--group-policy='+policy) as session:
        for size in (1,2,32,256,3,1):
            requests=[{'mutations':[{'op':'insert','entity':'E','row':{'n':n+i,'payload':'x'*128}}]} for i in range(size)]
            result=session.call({'op':'batch','requests':requests})
            assert len(result['requests'])==size and all(r['main']['status']=='committed' for r in result['requests'])
            assert (size+255)//256<=result['durability_groups']<=size
            n+=size
            stats=session.call({'op':'inspect'})['grouping']
            waves.append({'size':size,'durability_groups':result['durability_groups'],'grouping':stats})
        expected={'q':[{'n':i} for i in range(n)]}
        assert session.call({'op':'read','request':query})['blocks']==expected
        if policy=='adaptive':
            assert stats['observed_calls']==6 and stats['observed_requests']==n
            assert stats['observed_stage_ns'] is not None and stats['observed_group_end_ns'] is not None
    with NativeSession(executable,path,root/(policy+'-reopen.stderr'),'--no-adaptation') as session:
        assert session.call({'op':'read','request':query})['blocks']==expected
    records.append({'policy':policy,'waves':waves,'rows':n})
result={'scope':'native grouping CLI, data equivalence and acknowledged graceful reopen',
        'timing_valid_for_performance_claim':False,'goal_complete':False,'root':str(root),'records':records,
        'sha256':{str(p.relative_to(repo)):hashlib.sha256(p.read_bytes()).hexdigest() for p in (pathlib.Path(__file__),creator,executable)}}
(root/'result.json').write_text(json.dumps(result,indent=2),encoding='utf-8')
print(json.dumps({'result':str(root/'result.json'),'both_policies_equal':True}))
