"""Package verified native binaries and smoke the Windows bundle with a clean PATH."""
import argparse,hashlib,json,os,pathlib,shutil,subprocess,tempfile,time,tomllib,zipfile
repo=pathlib.Path(__file__).resolve().parents[1]
parser=argparse.ArgumentParser();parser.add_argument('--windows-build',type=pathlib.Path,required=True);parser.add_argument('--linux-proof',type=pathlib.Path,required=True);parser.add_argument('--build-root',type=pathlib.Path,help='a clean export of HEAD (git archive) that produced the proofs; the source tree may then be dirty because the proofs describe HEAD rather than the working tree');args=parser.parse_args()
example_files=('server-priced-order-schema.json','server-priced-order-seed.json','server-priced-order.json','cancel-priced-order.json')
def proof_digest(data,canonical):
    if canonical:data=data.replace(b'\r\n',b'\n')
    return hashlib.sha256(data).hexdigest()
def sha(path):
    with path.open('rb') as source:return hashlib.file_digest(source,'sha256').hexdigest()
def public_interface(text):
    boundary='## Historical design contracts';divider='The remaining sections preserve earlier design decisions and open questions.'
    lines=text.splitlines(keepends=True);starts=[i for i,line in enumerate(lines) if line.rstrip('\r\n')==boundary]
    if len(starts)!=1:raise SystemExit('package-verified: docs/7_INTERFACE.md needs exactly one standalone "'+boundary+'" line, found '+str(len(starts))+'; the whole '+str(len(text.encode('utf-8')))+' bytes would ship as the public interface')
    front=''.join(lines[:starts[0]]).rstrip();tail=''.join(lines[starts[0]+1:]).lstrip()
    if not front or not tail.startswith(divider):raise SystemExit('package-verified: the historical-design boundary is empty or misplaced; the public interface must end before the retained contracts')
    for leaked in ('## Contract 1','### No payload WAL','## Reserved interfaces'):
        if leaked in front:raise SystemExit('package-verified: historical section "'+leaked+'" would ship in INTERFACE.md; refusing')
    private=[line.strip() for line in front.splitlines() if '.scratch/' in line]
    if private:raise SystemExit('package-verified: the public interface cites '+str(len(private))+' private scratch path line(s), which are research receipts rather than shipped behaviour; move them behind the historical boundary: '+json.dumps(private[:6]))
    return front+'\n'
windows=json.loads(args.windows_build.read_text());linux=json.loads(args.linux_proof.read_text())
def repo_path(name,field):
    drive=len(name)>1 and name[1]==':' and name[0].isascii() and name[0].isalpha()
    if name.startswith(('/','\\')) or drive:raise SystemExit('package-verified: '+field+' key '+json.dumps(name)+' is an absolute path; only repo-relative POSIX paths can be verified against this repository')
    clean=name.replace('\\','/')
    if clean.endswith('/') or not all(part not in ('','.','..') for part in clean.split('/')):raise SystemExit('package-verified: '+field+' key '+json.dumps(name)+' does not name a file inside the repository; refusing to reinterpret it')
    return clean
def portable(mapping,field):
    normalised={};refused={}
    for name,digest in mapping.items():
        try:normalised[repo_path(name,field)]=digest
        except SystemExit as error:refused[name]=str(error).split(': ',2)[-1]
    if refused:raise SystemExit('package-verified: '+field+' refuses '+str(len(refused))+' of '+str(len(mapping))+' key(s) that are not repo-relative POSIX paths. normalised: '+json.dumps(sorted(normalised))+' refused: '+json.dumps(refused,sort_keys=True))
    return normalised

def require(condition, message):
    if not condition:
        raise SystemExit(f"package-verified: {message}")

