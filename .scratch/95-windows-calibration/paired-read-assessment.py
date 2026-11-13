"""Prospective paired Windows direct-API assessment, with retained invalid blocks.

No cgroup/file-cache-equivalent cap or universal efficiency win is asserted.
"""
import argparse,ctypes,hashlib,importlib.util,json,math,pathlib,random,shutil,sqlite3,subprocess,threading,time
import _sqlite3,psutil,psycopg
import read_probe_setup as setup
from flashdb_harness.native_postgres import native_postgres
here=pathlib.Path(__file__).resolve().parent;repo=setup.repo
spec=importlib.util.spec_from_file_location('host_probe',here/'host_probe.py');host=importlib.util.module_from_spec(spec);spec.loader.exec_module(host)
parser=argparse.ArgumentParser();parser.add_argument('--functional-only',action='store_true');parser.add_argument('--wait-seconds',type=int,default=10800);args=parser.parse_args()
assert 1<=args.wait_seconds<=10800
protocol_path=here/'read-assessment-protocol.json';protocol=json.loads(protocol_path.read_text());deadline=time.monotonic()+args.wait_seconds
root,schema,case=setup.provision(256 if args.functional_only else protocol['case']['rows'],128 if args.functional_only else protocol['case']['payload_bytes'])
probe=repo/'target/release/flashdb-direct-read-probe.exe';library=pathlib.Path(_sqlite3.__file__).parent/'sqlite3.dll'
result={'scope':protocol['scope'],'goal_complete':False,'functional_only':args.functional_only,'root':str(root),'protocol':protocol,'blocks':[],
 'sha256':{str(p.relative_to(repo)) if p.is_relative_to(repo) else str(p):hashlib.sha256(p.read_bytes()).hexdigest() for p in [pathlib.Path(__file__),here/'read_probe_setup.py',here/'host_probe.py',protocol_path,probe,root/'case.json',library]}}
output=root/'assessment.json'
def publish():output.write_text(json.dumps(result,indent=2),encoding='utf-8')
def quiet_window(seconds=60):
    readings=[]
    while time.monotonic()<deadline:
        sample=host.observation(5);readings=readings+[sample] if host.quiet(sample) else []
        if len(readings)*5>=seconds:return readings
        result['waiting']={'epoch':time.time(),'quiet_seconds':len(readings)*5,'last':sample};publish()
    raise TimeoutError('no bounded observed quiet window; incomplete assessment is not a result')
def own_processes(child,pgpid):
    found={}
    for pid in [child.pid]+([pgpid] if pgpid else []):
        try:
            parent=psutil.Process(pid)
            for p in [parent]+parent.children(recursive=True):found[(p.pid,p.create_time())]=p
        except psutil.Error:pass
    return found

def lifetime_cpu(child):
    from ctypes import wintypes as W
    kernel=ctypes.WinDLL('kernel32',use_last_error=True)
    kernel.GetProcessTimes.argtypes=[W.HANDLE]+[ctypes.POINTER(W.FILETIME)]*4
    values=[W.FILETIME() for _ in range(4)]
    if not kernel.GetProcessTimes(int(child._handle),*[ctypes.byref(value) for value in values]):return None
    ticks=lambda value:(value.dwHighDateTime<<32)|value.dwLowDateTime
    return {'kernel_ns':ticks(values[2])*100,'user_ns':ticks(values[3])*100}

