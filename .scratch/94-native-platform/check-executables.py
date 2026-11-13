"""Run native functional phases in one Python environment with explicit outcomes.

This avoids PowerShell stderr/exit-status ambiguity between multiple uv calls.
No timing or backend-capacity claim is made.
"""
from contextlib import redirect_stdout, redirect_stderr
import hashlib
import json
from pathlib import Path
import runpy

ROOT=Path(__file__).resolve().parent
REPO=ROOT.parents[1]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


for name in ('compare-atomic-slice','session-smoke','compare-read-slice'):
    print('checking',name,flush=True)
    try:
        with (ROOT/(name+'-checked.out')).open('w',encoding='utf-8') as log:
            with redirect_stdout(log),redirect_stderr(log):
                runpy.run_path(str(ROOT/(name+'.py')),run_name='__main__')
    except BaseException as error:
        print('FAILED',name,repr(error),flush=True)
        raise
    print('passed',name,flush=True)

atomic=json.loads((ROOT/'atomic-parity.json').read_text(encoding='utf-8'))
session=json.loads((ROOT/'session-smoke.json').read_text(encoding='utf-8'))
read=json.loads((ROOT/'read-parity.json').read_text(encoding='utf-8'))
assert atomic['native_executable_sha256']==digest(REPO/'target/debug/flashdb-db.exe')
assert session['native_executable_sha256']==digest(REPO/'target/debug/flashdb-session.exe')
assert read['native_example_sha256']==digest(REPO/'target/debug/examples/whole_request.exe')
assert read['query_executable_sha256']==digest(REPO/'target/debug/flashdb-query.exe')
assert atomic['sqlite']=={'journal_mode':'wal','synchronous':2,'wal_autocheckpoint':1000}
assert atomic['postgres']['fsync']=='on' and atomic['postgres']['synchronous_commit']=='on'
assert len(atomic['cases'])==6 and all(case['equal_state'] for case in atomic['cases'])
assert read['three_engine_equal'] and session['acknowledged_process_kill_reopen']
record={'scope':'native functional checkpoint; project goal and performance acceptance unfinished',
        'project_goal_complete':False,'atomic_cases':6,'ready_batch_requests':20,
        'persistent_session_batch_requests':40,'acknowledged_process_kill_reopen':True,
        'read_three_engine_equal':True,'sqlite':atomic['sqlite'],'postgres':atomic['postgres'],
        'artifacts':{name:digest(ROOT/name) for name in ('atomic-parity.json','session-smoke.json','read-parity.json','workspace-verified-summary.json')}}
(ROOT/'functional-verified.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
print(json.dumps(record,indent=2))
