import ctypes as c, os, pathlib, json
root=(pathlib.Path(os.environ.get('FLASHDB_TOOL_ROOT', str(pathlib.Path(os.environ['LOCALAPPDATA'])/'flashdb'/'tools')))/'pgsql'/'bin').resolve()
dll_dir=os.add_dll_directory(str(root))
pq=c.CDLL(str(root/'libpq.dll'))
for name, restype, args in [('PQconnectdb',c.c_void_p,[c.c_char_p]),('PQstatus',c.c_int,[c.c_void_p]),('PQerrorMessage',c.c_char_p,[c.c_void_p]),('PQexec',c.c_void_p,[c.c_void_p,c.c_char_p]),('PQresultStatus',c.c_int,[c.c_void_p]),('PQgetvalue',c.c_char_p,[c.c_void_p,c.c_int,c.c_int]),('PQclear',None,[c.c_void_p]),('PQfinish',None,[c.c_void_p])]:
    f=getattr(pq,name); f.restype=restype; f.argtypes=args
conn=pq.PQconnectdb(b'host=127.0.0.1 port=55439 dbname=postgres user=flashdb_dev connect_timeout=5')
if pq.PQstatus(conn)!=0: raise RuntimeError(pq.PQerrorMessage(conn).decode())
def query(sql):
    r=pq.PQexec(conn,sql.encode())
    try:
        status=pq.PQresultStatus(r)
        if status not in (1,2): raise RuntimeError(pq.PQerrorMessage(conn).decode())
        return pq.PQgetvalue(r,0,0).decode() if status==2 else None
    finally: pq.PQclear(r)
try:
    version=query('select version()')
    query('create temporary table smoke(id integer primary key, value integer not null)')
    query('insert into smoke values (1, 7)')
    query('begin')
    query('update smoke set value=9 where id=1')
    query('rollback')
    assert query('select value from smoke where id=1')=='7'
    result={'version':version,'fsync':query('show fsync'),'synchronous_commit':query('show synchronous_commit'),'transaction_rollback':'passed','scope':'native Windows functional smoke only'}
    print(json.dumps(result,ensure_ascii=False))
finally: pq.PQfinish(conn)
