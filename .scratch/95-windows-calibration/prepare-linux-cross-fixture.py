"""Small Windows-created learned database for actual Linux cross-open checks."""
import hashlib,json,pathlib,subprocess,sys,time
repo=pathlib.Path(__file__).resolve().parents[2];sys.path.insert(0,str(repo/'harness'))
from flashdb_harness.native_session import NativeSession
root=pathlib.Path(__file__).parent/('linux-cross-fixture-'+str(time.time_ns()));root.mkdir();instance=root/'instance'
creator=repo/'target/release/flashdb-db.exe';exe=repo/'target/release/flashdb-session.exe'
schema={'version':1,'entities':{'E':{'fields':{'n':{'type':'integer'},'g':{'type':'integer'},'cold':{'type':'text'}},'unique':{'n':['n']}}}}
sp=root/'schema.json';sp.write_text(json.dumps(schema),encoding='utf-8')
subprocess.run([str(creator),'create-btree',str(instance),str(sp)],capture_output=True,check=True,timeout=60)
with NativeSession(exe,instance,root/'seed.stderr') as c:
    for first in range(0,512,64):
        ready=[{'mutations':[{'op':'insert','entity':'E','row':{'n':n,'g':n%8,'cold':'x'*8192}} for n in range(start,start+4)]} for start in range(first,first+64,4)]
        assert all(r['main']['status']=='committed' for r in c.call({'op':'batch','requests':ready})['requests'])
query={'version':1,'blocks':{'q':{'find':{'entity':'E','where':{'g':{'value':1}},'select':['n'],'order_by':['n'],'limit':10}}}}
expected={'q':[{'n':n} for n in range(1,74,8)]}
with NativeSession(exe,instance,root/'learn.stderr','--ram-budget=0','--disk-policy=cost') as c:
    for index in range(4096):
        result=c.call({'op':'read','request':query});assert result['blocks']==expected
        if index%8==7:
            stats=c.call({'op':'inspect'})['physical']
            if stats['ready']:break
    else:raise RuntimeError('bounded cross-platform fixture did not finish learning')
    result=c.call({'op':'read','request':query});assert result['work']['q']['access_path']=='learned_covering'
(root/'commands.jsonl').write_text(json.dumps({'op':'read','request':query})+chr(10)+json.dumps({'op':'inspect'})+chr(10),encoding='utf-8')
record={'scope':'Windows source for Linux data/layout cross-open; not performance','root':str(root),'instance':str(instance),'expected':expected,'queries':index+2,'physical':stats,
        'sha256':{str(p.relative_to(repo)):hashlib.sha256(p.read_bytes()).hexdigest() for p in [pathlib.Path(__file__),creator,exe]+list(instance.rglob('*')) if p.is_file()}}
(root/'record.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
(pathlib.Path(__file__).parent/'linux-cross-fixture.json').write_text(json.dumps({'record':str(root/'record.json'),'root':str(root)},indent=2),encoding='utf-8')
print(json.dumps({'root':str(root),'learned_ready':True}))
