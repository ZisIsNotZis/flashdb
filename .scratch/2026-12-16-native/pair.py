"""Run only on trusted local builds, on a Windows-mounted directory in WSL."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile


def digest(data):
    return hashlib.sha256(data).hexdigest()


def check(ok, message):
    if not ok:
        raise ValueError(message)


def verify(package, source, root, suffix):
    with zipfile.ZipFile(package) as archive:
        prefix, = {p.split('/')[0] for p in archive.namelist()}
        manifest = json.loads(archive.read(prefix+'/BUILD.json'))
        files = manifest['files']
        names = [prefix+'/'+name for name in [*files, 'BUILD.json']]
        check(sorted(names)==sorted(archive.namelist()),'file set')
        for name, sha in files.items():
            check(digest(archive.read(prefix+'/'+name))==sha,name)
        for name, sha in manifest['inputs'].items():
            check(digest(source.read('flashdb-source/'+name))==sha,name)
        archive.extractall(root)
    folder = root/prefix
    exe = folder/('flashdb-db'+suffix)
    if not suffix:
        exe.chmod(0o755)
    def call(*args):
        proc = subprocess.run([exe,*args],cwd=folder,capture_output=True,timeout=90)
        check(proc.returncode==0,proc.stderr)
        return json.loads(proc.stdout)
    print(manifest['host'],len(files),'files',len(manifest['inputs']),'inputs')
    return call, manifest['inputs']


def transfer(first, second, path):
    def atomic(call, filename):
        result = call('atomic',path,'examples/'+filename+'.json')
        check(result['main']['status']=='committed',result)
        return result.get('returned')
    check(first('create',path,'examples/server-priced-order-schema.json')['backend']=='btree','backend')
    atomic(first,'server-priced-order-seed')
    order = atomic(second,'server-priced-order')
    check(order['order'][0]['total']==1095 and len(order['lines'])==3,order)
    expected = {'products':[{'sku':'A','stock':10},{'sku':'B','stock':20}],'order':[],'lines':[]}
    check(atomic(first,'cancel-priced-order')==expected,'first cancel')
    # Reuse the same number after deletion across another process boundary.
    repeated = atomic(second,'server-priced-order')
    check(repeated['order'][0]['total']==1095 and len(repeated['lines'])==3,repeated)
    check(atomic(second,'cancel-priced-order')==expected,'second cancel')
    print(path,'two placements and cancellations, stock A=10 B=20')


if __name__ == '__main__':
    source, linux, windows = map(Path,sys.argv[1:])
    with tempfile.TemporaryDirectory(dir=source.resolve().parent) as tmp, zipfile.ZipFile(source) as z:
        a,x = verify(linux,z,Path(tmp),'')
        b,y = verify(windows,z,Path(tmp),'.exe')
        check(x==y and len(x)>0,'source sets differ')
        transfer(a,b,'../linux-first')
        transfer(b,a,'../windows-first')
