"""Three-engine native parity for stored-price atomic business intent."""
import copy,hashlib,json,pathlib,sqlite3,subprocess,sys,time
import psycopg
repo=pathlib.Path(__file__).resolve().parents[2];sys.path.insert(0,str(repo/'harness'))
from flashdb_harness.native_postgres import native_postgres
from flashdb_harness.native_session import NativeSession
from flashdb_harness.priced_order_sql import create,execute_sqlite,execute_postgres,normalize_native,FIELDS,cancel_sqlite,cancel_postgres
root=pathlib.Path(__file__).parent/('cancel-order-parity-'+str(time.time_ns()));root.mkdir()
creator=repo/'target/release/flashdb-db.exe';exe=repo/'target/release/flashdb-session.exe'
program=json.loads((repo/'examples/server-priced-order.json').read_text());seed=json.loads((repo/'examples/server-priced-order-seed.json').read_text())
trace=[{'order_no':'O-1','lines':[{'sku':'A','qty':2},{'sku':'B','qty':3},{'sku':'A','qty':1}]},
       {'order_no':'O-2','lines':[{'sku':'A','qty':4},{'sku':'A','qty':4}]},
       {'order_no':'O-3','lines':[{'sku':'B','qty':1},{'sku':'missing','qty':1}]},
       {'order_no':'O-1','lines':[{'sku':'A','qty':1}]},
       {'order_no':'O-4','lines':[{'sku':'B','qty':2},{'sku':'A','qty':1}]},
       {'order_no':'O-5','lines':[]}]
(root/'trace.json').write_text(json.dumps(trace,indent=2),encoding='utf-8')
cancel_trace=['O-1','O-1','O-4','missing','O-5'];cancel_program=json.loads((repo/'examples/cancel-priced-order.json').read_text())
records=[]
def sql_state(c,dialect):
    result={}
    for entity,fields in FIELDS.items():
        if entity=='Line':
            keys=['order_no']+[f for f in fields if f!='order_ref']
            sql='SELECT o.order_no,'+','.join('l."'+f+'"' for f in keys[1:])+' FROM "Line" l JOIN "Order" o ON o._handle=l.order_ref ORDER BY o.order_no,l.line_no'
        else:
            keys=list(fields);sql='SELECT '+','.join('"'+f+'"' for f in keys)+' FROM "'+entity+'" ORDER BY '+('sku' if entity=='Product' else 'order_no')
        result[entity]=[dict(zip(keys,row)) for row in c.execute(sql)]
    return result
instance=root/'native-instance'
subprocess.run([str(creator),'create-btree',str(instance),str(repo/'examples/server-priced-order-schema.json')],check=True,capture_output=True,timeout=60)
with NativeSession(exe,instance,root/'native.stderr') as native:
    assert native.call({'op':'atomic','request':seed})['main']['status']=='committed'
    outcomes=[]
    for parameters in trace:
        request=copy.deepcopy(program);request['params']=parameters
        outcomes.append(normalize_native(native.call({'op':'atomic','request':request})))
    for order_no in cancel_trace:
        request=copy.deepcopy(cancel_program);request['params']={'order_no':order_no}
        value=native.call({'op':'atomic','request':request})
        assert value.get('read_error') is None,value
        rows=value.get('returned')
        if rows is not None:rows={k:[{f:v for f,v in r.items() if f!='_ref'} for r in rs] for k,rs in rows.items()}
        outcomes.append({'status':value['main']['status'],'returned':rows})
    blocks={entity:{'find':{'entity':entity,'select':list(fields)+['_ref'],'order_by':['sku' if entity=='Product' else 'line_no' if entity=='Line' else 'order_no'],'limit':1000}} for entity,fields in FIELDS.items()}
    state=native.call({'op':'read','request':{'version':1,'blocks':blocks}})['blocks']
    order_ids={r['_ref']:r['order_no'] for r in state['Order']}
    for entity,rows in state.items():
        for row in rows:
            row.pop('_ref')
            if entity=='Line':row['order_no']=order_ids[row.pop('order_ref')]
        rows.sort(key=lambda r:tuple(r[k] for k in (['order_no','line_no'] if entity=='Line' else ['sku'] if entity=='Product' else ['order_no'])))
    records.append({'engine':'native','outcomes':outcomes,'state':state,'diagnostics':native.call({'op':'inspect'})})
with sqlite3.connect(root/'sqlite.db') as c:
    c.execute('PRAGMA journal_mode=WAL');c.execute('PRAGMA synchronous=FULL');c.execute('PRAGMA foreign_keys=ON')
    create(c,'sqlite')
    c.executemany('INSERT INTO "Product"(sku,price,stock) VALUES (?,?,?)',[(r['row']['sku'],r['row']['price'],r['row']['stock']) for r in seed['mutations']]);c.commit()
    outcomes=[]
    for parameters in trace:
        with c:outcomes.append(execute_sqlite(c,parameters))
    for order_no in cancel_trace:
        with c:outcomes.append(cancel_sqlite(c,order_no))
    settings={k:c.execute('PRAGMA '+k).fetchone()[0] for k in ['journal_mode','synchronous','foreign_keys','wal_autocheckpoint']}
    assert settings=={'journal_mode':'wal','synchronous':2,'foreign_keys':1,'wal_autocheckpoint':1000}
    records.append({'engine':'sqlite','version':sqlite3.sqlite_version,'settings':settings,'outcomes':outcomes,'state':sql_state(c,'sqlite')})
with native_postgres(data_directory=root/'pgdata') as config:
    with psycopg.connect(dbname='postgres',**config) as c:
        # The fresh owned cluster is used only by this proof.
        create(c,'postgres')
        for mutation in seed['mutations']:
            row=mutation['row'];c.execute('INSERT INTO "Product"(sku,price,stock) VALUES (%s,%s,%s)',(row['sku'],row['price'],row['stock']))
        outcomes=[execute_postgres(c,parameters) for parameters in trace]
        outcomes.extend(cancel_postgres(c,order_no) for order_no in cancel_trace)
        settings={k:c.execute('SHOW '+k).fetchone()[0] for k in ['server_version','fsync','synchronous_commit','shared_buffers','work_mem']}
        assert settings['fsync']=='on' and settings['synchronous_commit']=='on'
        records.append({'engine':'postgres','settings':settings,'outcomes':outcomes,'state':sql_state(c,'postgres')})
(root/"observed.json").write_text(json.dumps(records,indent=2),encoding="utf-8")
for record in records[1:]:
    assert record['outcomes']==records[0]['outcomes'],record
    assert record['state']==records[0]['state'],record
result={'scope':'equivalent stored-price whole business call, normal SQL/constraints and durable transactions',
        'timing_valid_for_performance_claim':False,'goal_complete':False,'root':str(root),'records':records,
        'sha256':{str(p.relative_to(repo)):hashlib.sha256(p.read_bytes()).hexdigest() for p in [repo/'examples/cancel-priced-order.json',pathlib.Path(__file__),repo/'harness/flashdb_harness/priced_order_sql.py',creator,exe,root/'trace.json']}}
(root/'result.json').write_text(json.dumps(result,indent=2),encoding='utf-8')
print(json.dumps({'result':str(root/'result.json'),'three_engines_equal':True}))