def run_arm(name,config,pgpid=None):
    config.update(case=str(root/'case.json'));stem=name+'-'+str(time.time_ns());path=root/(stem+'.json');path.write_text(json.dumps(config),encoding='utf-8')
    before=[] if args.functional_only else quiet_window(5)
    samples=[];stop=threading.Event()
    with (root/(stem+'.stdout')).open('wb') as stdout,(root/(stem+'.stderr')).open('wb') as stderr:
        started=time.time();child=subprocess.Popen([str(probe),str(path)],stdout=stdout,stderr=stderr,creationflags=subprocess.CREATE_NO_WINDOW)
        previous={};last=time.monotonic()
        def snapshot():
            nonlocal previous,last
            now=time.monotonic();owned_cpu=0.0;rss=0;private=0;private_known=True;current={};io=[]
            for key,p in own_processes(child,pgpid).items():
                try:
                    cpu=p.cpu_times();cpu=cpu.user+cpu.system;current[key]=cpu
                    baseline=previous.get(key,cpu if key[1]<started else 0.0);owned_cpu+=max(0,cpu-baseline)
                    memory=p.memory_info();rss+=memory.rss
                    value=getattr(memory,'private',None);private_known &= value is not None;private+=value or 0
                    counters=p.io_counters();io.append({'pid':p.pid,'created':key[1],'read_transfer_bytes':counters.read_bytes,'write_transfer_bytes':counters.write_bytes})
                except psutil.Error:pass
            interval=max(now-last,0.000001);previous.update(current);last=now
            return {'owned_cpu_seconds_delta_lower_bound':owned_cpu,'owned_cpu_percent_lower_bound':owned_cpu/interval/(psutil.cpu_count() or 1)*100,
                    'working_set_sum_shared_pages_may_repeat':rss,'private_sum':private if private_known else None,'process_io_transfer_not_device_io':io}
        snapshot()
        def monitor():
            while not stop.is_set():
                interval_started=time.time_ns();observation=host.observation(1);resources=snapshot()
                observation["interval_started_epoch_ns"]=interval_started;observation["interval_ended_epoch_ns"]=time.time_ns()
                observation.update(resources);observation['foreign_cpu_estimate_upper_bound']=max(0,observation['cpu_percent']-resources['owned_cpu_percent_lower_bound'])
                samples.append(observation)
        worker=threading.Thread(target=monitor,daemon=True);worker.start()
        duration=config['count']/config.get('rps',max(config['count'],1));timeout=max(90,math.ceil(duration+60))
        try:status=child.wait(timeout=timeout)
        except subprocess.TimeoutExpired:child.kill();child.wait(timeout=30);status=124
        finally:stop.set();worker.join(timeout=5)
        process_cpu=lifetime_cpu(child)
    after=[] if args.functional_only else [host.observation(5)]
    raw=(root/(stem+'.stdout')).read_bytes();record={'name':name,'config':config,'exit_code':status,'pre':before,'post':after,'during':samples,
        'stdout':str(root/(stem+'.stdout')),'stderr':str(root/(stem+'.stderr')),'stdout_sha256':hashlib.sha256(raw).hexdigest(),
        'os_file_cache_bytes':None,'physical_io_attribution':None,'whole_process_cpu':process_cpu,'process_lifetime_observations':samples}
    if status==0:
        record['measurement']=json.loads(raw)
        phase_start=record['measurement'].get('phase_start_epoch_ns');phase_end=record['measurement'].get('phase_end_epoch_ns')
        if phase_start is None or phase_end is None:raise RuntimeError('probe phase metadata missing; rebuild the driver')
        samples=[s for s in samples if phase_start is not None and phase_end is not None and s['interval_started_epoch_ns']<phase_end and s['interval_ended_epoch_ns']>phase_start]
        record['during']=samples
    record['eligible']=bool(status==0 and not args.functional_only and samples and all(s['available_bytes']>=8*1024**3 and s['foreign_cpu_estimate_upper_bound']<=10 for s in samples)
        and all(host.quiet(s) for s in after) and record['measurement']['dispatch_lag_ns']['p99']<=10_000_000)
    return record

setup.native(root,case)
with sqlite3.connect(root/'sqlite.db') as c:
    c.execute('PRAGMA journal_mode=WAL');c.execute('PRAGMA synchronous=FULL');c.execute('PRAGMA cache_size=-32768');setup.sql(c,'sqlite',schema,case)
    result['sqlite_plan']=[list(row) for row in c.execute('EXPLAIN QUERY PLAN '+case['sqlite_sql'],('T0',))]
