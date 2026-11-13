"""Package verified native binaries and smoke the Windows bundle with a clean PATH."""
import argparse,hashlib,json,os,pathlib,shutil,subprocess,time,tomllib,zipfile
repo=pathlib.Path(__file__).resolve().parents[1]
parser=argparse.ArgumentParser();parser.add_argument('--windows-build',type=pathlib.Path,required=True);parser.add_argument('--linux-proof',type=pathlib.Path,required=True);args=parser.parse_args()
def sha(path):
    with path.open('rb') as source:return hashlib.file_digest(source,'sha256').hexdigest()
windows=json.loads(args.windows_build.read_text());linux=json.loads(args.linux_proof.read_text())
assert windows['exit_code']==0 and windows['source_unchanged']
for name,digest in windows['canonical_sources'].items():
    assert hashlib.sha256((repo/name).read_bytes().replace(bytes([13,10]),bytes([10]))).hexdigest()==digest,('source changed after release build',name)
assert linux['exit_code']==0 and linux['failed']==0 and linux['inputs_unchanged'] and linux['static_elf_executables']
subprocess.run(['git','diff','--quiet','HEAD','--','engine','Cargo.lock','Cargo.toml','examples'],cwd=repo,check=True)
commit=subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
version=tomllib.loads((repo/'engine/Cargo.toml').read_text())['package']['version']
root=repo/'target/delivery'/('flashdb-'+version+'-'+commit[:8]+'-'+str(time.time_ns()));root.mkdir(parents=True)
platforms={};zips=[]
for platform in ['windows-x86_64','linux-x86_64']:
    folder=root/('flashdb-'+platform);folder.mkdir();(folder/'examples').mkdir()
    suffix='.exe' if platform.startswith('windows') else ''
    source=repo/('target/release' if suffix else 'target/x86_64-unknown-linux-musl/release')
    for name in ['flashdb-db','flashdb-session']:
        binary=source/(name+suffix)
        if not suffix:assert linux['input_sha256'][str(binary.relative_to(repo))]==sha(binary),'Linux binary changed after runtime proof'
        shutil.copy2(binary,folder/(name+suffix))
    for name in ['server-priced-order-schema.json','server-priced-order-seed.json','server-priced-order.json','cancel-priced-order.json']:shutil.copy2(repo/'examples'/name,folder/'examples'/name)
    shutil.copy2(repo/'docs/7_INTERFACE.md',folder/'INTERFACE.md')
    shutil.copy2(repo/'LICENSE.md',folder/'LICENSE.md')
    lines=['Flashdb '+version+' / '+platform,'','One directory, one writer. No Rust/Cargo is required to run these binaries.',
       'Create a fresh instance directory; do not overwrite an existing one.','',
       './flashdb-db'+suffix+' create YOUR_NEW_DIRECTORY examples/server-priced-order-schema.json',
       './flashdb-db'+suffix+' atomic YOUR_NEW_DIRECTORY examples/server-priced-order-seed.json',
       './flashdb-db'+suffix+' atomic YOUR_NEW_DIRECTORY examples/server-priced-order.json','',
       'The order uses stored prices, repeats a product, and returns total 1095.',
       './flashdb-db'+suffix+' atomic YOUR_NEW_DIRECTORY examples/cancel-priced-order.json',
       'Cancellation reads stored lines, restores stock, and deletes the order in one atomic intent.',
       './flashdb-session'+suffix+' YOUR_NEW_DIRECTORY accepts JSONL; close stdin to exit.',
       'INTERFACE.md defines the implemented semantics, budgets and unsupported operations.',
       'Use a closed-instance copy of the whole directory for a cold backup; live file copying is not a backup API.',
       'Process termination/reopen is tested. Physical power loss and multi-writer operation are not claimed.',
       'Linux runtime proof used a real kernel in a RAM-backed software-emulated guest, not a Linux device benchmark.',
       'Windows performance observations do not establish Linux performance.','',
       'Source commit: '+commit]
    (folder/'README.txt').write_text(chr(10).join(lines)+chr(10),encoding='utf-8')
    platforms[platform]={'folder':str(folder),'files':{str(p.relative_to(folder)):sha(p) for p in folder.rglob('*') if p.is_file()}}
win=pathlib.Path(platforms['windows-x86_64']['folder']);instance=root/'windows-smoke-instance'
env=dict(os.environ);env['PATH']=str(pathlib.Path(os.environ['SystemRoot'])/'System32')+';'+os.environ['SystemRoot']
def call(*arguments):
    result=subprocess.run([str(win/'flashdb-db.exe'),*map(str,arguments)],cwd=win,env=env,capture_output=True,check=True,timeout=60,creationflags=subprocess.CREATE_NO_WINDOW)
    return json.loads(result.stdout)
created=call('create',instance,win/'examples/server-priced-order-schema.json');assert created['backend']=='btree','deliver the bounded pager as the normal create path'
assert call('atomic',instance,win/'examples/server-priced-order-seed.json')['main']['status']=='committed'
result=call('atomic',instance,win/'examples/server-priced-order.json');assert result['main']['status']=='committed'
assert result['returned']['order'][0]['total']==1095 and len(result['returned']['lines'])==3
cancelled=call('atomic',instance,win/'examples/cancel-priced-order.json')
assert cancelled['main']['status']=='committed' and cancelled['returned']['order']==[] and cancelled['returned']['lines']==[]
assert cancelled['returned']['products']==[{'sku':'A','stock':10},{'sku':'B','stock':20}]
for platform,record in platforms.items():
    folder=pathlib.Path(record['folder'])
    manifest={'version':version,'source_commit':commit,'platform':platform,'files':record['files'],'windows_build':str(args.windows_build),'linux_runtime_proof':str(args.linux_proof)}
    (folder/'BUILD.json').write_text(json.dumps(manifest,indent=2),encoding='utf-8')
    archive=root/(folder.name+'.zip')
    with zipfile.ZipFile(archive,'w',compression=zipfile.ZIP_DEFLATED,compresslevel=6) as output:
        for path in folder.rglob('*'):
            if path.is_file():
                info=zipfile.ZipInfo.from_file(path,str(path.relative_to(root)))
                if platform.startswith('linux'):
                    info.create_system=3
                    info.external_attr=((0o100755 if path.name in ['flashdb-db','flashdb-session'] else 0o100644)<<16)
                info.compress_type=zipfile.ZIP_DEFLATED
                with output.open(info,'w') as target,path.open('rb') as source:shutil.copyfileobj(source,target,1024**2)
    zips.append({'platform':platform,'path':str(archive),'sha256':sha(archive)})
record={'root':str(root),'version':version,'source_commit':commit,'windows_clean_path_smoke':True,'windows_smoke':result,'archives':zips}
(root/'delivery.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
print(json.dumps(record))
