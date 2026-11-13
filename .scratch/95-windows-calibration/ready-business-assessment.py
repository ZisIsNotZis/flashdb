"""Normal SQL/native complete-business ready-batch service comparison."""
import argparse,contextlib,hashlib,json,math,os,pathlib,random,sqlite3,subprocess,sys,threading,time
import psutil,psycopg
here=pathlib.Path(__file__).resolve().parent;repo=here.parents[1];sys.path.insert(0,str(repo/'harness'))
import host_probe as host
from flashdb_harness.native_session import NativeSession
from flashdb_harness.native_postgres import native_postgres
from flashdb_harness.priced_order_sql import create,execute_sqlite,normalize_native,FIELDS,params
from flashdb_harness.read_request_sql import quote
parser=argparse.ArgumentParser();parser.add_argument('--functional-only',action='store_true');parser.add_argument('--wait-seconds',type=int,default=10800);args=parser.parse_args();assert 1<=args.wait_seconds<=10800
protocol=json.loads((here/'ready-business-protocol.json').read_text());root=here/('ready-comparison-'+str(time.time_ns()));root.mkdir();deadline=time.monotonic()+args.wait_seconds
program=json.loads((repo/'examples/server-priced-order.json').read_text());schema=repo/'examples/server-priced-order-schema.json'
phases=[{'batch':1,'calls':4},{'batch':4,'calls':2},{'batch':32,'calls':2},{'batch':1,'calls':4}] if args.functional_only else protocol['phases']
trace=[];expected=[];state={entity:[] for entity in FIELDS};stock=1_000_000_000;successes=0
for index in range(sum(p['batch']*p['calls'] for p in phases)):
    order='W-'+str(index);miss=index%16==15
    lines=[{'sku':'A','qty':2},{'sku':'B','qty':3},{'sku':'A','qty':1_000_000_000 if miss else 1}]
    trace.append({'order_no':order,'lines':lines})
    if miss:
        expected.append({'status':'condition_failed','returned':{'order':[],'lines':[]}});state['Rejected'].append({'order_no':order,'stock_seen':stock-3*successes})
    else:
        returned_lines=[{'line_no':0,'sku':'A','qty':2,'unit_price':125,'total':250},{'line_no':1,'sku':'B','qty':3,'unit_price':240,'total':720},{'line_no':2,'sku':'A','qty':1,'unit_price':125,'total':125}]
        expected.append({'status':'committed','returned':{'order':[{'order_no':order,'total':1095}],'lines':returned_lines}})
        state['Order'].append({'order_no':order,'total':1095});state['Line'] += [dict(line,order_no=order) for line in returned_lines];successes+=1
state['Product']=[{'sku':'A','price':125,'stock':stock-3*successes},{'sku':'B','price':240,'stock':stock-3*successes}]
def sorted_state(s):
    for entity,rows in s.items():rows.sort(key=lambda r:tuple(r[k] for k in (['order_no','line_no'] if entity=='Line' else ['sku'] if entity=='Product' else ['order_no'])))
    return s
state=sorted_state(state);(root/'trace.json').write_text(json.dumps(trace),encoding='utf-8')
result={'scope':protocol['scope'],'goal_complete':False,'functional_only':args.functional_only,'protocol':protocol,'root':str(root),'blocks':[],
        'sha256':{str(p.relative_to(repo)):hashlib.sha256(p.read_bytes()).hexdigest() for p in [pathlib.Path(__file__),here/'ready-business-protocol.json',here/'host_probe.py',repo/'harness/flashdb_harness/priced_order_sql.py',repo/'target/release/flashdb-session.exe',root/'trace.json']}}
def publish():(root/'result.json').write_text(json.dumps(result,indent=2),encoding='utf-8')
def quiet(seconds):
    samples=[]
    while time.monotonic()<deadline:
        observation=host.observation(5);samples=samples+[observation] if host.quiet(observation) else []
        if len(samples)*5>=seconds:return samples
        result['waiting']={'epoch':time.time(),'quiet_seconds':len(samples)*5,'last':observation};publish()
    raise TimeoutError('bounded wait expired; no qualified write result')
def distribution(samples):
    ordered=sorted(samples)
    return {k:ordered[max(0,math.ceil(len(ordered)*q)-1)] for k,q in [('p50',.5),('p99',.99),('max',1)]}
def sql_snapshot(c):
    s={}
    for entity,fields in FIELDS.items():
        if entity=='Line':keys=['order_no']+[f for f in fields if f!='order_ref'];sql='SELECT o.order_no,'+','.join('l.'+quote(f) for f in keys[1:])+' FROM "Line" l JOIN "Order" o ON o._handle=l.order_ref'
        else:keys=list(fields);sql='SELECT '+','.join(map(quote,keys))+' FROM '+quote(entity)
        s[entity]=[dict(zip(keys,row)) for row in c.execute(sql)]
    return sorted_state(s)