with native_postgres(data_directory=root/'pgdata') as config:
    with psycopg.connect(dbname='postgres',**config) as c:
        setup.sql(c,'postgres',schema,case)
        result['postgres_plan']=c.execute('EXPLAIN (FORMAT JSON) '+case['postgres_sql'].replace('$1','%s'),('T0',)).fetchone()[0]
    pgpid=int((root/'pgdata/postmaster.pid').read_text().splitlines()[0]);dsn=' '.join(f'{k}={v}' for k,v in config.items() if k!='autocommit')+' dbname=postgres'
    result['setup_file_bytes']={'native':setup.bytes_in(root/'base-native'),'sqlite':(root/'sqlite.db').stat().st_size,'postgres_cluster_including_system_tables_and_wal':setup.bytes_in(root/'pgdata')};publish()
    result['scheduler_controls']=[]
    while True:
        if not args.functional_only:quiet_window()
        noop=run_arm('noop',{'backend':'noop','database':'','count':64 if args.functional_only else 2000,**({} if args.functional_only else {'rps':1000})})
        result['scheduler_controls'].append(noop);result['scheduler_control']=noop;publish()
        if noop['exit_code']!=0:raise RuntimeError('scheduler executable failed; inspect retained raw output')
        if args.functional_only or noop['eligible']:break
        if time.monotonic()>=deadline:raise TimeoutError('no qualified scheduler control within bounded wait')
    levels=[{'count':64}] if args.functional_only else protocol['levels'];repetitions=1 if args.functional_only else protocol['repetitions'];rng=random.Random(protocol['random_seed'])
    for level in levels:
        for repetition in range(repetitions):
            for attempt in range(1 if args.functional_only else 3):
                label='block-'+str(len(result['blocks']));configs={}
                for mode in protocol['arms']:
                    if mode in ('sqlite','postgres'):continue
                    database=root/('native-'+label+'-'+mode);shutil.copytree(root/'base-native',database)
                    configs[mode]={'backend':'native','mode':mode,'database':str(database),**level}
                configs['sqlite']={'backend':'sqlite','database':str(root/'sqlite.db'),'library':str(library),**level}
                configs['postgres']={'backend':'postgres','database':dsn,**level}
                # Only OS file-cache priming; engine caches/defaults remain as disclosed.
                if not args.functional_only:
                    for location in [pathlib.Path(c['database']) for n,c in configs.items() if n not in ('postgres','sqlite')]+[root/'sqlite.db',root/'pgdata']:
                        files=[location] if location.is_file() else [p for p in location.rglob('*') if p.is_file()]
                        for p in files:
                            with p.open('rb') as source:
                                while source.read(1024**2):pass
                quiet=[] if args.functional_only else quiet_window()
                names=list(configs);rng.shuffle(names)
                block={'level':level,'repetition':repetition,'attempt':attempt,'order':names,'quiet_start':quiet,'arms':[]};result['blocks'].append(block);publish()
                for name in names:
                    arm=run_arm(name,configs[name],pgpid if name=='postgres' else None);block['arms'].append(arm);publish()
                    if arm['exit_code']!=0:raise RuntimeError('failed arm; inspect retained raw output')
                block['eligible']=all(a['eligible'] for a in block['arms']);publish()
                if args.functional_only or block['eligible']:break
            else:raise RuntimeError('three whole paired blocks ineligible; retain all and wait for a different host window')
result['complete']=True;result.pop('waiting',None)
result['assessment_eligible']=not args.functional_only and all(any(b['eligible'] for b in result['blocks'] if b['level']==level and b['repetition']==r) for level in levels for r in range(repetitions))
publish();print(json.dumps({'result':str(output),'complete':True,'eligible':result['assessment_eligible']}))
