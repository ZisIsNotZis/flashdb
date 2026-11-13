import json
from pathlib import Path
import sqlite3
import pytest
from flashdb_harness.read_request_sql import compile_request, execute, seed

EXAMPLES = Path(__file__).resolve().parents[2] / 'examples'


@pytest.fixture
def case():
    connection = sqlite3.connect(':memory:')
    data = json.loads((EXAMPLES / 'order-summary-data.json').read_text())
    request = json.loads((EXAMPLES / 'order-summary.json').read_text())
    seed(connection, data, 'sqlite')
    yield connection, request
    connection.close()


def test_whole_request_preserves_composite_associations_and_all_children(case):
    connection, request = case
    result = execute(connection, request, 'sqlite')
    assert [r['order_no'] for r in result['orders']] == ['O1', 'O2']
    assert [r['movement_no'] for r in result['movements']] == ['M1', 'M4', 'M2']
    assert result['stock'] == [dict(sku='A', loc='X', on_hand=2), dict(sku='B', loc='Y', on_hand=10)]


def test_no_parent_produces_no_descendants(case):
    connection, request = case
    request['params']['customer'] = 'absent'
    assert all(not rows for rows in execute(connection, request, 'sqlite').values())


def test_parameters_are_data_and_unknown_identifiers_are_rejected(case):
    connection, request = case
    request['params']['customer'] = "C42' OR 1=1 --"
    assert execute(connection, request, 'sqlite')['orders'] == []
    request['blocks']['stock']['find']['select'] = ['sku"; DROP TABLE Stock;--']
    with pytest.raises(ValueError):
        compile_request(request, 'sqlite')
    assert connection.execute('SELECT COUNT(*) FROM Stock').fetchone()[0] == 4


def test_missing_source_projection_is_not_an_independent_in_filter(case):
    _, request = case
    request['blocks']['movements']['find']['select'].remove('loc')
    with pytest.raises(ValueError):
        compile_request(request, 'sqlite')


def test_semijoin_uses_a_normal_child_lookup_index_instead_of_a_correlated_full_scan():
    connection=sqlite3.connect(':memory:')
    try:
        connection.execute('CREATE TABLE Parent (_handle INTEGER PRIMARY KEY,g BIGINT)')
        connection.execute('CREATE TABLE Child (_handle INTEGER PRIMARY KEY,g BIGINT,n BIGINT)')
        connection.execute('CREATE INDEX child_group ON Child(g,n)')
        connection.execute('INSERT INTO Parent VALUES (1,7)')
        connection.executemany('INSERT INTO Child VALUES (?,?,?)',((n+1,n%100,n) for n in range(1000)))
        request={'version':1,'blocks':{
            'parent':{'find':{'entity':'Parent','select':['g'],'order_by':['g'],'limit':1}},
            'children':{'needs':['parent'],'find':{'entity':'Child','join':{'from':'parent','on':{'g':'g'}},'select':['n'],'order_by':['n'],'limit':1000}}}}
        catalog={'Parent':{'g':'BIGINT'},'Child':{'g':'BIGINT','n':'BIGINT'}}
        sql,params=compile_request(request,'sqlite',catalog)
        plan=[row[-1] for row in connection.execute('EXPLAIN QUERY PLAN '+sql,params)]
        assert any('SEARCH d USING COVERING INDEX child_group' in step for step in plan),plan
        assert execute(connection,request,'sqlite',catalog)['children']==[{'n':n} for n in range(7,1000,100)]
    finally:
        connection.close()


def test_keyset_is_null_first_lexicographic_with_identity_ties_and_bound_cursor_values():
    connection=sqlite3.connect(':memory:')
    try:
        connection.execute('CREATE TABLE E (_handle INTEGER PRIMARY KEY,n BIGINT,g BIGINT,rank BIGINT,label TEXT,enabled BOOLEAN)')
        data=[(1,0,1,None,None,False),(2,1,1,None,None,True),
              (3,2,1,None,'a',False),(4,3,1,-9,'a',False),(5,4,1,-9,'a',False),
              (6,5,1,0,"a' OR 1=1 --",False),(7,6,1,0,'汉字',False),
              (8,7,1,2**63-1,'z',True),(9,8,2,2**63-1,'zz',True)]
        connection.executemany('INSERT INTO E VALUES (?,?,?,?,?,?)',data)
        catalog={'E':{'n':'BIGINT','g':'BIGINT','rank':'BIGINT','label':'TEXT','enabled':'BOOLEAN'}}
        request={'version':1,'params':{'cursor':None},'blocks':{'q':{'find':{
            'entity':'E','where':{'g':{'value':1}},'select':['n'],
            'order_by':['rank','label','enabled'],'limit':2,'after':{'param':'cursor'}}}}}
        assert execute(connection,request,'sqlite',catalog)['q']==[{'n':0},{'n':1}]
        for position,row in enumerate(data[:-1]):
            request['params']['cursor']={'values':[row[3],row[4],bool(row[5])],'reference':row[0]}
            assert execute(connection,request,'sqlite',catalog)['q']==[{'n':n} for n in range(position+1,min(position+3,8))]
        request['params']['cursor']={'values':[0], 'reference':1}
        with pytest.raises(ValueError,match='cursor'):
            compile_request(request,'sqlite',catalog)
    finally:
        connection.close()