require(windows['exit_code']==0 and windows['source_unchanged'], "invalid Windows proof")
win_sources=portable(windows['canonical_sources'],'windows-build canonical_sources')
require(linux['exit_code']==0 and linux['failed']==0 and linux['inputs_unchanged'] and linux['static_elf_executables'], "invalid Linux proof")
linux_inputs=portable(linux['input_sha256'],'linux-runtime-proof input_sha256')
commit=subprocess.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()
if args.build_root:
    if windows.get('head_commit')!=commit:raise SystemExit('package-verified: the windows-build record was built from commit '+json.dumps(windows.get('head_commit'))+' but HEAD is '+json.dumps(commit)+'; the export no longer describes what would ship')
    # Only the Windows proof attests canonical (CRLF-folded) HEAD sources. The Linux proof records
    # raw disk digests over an inventory that includes target/ build outputs and host tools, so it
    # cannot describe an export; its shipped binaries are bound to disk byte-for-byte below.
    mismatched=[]
    for name,digest in sorted(win_sources.items()):
        blob=subprocess.run(['git','cat-file','-p','HEAD:'+name],cwd=repo,capture_output=True)
        if blob.returncode!=0:raise SystemExit('package-verified: Windows proof source is untracked at HEAD: '+json.dumps(name))
        if proof_digest(blob.stdout,True)!=digest:mismatched.append(name)
        export=args.build_root/name
        if not export.is_file():raise SystemExit('package-verified: export lacks Windows source '+json.dumps(name))
        if proof_digest(export.read_bytes(),True)!=digest:mismatched.append(name)
    if mismatched:raise SystemExit('package-verified: '+str(len(mismatched))+' Windows proof source(s) do not match HEAD and the export, so this export cannot have produced the build: '+json.dumps(sorted(set(mismatched))))
    for name in ('engine/Cargo.toml','docs/7_INTERFACE.md','LICENSE.md',*('examples/'+file for file in example_files)):
        export=args.build_root/name
        if not export.is_file():raise SystemExit('package-verified: the export has no package input '+json.dumps(name)+'; refusing an incomplete export')
        blob=subprocess.run(['git','cat-file','-p','HEAD:'+name],cwd=repo,capture_output=True)
        if blob.returncode!=0:raise SystemExit('package-verified: package input '+json.dumps(name)+' is not tracked at HEAD, so this export cannot describe the shipped commit')
        if export.read_bytes()!=blob.stdout:raise SystemExit('package-verified: exported package input differs from HEAD: '+json.dumps(name))
else:
    changed=[]
    for name,digest in sorted(win_sources.items()):
        path=repo/name
        if not path.is_file():raise SystemExit('package-verified: the working tree has no '+json.dumps(name)+', which the proof consumed')
        if proof_digest(path.read_bytes(),True)!=digest:changed.append(name)
    if changed:raise SystemExit('package-verified: '+str(len(changed))+' source(s) in this working tree differ from the release build, so it cannot have produced these binaries; pass --build-root at a clean HEAD export if the proofs describe HEAD: '+json.dumps(changed))
    dirty_docs=subprocess.run(['git','diff','--quiet','HEAD','--','docs/7_INTERFACE.md','LICENSE.md'],cwd=repo).returncode!=0
    if dirty_docs:raise SystemExit('package-verified: this working tree\'s docs/7_INTERFACE.md or LICENSE.md differ from HEAD, and both are copied into the package while BUILD.json would claim the HEAD commit; commit them or pass --build-root at a clean HEAD export: '+json.dumps(subprocess.check_output(['git','diff','--name-only','HEAD','--','docs/7_INTERFACE.md','LICENSE.md'],cwd=repo,text=True).split()))
    subprocess.run(['git','diff','--quiet','HEAD','--','engine','Cargo.lock','Cargo.toml','examples'],cwd=repo,check=True)
def manifest_key(path,folder):
    # On Windows relative_to() answers a PureWindowsPath, whose str() is backslash-separated, so the
    # key is asked for in POSIX form explicitly. key_control() then refuses a manifest that still
    # carries a host separator, a drive letter or a leading slash: the key must name the shipped file
    # the same way on every host that reads it.
    return path.relative_to(folder).as_posix()
def key_control(keys,label):
    bad=sorted(key for key in keys if '\\' in key or ':' in key or key.startswith('/'))
    if bad:raise SystemExit('package-verified: '+label+' has '+str(len(bad))+' key(s) that are not POSIX paths relative to the package root; refusing to ship a manifest that only reads on the host that built it: '+json.dumps(bad))
    return keys
