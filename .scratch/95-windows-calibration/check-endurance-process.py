"""Bounded native growth/churn/kill proof; no timing or OS-cache-cap claim."""
import hashlib,json,pathlib,subprocess,sys,threading,time
import psutil
repo=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(repo/'harness'))
from flashdb_harness.native_session import NativeSession
root=pathlib.Path(__file__).parent/('endurance-process-'+str(time.time_ns()));root.mkdir()
instance=root/'instance';creator=repo/'target/release/flashdb-db.exe';exe=repo/'target/release/flashdb-session.exe'
schema={'version':1,'entities':{'E':{'fields':{'n':{'type':'integer'},'payload':{'type':'text'}},'unique':{'n':['n']}}}}
sp=root/'schema.json';sp.write_text(json.dumps(schema),encoding='utf-8')
subprocess.run([str(creator),'create-btree',str(instance),str(sp)],check=True,capture_output=True,timeout=60)
N=65536;payload='x'*4096;samples=[];stop=threading.Event();phases=[]
session=NativeSession(exe,instance,root/'write.stderr','--no-adaptation','--group-policy=adaptive')
process=psutil.Process(session.process.pid)
def sample():
    while not stop.wait(0.1):
        try:
            m=process.memory_info();io=process.io_counters()
            samples.append({'epoch':time.time(),'rss':m.rss,'private':getattr(m,'private',None),'read_bytes':io.read_bytes,'write_bytes':io.write_bytes})
        except psutil.NoSuchProcess:return
worker=threading.Thread(target=sample,daemon=True);worker.start()
def batch(mutations,request_width=4):
    requests=[];pending=[]
    for mutation in mutations:
        pending.append(mutation)
        if len(pending)==request_width:requests.append({'mutations':pending});pending=[]
        if len(requests)==16:
            result=session.call({'op':'batch','requests':requests})
            assert len(result['requests'])==len(requests) and all(r['main']['status']=='committed' for r in result['requests']);requests=[]
    if pending:requests.append({'mutations':pending})
    if requests:
        result=session.call({'op':'batch','requests':requests})
        assert len(result['requests'])==len(requests) and all(r['main']['status']=='committed' for r in result['requests'])
def checkpoint(name):
    phases.append({'name':name,'file_bytes':(instance/'data.redb').stat().st_size,'diagnostics':session.call({'op':'inspect'})})
try:
    batch({'op':'insert','entity':'E','row':{'n':n,'payload':payload}} for n in range(N));checkpoint('grown_256MiB_logical_payload')
    batch({'op':'delete_one','entity':'E','where':{'n':n}} for n in range(0,N,2));checkpoint('deleted_half')
    batch({'op':'insert','entity':'E','row':{'n':n,'payload':payload}} for n in range(N,N+N//2));checkpoint('regrown_same_live_payload')
    for cycle in range(4):
        batch(({'op':'replace_one','entity':'E','where':{'n':1},'row':{'n':1,'payload':('x' if ordinal%2 else 'y')*4096}} for ordinal in range(1024)),request_width=1)
        checkpoint('hot_replace_'+str(cycle))
finally:
    session.abort();session.process.wait(timeout=30);stop.set();worker.join(timeout=5)
    session.process.stdin.close();session.process.stdout.close();session.stderr.close()
assert samples and all(s['private'] is not None for s in samples)
expected=list(range(1,N,2))+list(range(N,N+N//2));actual=[];cursor=None
with NativeSession(exe,instance,root/'reopen.stderr','--no-adaptation') as recovered:
    while True:
        query={'version':1,'params':{'cursor':cursor},'blocks':{'q':{'find':{'entity':'E','select':['n'],'order_by':['_ref'],'limit':1000,'after':{'param':'cursor'}}}}}
        result=recovered.call({'op':'read','request':query});actual.extend(r['n'] for r in result['blocks']['q'])
        cursor=result.get('continuations',{}).get('q')
        if cursor is None:break
    assert actual==expected
    for n in (1,32767,N-1,N,N+N//2-1):
        query={'version':1,'blocks':{'q':{'find':{'entity':'E','where':{'n':{'value':n}},'select':['n','payload'],'order_by':['n'],'limit':1}}}}
        assert recovered.call({'op':'read','request':query})['blocks']['q']==[{'n':n,'payload':payload}]
    reopened=recovered.call({'op':'inspect'})
record={'scope':'native growth beyond explicit page cache, deletion/regrowth/hot replacement and kill after acknowledgement',
        'timing_valid_for_performance_claim':False,'goal_complete':False,'root':str(root),'page_cache_bytes':32*1024**2,
        'initial_rows':N,'live_rows_after_recovery':len(actual),'logical_live_payload_bytes':N*4096,'phases':phases,
        'max_sampled_rss':max(s['rss'] for s in samples),'max_sampled_private':max(s['private'] for s in samples),
        'sample_count':len(samples),'process_io_last_sample':samples[-1],'os_file_cache_bytes':None,
        'reopened':reopened,'sha256':{str(p.relative_to(repo)):hashlib.sha256(p.read_bytes()).hexdigest() for p in (pathlib.Path(__file__),sp,creator,exe)}}
(root/'result.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
print(json.dumps({'result':str(root/'result.json'),'recovered_exact':True}))
