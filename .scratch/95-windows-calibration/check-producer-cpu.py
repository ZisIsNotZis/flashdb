"""Distinguish producer pacing CPU from identical clone/verify/hash work."""
import ctypes,hashlib,json,pathlib,subprocess,time
from ctypes import wintypes as W
here=pathlib.Path(__file__).resolve().parent;repo=here.parents[1];root=here/('producer-diagnostic-'+str(time.time_ns()));root.mkdir()
exe=repo/'target/release/flashdb-direct-read-probe.exe'
case=here/'session-comparison-1794556059288550300/case.json'
k=ctypes.WinDLL('kernel32',use_last_error=True);k.GetProcessTimes.argtypes=[W.HANDLE]+[ctypes.POINTER(W.FILETIME)]*4;k.GetProcessTimes.restype=W.BOOL
records=[]
for mode,rps in [('closed',None),('paced',1000)]:
    config={'backend':'noop','database':'','case':str(case),'count':2000}
    if rps:config['rps']=rps
    path=root/(mode+'-config.json');path.write_text(json.dumps(config),encoding='utf-8')
    started=time.perf_counter_ns()
    with (root/(mode+'.out')).open('wb') as out,(root/(mode+'.err')).open('wb') as err:
        child=subprocess.Popen([str(exe),str(path)],stdout=out,stderr=err,creationflags=subprocess.CREATE_NO_WINDOW)
        try:status=child.wait(timeout=180)
        except subprocess.TimeoutExpired:child.kill();child.wait(timeout=30);status=124
        values=[W.FILETIME() for _ in range(4)];assert k.GetProcessTimes(int(child._handle),*[ctypes.byref(value) for value in values])
    ticks=lambda v:(v.dwHighDateTime<<32)|v.dwLowDateTime
    records.append({'mode':mode,'exit_code':status,'elapsed_ns':time.perf_counter_ns()-started,'kernel_cpu_ns':ticks(values[2])*100,'user_cpu_ns':ticks(values[3])*100,'measurement':json.loads((root/(mode+'.out')).read_text()) if status==0 else None})
    (root/'partial.json').write_text(json.dumps(records,indent=2),encoding='utf-8')
    assert status==0
result={'scope':'producer diagnostic under current load; not database performance','goal_complete':False,'timing_valid_for_performance_claim':False,'records':records,'exe_sha256':hashlib.sha256(exe.read_bytes()).hexdigest()}
(root/'result.json').write_text(json.dumps(result,indent=2),encoding='utf-8');print(json.dumps({'result':str(root/'result.json'),'cpu':[{k:r[k] for k in ['mode','elapsed_ns','kernel_cpu_ns','user_cpu_ns']} for r in records]}))