def native_snapshot(c):
    s={}
    for entity,fields in FIELDS.items():
        rows=[];cursor=None
        while True:
            query={'version':1,'params':{'cursor':cursor},'blocks':{'q':{'find':{'entity':entity,'select':list(fields)+['_ref'],'order_by':['_ref'],'limit':1000,'after':{'param':'cursor'}}}}}
            data=c.call({'op':'read','request':query});rows+=data['blocks']['q'];cursor=data.get('continuations',{}).get('q')
            if cursor is None:break
        s[entity]=rows
    identities={r['_ref']:r['order_no'] for r in s['Order']}
    for entity,rows in s.items():
        for row in rows:
            row.pop('_ref')
            if entity=='Line':row['order_no']=identities[row.pop('order_ref')]
    return sorted_state(s)
@contextlib.contextmanager
def arm(name,label,pgconfig):
    location=root/(label+'-'+name);location.mkdir()
    if name.startswith('native'):
        subprocess.run([str(repo/'target/release/flashdb-db.exe'),'create-btree',str(location/'instance'),str(schema)],check=True,capture_output=True,timeout=60)
        with NativeSession(repo/'target/release/flashdb-session.exe',location/'instance',location/'native.stderr','--no-disk-adaptation','--group-policy='+('adaptive' if name.endswith('adaptive') else 'fixed16')) as c:
            seed={'mutations':[{'op':'insert','entity':'Product','row':{'sku':sku,'price':price,'stock':stock}} for sku,price in [('A',125),('B',240)]]}
            assert c.call({'op':'atomic','request':seed})['main']['status']=='committed'
            def execute(batch):
                response=c.call({'op':'batch','requests':[dict(program,params=p) for p in batch]})
                return [normalize_native(r) for r in response['requests']],response['durability_groups']
            yield execute,lambda:native_snapshot(c),lambda:c.call({'op':'inspect'}),None
    elif name=='sqlite':
        with sqlite3.connect(location/'sqlite.db') as c:
            c.execute('PRAGMA journal_mode=WAL');c.execute('PRAGMA synchronous=FULL');c.execute('PRAGMA foreign_keys=ON');c.execute('PRAGMA cache_size=-32768');create(c,'sqlite')
            c.executemany('INSERT INTO "Product"(sku,price,stock) VALUES (?,?,?)',[('A',125,stock),('B',240,stock)]);c.commit()
            settings={k:c.execute('PRAGMA '+k).fetchone()[0] for k in ['journal_mode','synchronous','foreign_keys','wal_autocheckpoint','cache_size']}
            assert settings['synchronous']==2 and settings['foreign_keys']==1 and settings['wal_autocheckpoint']==1000
            def execute(batch):
                c.execute('BEGIN IMMEDIATE')
                try:outputs=[execute_sqlite(c,p) for p in batch];c.commit()
                except BaseException:c.rollback();raise
                return outputs,1
            yield execute,lambda:sql_snapshot(c),lambda:settings,None
    else:
        database='ready_'+str(time.time_ns())
        with psycopg.connect(dbname='postgres',**pgconfig) as admin:
            admin.execute('CREATE DATABASE '+quote(database))
            try:
                with psycopg.connect(dbname=database,**pgconfig) as c:
                    create(c,'postgres')
                    for sku,price in [('A',125),('B',240)]:c.execute('INSERT INTO "Product"(sku,price,stock) VALUES (%s,%s,%s)',(sku,price,stock))
                    settings={k:c.execute('SHOW '+k).fetchone()[0] for k in ['server_version','fsync','synchronous_commit','shared_buffers','work_mem']};assert settings['fsync']=='on' and settings['synchronous_commit']=='on'
                    def execute(batch):
                        with c.transaction():
                            with c.pipeline():
                                cursors=[]
                                for p in batch:
                                    order,lines=params(p);cursors.append(c.execute('SELECT flashdb_priced_order(%s,%s::jsonb)',(order,json.dumps(lines)),prepare=True))
                            outputs=[cursor.fetchone()[0] for cursor in cursors]
                        return outputs,1
                    yield execute,lambda:sql_snapshot(c),lambda:settings,int((root/'pgdata/postmaster.pid').read_text().splitlines()[0])
            finally:admin.execute('DROP DATABASE '+quote(database))
