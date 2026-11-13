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
