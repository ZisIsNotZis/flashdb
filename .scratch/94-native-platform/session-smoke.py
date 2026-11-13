"""Actual persistent-process API, learning, batching and acknowledged crash/reopen.

This is a functional check; no elapsed time is used as a capacity result.
"""
import json
import hashlib
import os
from pathlib import Path
import queue
import subprocess
import threading

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parents[1]
RUN = ROOT / ('atomic-demo-session-' + str(os.getpid()))
RUN.mkdir()
INSTANCE = RUN / 'instance'
CLI = REPO / 'target/debug/flashdb-db.exe'
SESSION = REPO / 'target/debug/flashdb-session.exe'
FLAGS = subprocess.CREATE_NO_WINDOW if os.name == 'nt' else 0


def one(*args):
    result = subprocess.run([str(CLI), *map(str, args)], capture_output=True,
                            text=True, encoding='utf-8', timeout=40, creationflags=FLAGS)
    if result.returncode:
        raise RuntimeError(result.stderr)
    return json.loads(result.stdout)


def session(commands, *options):
    result = subprocess.run([str(SESSION), str(INSTANCE), *options],
                            input=''.join(json.dumps(command) + '\n' for command in commands),
                            capture_output=True, text=True, encoding='utf-8',
                            timeout=40, creationflags=FLAGS)
    if result.returncode:
        raise RuntimeError(result.stderr)
    return [json.loads(line) for line in result.stdout.splitlines()]


schema = {'version': 1, 'entities': {'E': {'fields': {
    'n': {'type': 'integer'}, 'group': {'type': 'text'}, 'v': {'type': 'integer'}},
    'unique': {'n': ['n']}}}}
path = RUN / 'schema.json'; path.write_text(json.dumps(schema))
one('create', INSTANCE, path)
seed = {'op': 'atomic', 'request': {'mutations': [
    {'op': 'insert', 'entity': 'E', 'row': {'n': n, 'group': 'G' + str(n % 20), 'v': 0}}
    for n in range(200)]}}
read = {'op': 'read', 'request': {'version': 1, 'blocks': {'q': {'find': {
    'entity': 'E', 'where': {'group': {'value': 'G0'}},
    'select': ['n', 'group', 'v'], 'order_by': ['n'], 'limit': 1000}}}}}
initial = session([seed] + [read] * 5 + [{'op': 'inspect'}])
assert initial[0]['ok'] and initial[0]['result']['main']['status'] == 'committed'
assert all(item['result']['work']['q']['access_path'] == 'scan' for item in initial[1:5])
learned = initial[5]['result']
assert learned['work']['q']['access_path'] == 'learned_secondary'
assert learned['work']['q']['rows_examined'] == 10
stats = initial[-1]['result']['adaptation']
assert stats['rows_collected'] == 200 and stats['representations'] == 1
off = session([read] * 5, '--no-adaptation')
assert all(item['result']['blocks'] == learned['blocks'] for item in off)
assert all(item['result']['work']['q']['rows_examined'] == 200 for item in off)

returning = {'version': 1, 'blocks': {'q': {'find': {'entity': 'E',
    'where': {'n': {'value': 0}}, 'select': ['v'], 'order_by': ['v'], 'limit': 1}}}}
adjust = {'mutations': [{'op': 'adjust_one', 'entity': 'E', 'where': {'n': 0}, 'field': 'v', 'delta': 1}], 'returning': returning}
read_path = RUN / 'returning.json'; read_path.write_text(json.dumps(returning))
replies = session([{'op': 'unknown'}, {'op': 'batch', 'requests': [adjust] * 40},
                   {'op': 'checkpoint'}, {'op': 'read', 'request': returning}])
assert not replies[0]['ok'] and not replies[0]['error']['requires_reopen']
batch = replies[1]['result']
assert batch['durability_groups'] == 3
assert [item['returned']['q'][0]['v'] for item in batch['requests']] == list(range(1, 41))
assert replies[-1]['result']['blocks']['q'] == [{'v': 40}]

# Kill only the process this check owns after reading its acknowledged response.
process = subprocess.Popen([str(SESSION), str(INSTANCE)], stdin=subprocess.PIPE,
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                           text=True, encoding='utf-8', creationflags=FLAGS)
responses = queue.Queue()
threading.Thread(target=lambda: responses.put(process.stdout.readline()), daemon=True).start()
try:
    process.stdin.write(json.dumps({'op': 'atomic', 'request': adjust}) + '\n')
    process.stdin.flush()
    acknowledged = json.loads(responses.get(timeout=40))
    assert acknowledged['result']['returned']['q'] == [{'v': 41}]
    # The live session must retain the directory lease across calls.
    blocked = subprocess.run([str(CLI), 'read', str(INSTANCE), str(read_path)], capture_output=True, timeout=15, creationflags=FLAGS)
    assert blocked.returncode != 0
finally:
    process.kill()
    process.wait(timeout=15)
    process.stdin.close(); process.stdout.close(); process.stderr.close()
recovered = session([{'op': 'read', 'request': returning}])
assert recovered[0]['result']['blocks']['q'] == [{'v': 41}]

record = {'scope': 'native persistent-process correctness, not performance/power-loss proof',
          'native_executable_sha256':hashlib.sha256(SESSION.read_bytes()).hexdigest(),
          'learned_work': {'scan_rows': 200, 'indexed_rows': 10, 'same_results': True},
          'adaptation': stats, 'batch_requests': 40, 'durability_groups': 3,
          'invalid_command_session_continues': True, 'acknowledged_process_kill_reopen': True,
          'single_writer_lease': True}
(ROOT / 'session-smoke.json').write_text(json.dumps(record, indent=2), encoding='utf-8')
print(json.dumps(record, indent=2))