def measure(name,label,pgconfig):
    setup_started=time.perf_counter_ns()
    with arm(name,label,pgconfig) as (execute,snapshot,diagnostics,pgpid):
        setup_ns=time.perf_counter_ns()-setup_started
        initial=diagnostics();pre=[] if args.functional_only else quiet(5);observations=[];stop=threading.Event();ready=threading.Event();previous={};last=time.monotonic()
        def monitor():
            nonlocal previous,last
            def processes():
                found={}
                for pid in [os.getpid()]+([pgpid] if pgpid else []):
                    try:
                        parent=psutil.Process(pid)
                        for p in [parent]+parent.children(recursive=True):found[(p.pid,p.create_time())]=p
                    except psutil.Error:pass
                return found
            def sample():
                nonlocal previous,last
                now=time.monotonic();cpu=0;private=0;private_known=True;rss=0
                for key,p in processes().items():
                    try:
                        times=p.cpu_times();value=times.user+times.system;cpu+=max(0,value-previous.get(key,value));previous[key]=value;m=p.memory_info();value=getattr(m,'private',None);private_known &= value is not None;private+=value or 0;rss+=m.rss
                    except psutil.Error:pass
                interval=max(now-last,.000001);last=now
                return {'owned_cpu_percent_lower_bound':cpu/interval/(psutil.cpu_count() or 1)*100,'working_set_sum_shared_pages_may_repeat':rss,'private_sum':private if private_known else None}
            sample();ready.set()
            while True:
                observation=host.observation(1);observation.update(sample());observation['foreign_cpu_estimate_upper_bound']=max(0,observation['cpu_percent']-observation['owned_cpu_percent_lower_bound']);observations.append(observation)
                if stop.is_set():break
        worker=threading.Thread(target=monitor,daemon=True);worker.start();assert ready.wait(timeout=10),'resource monitor not ready';offset=0;records=[];digest=hashlib.sha256()
        try:
            for phase in phases:
                samples=[];groups=0;started=time.perf_counter_ns()
                for _ in range(phase['calls']):
                    batch=trace[offset:offset+phase['batch']];before=time.perf_counter_ns();outputs,count=execute(batch);samples.append(time.perf_counter_ns()-before);groups+=count
                    assert outputs==expected[offset:offset+len(batch)],(name,offset,outputs)
                    digest.update(json.dumps(outputs,sort_keys=True,separators=(',',':')).encode());offset+=len(batch)
                records.append({'phase':phase,'acknowledged_requests':phase['batch']*phase['calls'],'batch_ack_ns':distribution(samples),'sum_service_ns':sum(samples),'amortized_service_ns_per_request':sum(samples)/(phase['batch']*phase['calls']),'elapsed_including_verification_ns':time.perf_counter_ns()-started,'durability_groups':groups,'diagnostics':diagnostics()})
        finally:stop.set();worker.join(timeout=5)
        post=[] if args.functional_only else [host.observation(5)];final=diagnostics();actual=snapshot();assert actual==state,(name,'final state mismatch')
        return {'name':name,'setup_ns':setup_ns,'pre':pre,'post':post,'during':observations,'initial':initial,'final':final,'phases':records,'result_sha256':digest.hexdigest(),'final_state_sha256':hashlib.sha256(json.dumps(actual,sort_keys=True).encode()).hexdigest(),
                'os_file_cache_bytes':None,'physical_io_attribution':None,'eligible':bool(not args.functional_only and observations and all(host.quiet(x) for x in post) and all(x['available_bytes']>=8*1024**3 and x['foreign_cpu_estimate_upper_bound']<=10 for x in observations))}
with native_postgres(data_directory=root/'pgdata') as pgconfig:
    rng=random.Random(protocol['seed'])
    for repetition in range(1 if args.functional_only else protocol['repetitions']):
        for attempt in range(1 if args.functional_only else 3):
            block={'repetition':repetition,'attempt':attempt,'quiet_start':[] if args.functional_only else quiet(60),'arms':[]};result['blocks'].append(block);names=protocol['arms'][:];rng.shuffle(names);block['order']=names;publish()
            for name in names:block['arms'].append(measure(name,'block-'+str(len(result['blocks'])),pgconfig));publish()
            assert len({a['result_sha256'] for a in block['arms']})==1 and len({a['final_state_sha256'] for a in block['arms']})==1
            block['eligible']=all(a['eligible'] for a in block['arms']);publish()
            if args.functional_only or block['eligible']:break
        else:raise RuntimeError('three paired business blocks ineligible; retain all raw results')
result['complete']=True;result['assessment_eligible']=not args.functional_only;result.pop('waiting',None);publish();print(json.dumps({'result':str(root/'result.json'),'complete':True,'eligible':result['assessment_eligible']}))
