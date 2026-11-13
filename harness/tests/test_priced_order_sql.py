import sqlite3
import pytest
from flashdb_harness.priced_order_sql import create,execute_sqlite,cancel_sqlite

@pytest.fixture
def db():
    connection=sqlite3.connect(':memory:')
    connection.execute('PRAGMA foreign_keys=ON')
    create(connection,'sqlite')
    connection.executemany('INSERT INTO "Product"(sku,price,stock) VALUES (?,?,?)',[('A',125,10),('B',240,20)])
    connection.commit()
    yield connection
    connection.close()

def test_stored_prices_and_repeated_skus_are_one_atomic_order(db):
    with db:
        result=execute_sqlite(db,{'order_no':'one','lines':[{'sku':'A','qty':2},{'sku':'B','qty':3},{'sku':'A','qty':1}]})
    assert result['status']=='committed'
    assert result['returned']['order']==[{'order_no':'one','total':1095}]
    assert [row['line_no'] for row in result['returned']['lines']]==[0,1,2]
    assert dict(db.execute('SELECT sku,stock FROM "Product"'))=={'A':7,'B':17}

def test_a_late_condition_miss_reverts_earlier_lines_and_fallback_sees_original_state(db):
    with db:
        result=execute_sqlite(db,{'order_no':'miss','lines':[{'sku':'A','qty':4},{'sku':'A','qty':7}]})
    assert result=={'status':'condition_failed','returned':{'order':[],'lines':[]}}
    assert db.execute('SELECT stock FROM "Product" WHERE sku=?',('A',)).fetchone()==(10,)
    assert db.execute('SELECT order_no,stock_seen FROM "Rejected"').fetchall()==[('miss',10)]
    assert db.execute('SELECT count(*) FROM "Line"').fetchone()==(0,)

def test_duplicate_identity_is_a_constraint_result_without_condition_fallback(db):
    call={'order_no':'same','lines':[{'sku':'A','qty':1}]}
    with db:
        first=execute_sqlite(db,call);second=execute_sqlite(db,call)
    assert second['status']=='constraint_violation'
    assert first['returned']['order']==[{'order_no':'same','total':125}]
    assert second['returned'] is None
    assert db.execute('SELECT count(*) FROM "Rejected"').fetchone()==(0,)
    assert db.execute('SELECT stock FROM "Product" WHERE sku=?',('A',)).fetchone()==(9,)

def test_checked_amount_overflow_does_not_fall_back_or_leave_partial_order(db):
    db.execute('UPDATE "Product" SET price=? WHERE sku=?',((1<<63)-1,'A'));db.commit()
    with pytest.raises(ValueError),db:
        execute_sqlite(db,{'order_no':'overflow','lines':[{'sku':'B','qty':1},{'sku':'A','qty':2}]})
    assert db.execute('SELECT count(*) FROM "Order"').fetchone()==(0,)
    assert db.execute('SELECT stock FROM "Product" WHERE sku=?',('B',)).fetchone()==(20,)
    assert db.execute('SELECT count(*) FROM "Rejected"').fetchone()==(0,)

def test_cancel_uses_stored_lines_and_restores_repeated_skus(db):
    with db:
        execute_sqlite(db,{'order_no':'one','lines':[{'sku':'A','qty':2},{'sku':'B','qty':3},{'sku':'A','qty':1}]})
        result=cancel_sqlite(db,'one')
    assert result=={'status':'committed','returned':{'order':[],'lines':[],'products':[{'sku':'A','stock':10},{'sku':'B','stock':20}]}}
    assert db.execute('SELECT count(*) FROM "Line"').fetchone()==(0,)
    assert cancel_sqlite(db,'one')=={'status':'condition_failed','returned':None}

@pytest.mark.parametrize('overflow',[False,True])
def test_cancel_late_failure_reverts_earlier_stock_and_line_changes(db,overflow):
    with db:
        execute_sqlite(db,{'order_no':'one','lines':[{'sku':'A','qty':2},{'sku':'B','qty':3}]})
        if overflow:db.execute('UPDATE "Product" SET stock=? WHERE sku=?',((1<<63)-1,'B'))
        else:db.execute('DELETE FROM "Product" WHERE sku=?',('B',))
    if overflow:
        with pytest.raises(ValueError):cancel_sqlite(db,'one')
    else:assert cancel_sqlite(db,'one')['status']=='condition_failed'
    assert db.execute('SELECT stock FROM "Product" WHERE sku=?',('A',)).fetchone()==(8,)
    assert db.execute('SELECT count(*) FROM "Line"').fetchone()==(2,)
    assert db.execute('SELECT count(*) FROM "Order"').fetchone()==(1,)
