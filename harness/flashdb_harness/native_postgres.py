"""Own a stopped project-local Windows test cluster for one bounded check."""
from contextlib import contextmanager
import os
import json
from pathlib import Path
import subprocess
import sys


@contextmanager
def native_postgres(*, data_directory=None):
    if sys.platform != 'win32':
        raise RuntimeError('native_postgres is a Windows functional-test helper')
    tools = Path(os.environ.get('FLASHDB_TOOL_ROOT', str(Path(os.environ['LOCALAPPDATA'])/'flashdb'/'tools')))
    control, data = tools/'pgsql'/'bin'/'pg_ctl.exe', tools/'pgdata'
    if not control.is_file():
        raise RuntimeError('restore the project-local PostgreSQL bundle first')
    if data_directory is not None:
        # Use a fresh cluster beside the other database arms so a benchmark does
        # not compare different volumes. Never adopt or replace an existing dir.
        data = Path(data_directory).resolve()
        data.mkdir(parents=False, exist_ok=False)
        process = subprocess.run([str(tools/'pgsql'/'bin'/'initdb.exe'),
            '-D', str(data), '-U', 'flashdb_dev', '-A', 'trust',
            '--encoding=UTF8', '--locale=C'], capture_output=True, timeout=180,
            creationflags=subprocess.CREATE_NO_WINDOW)
        (data/'flashdb-initdb.out').write_bytes(process.stdout+process.stderr)
        if process.returncode:
            raise RuntimeError('fresh PostgreSQL initialization failed; inspect '+str(data/'flashdb-initdb.out'))
        (data/'flashdb-owner.json').write_text(json.dumps({'owner':'flashdb-native-test-cluster','version':1}),encoding='utf-8')
    if not (data/'PG_VERSION').is_file():
        raise RuntimeError('restore the project-local PostgreSQL cluster first')
    lock = tools/'dev-pg.lock'
    descriptor = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    attempted = False

    def run(*args):
        # A server child can inherit pipe handles on Windows. File-backed output
        # lets this wait for pg_ctl itself, independent of server descendants.
        log = data/'flashdb-control.out' if data_directory is not None else tools/'pg-control.out'
        with log.open('ab') as output:
            start = output.tell()
            process = subprocess.Popen([str(control), '-D', str(data), *map(str,args)],
                                       stdout=output, stderr=subprocess.STDOUT,
                                       creationflags=subprocess.CREATE_NO_WINDOW)
            try:
                # This bounds control-process lifetime, not DB request latency.
                # On a busy Windows host, launching/exiting pg_ctl can consume
                # part of the budget before/after the server's own bounded wait.
                code = process.wait(timeout=180)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
                raise
        return code, log.read_bytes()[start:].decode('utf-8', errors='replace')

    try:
        if run('status')[0] == 0:
            raise RuntimeError('project cluster already running; refusing to take ownership')
        attempted = True
        server_log = data/'flashdb-server.log' if data_directory is not None else tools/'pg-server.log'
        code, output = run('-l', server_log, '-o', '-h 127.0.0.1 -p 55439', '-t', '120', '-w', 'start')
        if code:
            raise RuntimeError(output)
        # Connection/backend creation is test setup, outside measured requests.
        # Under observed ~90% foreign CPU load Windows backend startup exceeded
        # five seconds although the server was ready. Keep setup bounded without
        # changing query deadlines, durability or any benchmark latency ceiling.
        yield dict(host='127.0.0.1',port=55439,user='flashdb_dev',connect_timeout=30,autocommit=True)
    finally:
        try:
            if attempted and run('status')[0] == 0:
                code, output = run('-m','fast','-t','120','-w','stop')
                if code:
                    raise RuntimeError('project PostgreSQL shutdown failed: '+output)
        finally:
            os.close(descriptor)
            lock.unlink()
