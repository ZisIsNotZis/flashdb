"""Actual three-engine read-result parity; intentionally no timing scoreboard."""
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys

import psycopg

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / 'harness'))
from flashdb_harness.read_request_sql import execute, quote, seed
from flashdb_harness.native_postgres import native_postgres

request_path = REPO / 'examples' / 'order-summary.json'
fixture_path = REPO / 'examples' / 'order-summary-data.json'
request = json.loads(request_path.read_text())
fixture = json.loads(fixture_path.read_text())
instance = Path(__file__).parent / f'demo-instance-{os.getpid()}'


def command(args, timeout=40):
    return subprocess.run([str(a) for a in args], cwd=REPO, capture_output=True,
                          text=True, encoding='utf-8', errors='replace', timeout=timeout,
                          creationflags=subprocess.CREATE_NO_WINDOW)


demo = command([REPO / 'target/debug/examples/whole_request.exe', instance])
if demo.returncode:
    raise RuntimeError(demo.stderr)
native = json.loads(demo.stdout)
cli = command([REPO / 'target/debug/flashdb-query.exe', instance, request_path])
if cli.returncode or json.loads(cli.stdout) != native:
    raise RuntimeError('file-based query CLI mismatch: ' + cli.stderr)
with sqlite3.connect(':memory:') as connection:
    seed(connection, fixture, 'sqlite')
    sqlite_result = execute(connection, request, 'sqlite')
assert sqlite_result == native, (sqlite_result, native)

database = 'flashdb_read_' + str(os.getpid())
with native_postgres() as config:
    with psycopg.connect(dbname='postgres', **config) as admin:
        settings = {key: admin.execute('SHOW ' + key).fetchone()[0] for key in ('server_version', 'fsync', 'synchronous_commit')}
        admin.execute('CREATE DATABASE ' + quote(database))
        try:
            with psycopg.connect(dbname=database, **config) as connection:
                seed(connection, fixture, 'postgres')
                postgres_result = execute(connection, request, 'postgres')
            assert postgres_result == native, (postgres_result, native)
        finally:
            admin.execute('DROP DATABASE ' + quote(database))

record = {
    'scope': 'native Windows correctness, not performance or power-loss proof',
    'native_example_sha256': hashlib.sha256((REPO/'target/debug/examples/whole_request.exe').read_bytes()).hexdigest(),
    'query_executable_sha256': hashlib.sha256((REPO/'target/debug/flashdb-query.exe').read_bytes()).hexdigest(),
    'request_sha256': hashlib.sha256(request_path.read_bytes()).hexdigest(),
    'fixture_sha256': hashlib.sha256(fixture_path.read_bytes()).hexdigest(),
    'sqlite_version': sqlite3.sqlite_version,
    'postgres': settings,
    'blocks': native,
    'three_engine_equal': True,
    'native_publication_reopen_equal': True,
    'query_cli_equal': True,
}
Path(__file__).with_name('read-parity.json').write_text(json.dumps(record, indent=2), encoding='utf-8')
print(json.dumps(record, indent=2))