def binary_binding(platform,proofed,key,name):
    # One machine-readable judgement per shipped executable, saying what its proof file attests and
    # what it does not, so a byte match cannot be read as a build attribution.
    entry={'platform':platform,'binary':name,'proof_key':key,'proof_sha256':proofed[key],
           'shipped_bytes_equal_proofed_bytes':True}
    if platform.startswith('windows'):
        sources=windows.get('canonical_sources',{})
        if windows.get('head_commit'):
            entry.update({'binds_bytes_to_a_build':'the windows-build record lists this digest among the executables it produced, and that same record states head_commit and canonical digests for the sources it compiled',
                          'proof_source_commit':windows['head_commit'],'proof_source_digests':len(sources),
                          'does_not_prove':'that this file was rebuilt after the fact: the record is taken as written, and a record edited after the build would still match it'})
        else:
            entry.update({'binds_bytes_to_a_build':None,'proof_source_commit':None,'proof_source_digests':0,
                          'does_not_prove':'that a compiler produced these bytes from any commit: this windows-build record carries no head_commit and no source digests, so only the digest above ties these bytes to anything'})
        return entry
    entry.update({'binds_bytes_to_a_build':None,'proof_source_commit':None,
                  'proof_source_digests':len([k for k in linux_inputs if k.startswith(('engine/','Cargo'))]),
                  'does_not_prove':'that this binary was compiled from source_commit: the Linux runtime proof records no commit, and its inventory carries no engine/src entry -- it attests that these bytes are the bytes the guest ran, not which sources produced them'})
    return entry
