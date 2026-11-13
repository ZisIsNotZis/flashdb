"""Restore the native test distribution to persistent user storage, without a service."""
from pathlib import Path
import runpy
import subprocess
import tarfile
import zipfile

helpers = runpy.run_path(str(Path(__file__).with_name('restore-rust.py')))
root, fetch = helpers['ROOT'], helpers['fetch']
archive = root / 'postgresql-18.6.0-windows-amd64.jar'
fetch('https://repo.maven.apache.org/maven2/io/zonky/test/postgres/embedded-postgres-binaries-windows-amd64/18.6.0/embedded-postgres-binaries-windows-amd64-18.6.0.jar',
      archive, 'b7ef2d03588e0439f0d0a2250f43905f7464f1e96ace47703ceaf79094198150')
if not (root / 'pgsql' / 'bin' / 'postgres.exe').exists():
    with zipfile.ZipFile(archive) as bundle:
        with bundle.open('postgres-windows-x86_64.txz') as source, (root / 'postgres.txz').open('wb') as out:
            import shutil
            shutil.copyfileobj(source, out)
    with tarfile.open(root / 'postgres.txz') as bundle:
        bundle.extractall(root / 'pgsql', filter='data')
subprocess.run([str(root / 'pgsql' / 'bin' / 'postgres.exe'), '--version'], check=True)
data = root / 'pgdata'
if not (data / 'PG_VERSION').exists():
    subprocess.run([str(root / 'pgsql' / 'bin' / 'initdb.exe'), '-D', str(data), '-U', 'flashdb_dev',
                    '-A', 'trust', '-E', 'UTF8', '--locale=C'], check=True)
print('persistent PostgreSQL test cluster ready (stopped):', data)