tree=args.build_root or repo
version=tomllib.loads((tree/'engine/Cargo.toml').read_text())['package']['version']
interface=public_interface((tree/'docs/7_INTERFACE.md').read_text(encoding='utf-8'))
def build_delivery(root,work,published_root):
    platforms={};zips=[]
    for platform in ['windows-x86_64','linux-x86_64']:
        folder=root/('flashdb-'+platform);folder.mkdir();(folder/'examples').mkdir()
        suffix='.exe' if platform.startswith('windows') else ''
        if suffix:
            if 'binaries' not in windows:raise SystemExit('package-verified: the windows-build record lists no SHA-256 for the executables it produced, so the Windows binaries cannot be tied to this build; refusing to ship them')
            proofed=portable(windows['binaries'],'windows-build binaries')
        else:proofed=linux_inputs
        bindings=[]
        for name in ['flashdb-db','flashdb-session']:
            recorded=[key for key in proofed if pathlib.PurePosixPath(key).name==name+suffix]
            if len(recorded)!=1:raise SystemExit('package-verified: the '+platform+' proof records '+str(len(recorded))+' key(s) for '+json.dumps(name+suffix)+'; exactly one path with that file name is required. recorded keys: '+json.dumps(sorted(proofed)))
            key=recorded[0];binary=repo/key
            if not binary.is_file():raise SystemExit('package-verified: the '+platform+' proof names '+json.dumps(key)+' but no such file exists; there is nothing to ship for '+json.dumps(name+suffix))
            if proofed[key]!=sha(binary):raise SystemExit('package-verified: '+json.dumps(key)+' has SHA-256 '+sha(binary)+' but the '+platform+' proof records '+json.dumps(proofed[key])+'; refusing')
            shutil.copy2(binary,folder/(name+suffix))
            bindings.append(binary_binding(platform,proofed,key,name+suffix))
        for name in example_files:shutil.copy2(tree/'examples'/name,folder/'examples'/name)
        (folder/'INTERFACE.md').write_text(interface,encoding='utf-8')
        shutil.copy2(tree/'LICENSE.md',folder/'LICENSE.md')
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
        platforms[platform]={'folder':str(folder),'bindings':bindings,'files':{manifest_key(p,folder):sha(p) for p in folder.rglob('*') if p.is_file()}}
        key_control(platforms[platform]['files'],platform+' manifest keys')
    win=pathlib.Path(platforms['windows-x86_64']['folder']);instance=work/'windows-smoke-instance'
    env=dict(os.environ);env['PATH']=str(pathlib.Path(os.environ['SystemRoot'])/'System32')+';'+os.environ['SystemRoot']
    def call(*arguments):
        result=subprocess.run([str(win/'flashdb-db.exe'),*map(str,arguments)],cwd=win,env=env,capture_output=True,check=True,timeout=60,creationflags=subprocess.CREATE_NO_WINDOW)
        return json.loads(result.stdout)
    created=call('create',instance,win/'examples/server-priced-order-schema.json')
    require(created['backend']=='btree', "expected btree default")
    require(call('atomic',instance,win/'examples/server-priced-order-seed.json')['main']['status']=='committed', "seed failed")
    result=call('atomic',instance,win/'examples/server-priced-order.json')
    require(result['main']['status']=='committed', "order failed")
    require(result['returned']['order'][0]['total']==1095 and len(result['returned']['lines'])==3, "wrong order total or line count")
    cancelled=call('atomic',instance,win/'examples/cancel-priced-order.json')
    require(cancelled['main']['status']=='committed' and cancelled['returned']['order']==[] and cancelled['returned']['lines']==[], "cancel failed to remove order and lines")
    require(cancelled['returned']['products']==[{'sku':'A','stock':10},{'sku':'B','stock':20}], "stock mismatch")
    legacy=work/'windows-smoke-legacy-instance'
    require(call('create-legacy',legacy,win/'examples/server-priced-order-schema.json')['backend']=='legacy', "expected legacy backend")
    require(call('atomic',legacy,win/'examples/server-priced-order-seed.json')['main']['status']=='committed', "legacy seed failed")
    require(call('atomic',legacy,win/'examples/server-priced-order.json')['returned']['order'][0]['total']==1095, "legacy total mismatch")
    require(call('atomic',legacy,win/'examples/cancel-priced-order.json')['returned']['products']==[{'sku':'A','stock':10},{'sku':'B','stock':20}], "legacy stock mismatch")
    for platform,record in platforms.items():
        folder=pathlib.Path(record['folder'])
        manifest={'version':version,'source_commit':commit,'platform':platform,'files':record['files'],'binary_binding':record['bindings'],'windows_build_sha256':sha(args.windows_build),'linux_runtime_proof_sha256':sha(args.linux_proof)}
        (folder/'BUILD.json').write_text(json.dumps(manifest,indent=2),encoding='utf-8')
        archive=root/(folder.name+'.zip')
        with zipfile.ZipFile(archive,'w',compression=zipfile.ZIP_DEFLATED,compresslevel=6) as output:
            for path in folder.rglob('*'):
                if path.is_file():
                    info=zipfile.ZipInfo.from_file(path,path.relative_to(root).as_posix())
                    if platform.startswith('linux'):
                        info.create_system=3
                        info.external_attr=((0o100755 if path.name in ['flashdb-db','flashdb-session'] else 0o100644)<<16)
                    info.compress_type=zipfile.ZIP_DEFLATED
                    with output.open(info,'w') as target,path.open('rb') as source:shutil.copyfileobj(source,target,1024**2)
        zips.append({'platform':platform,'path':str(published_root/archive.name),'sha256':sha(archive)})
    record={'root':str(published_root),'version':version,'source_commit':commit,'windows_clean_path_smoke':True,'windows_smoke':result,'archives':zips}
    (root/'delivery.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
    return record

delivery=repo/'target/delivery';delivery.mkdir(parents=True,exist_ok=True)
published_root=delivery/('flashdb-'+version+'-'+commit[:8]+'-'+str(time.time_ns()))
staging=pathlib.Path(tempfile.mkdtemp(prefix='.staging-',dir=delivery))
try:
    root=staging/published_root.name;root.mkdir()
    work=staging/'smoke';work.mkdir()
    record=build_delivery(root,work,published_root)
    os.replace(root,published_root)
finally:
    shutil.rmtree(staging,ignore_errors=True)
print(json.dumps(record))
