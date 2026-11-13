"""Boot actual Linux kernel/static tests in one bounded user-local TCG guest.

The guest root filesystem is RAM-backed. This is API/data compatibility proof,
not an ext4 durability experiment, physical power-loss proof or Linux performance.
"""
import gzip,hashlib,io,json,os,pathlib,re,stat,struct,subprocess,tarfile,time
import psutil
here=pathlib.Path(__file__).resolve().parent;repo=here.parents[1]
tools=pathlib.Path(os.environ.get('FLASHDB_TOOL_ROOT',str(pathlib.Path(os.environ['LOCALAPPDATA'])/'flashdb/tools')))/'linux-runtime'
qemu=tools/'qemu/qemu-system-x86_64.exe';kernel=tools/'alpine/boot/vmlinuz-virt'
artifacts=[]
for line in (here/'linux-test-artifacts.jsonl').read_text(encoding='utf-8-sig').splitlines():
    if not line.strip():continue
    item=json.loads(line)
    if item.get('reason')=='compiler-artifact' and item.get('executable') and item['profile']['test']:
        assert re.fullmatch('[A-Za-z0-9_-]+',item['target']['name'])
        artifacts.append((item['target']['name'],pathlib.Path(item['executable'])))
assert len(artifacts)==11,artifacts
fixture_record=json.loads((here/'linux-cross-fixture.json').read_text());fixture=pathlib.Path(fixture_record['root'])
programs=[p for _,p in artifacts]+[repo/'target/x86_64-unknown-linux-musl/release'/name for name in ['flashdb-db','flashdb-session','linux-cross-open']]
for program in programs:
    with program.open('rb') as source:
        header=source.read(64);assert header[:6]==bytes([127,69,76,70,2,1]) and struct.unpack_from('<H',header,18)[0]==62
        offset=struct.unpack_from('<Q',header,32)[0];width,count=struct.unpack_from('<HH',header,54)
        for index in range(count):
            source.seek(offset+index*width);assert struct.unpack('<I',source.read(4))[0]!=3,'not a static Linux executable'
example_names=['server-priced-order-schema.json','server-priced-order-seed.json','server-priced-order.json','cancel-priced-order.json']
input_paths=[pathlib.Path(__file__),kernel,qemu,here/'linux-cross-probe/src/main.rs',here/'linux-cross-probe/Cargo.toml',here/'linux-cross-probe/Cargo.lock']+programs+[repo/'examples'/name for name in example_names]+[p for p in fixture.rglob('*') if p.is_file()]
def input_hashes():
    result={}
    for path in input_paths:
        with path.open('rb') as source:result[str(path.relative_to(repo)) if path.is_relative_to(repo) else str(path)]=hashlib.file_digest(source,'sha256').hexdigest()
    return result
before=input_hashes()
root=here/('linux-runtime-'+str(time.time_ns()));root.mkdir();image=here/(root.name+'.cpio.gz')
boot_script=['#!/bin/sh','mount -t proc proc /proc','mount -t sysfs sysfs /sys','mount -t devtmpfs devtmpfs /dev','mkdir -p /tmp','chmod 1777 /tmp','export PATH=/bin:/sbin:/usr/bin:/usr/sbin','echo BEGIN_FLASHDB_LINUX_RUNTIME','uname -a','failed=0']
for name,_ in artifacts:boot_script+=['echo RUN_TEST_'+name,'/tests/'+name+' --test-threads=1 --color=never || failed=1']
boot_script += r"""/bin/flashdb-db create-btree /tmp/flashdb-order /examples/server-priced-order-schema.json || failed=1
/bin/flashdb-db atomic /tmp/flashdb-order /examples/server-priced-order-seed.json || failed=1
/bin/flashdb-db atomic /tmp/flashdb-order /examples/server-priced-order.json > /tmp/order.out || failed=1
cat /tmp/order.out
grep -q '"total":1095' /tmp/order.out || failed=1
/bin/flashdb-db atomic /tmp/flashdb-order /examples/cancel-priced-order.json > /tmp/cancel.out || failed=1
cat /tmp/cancel.out
grep -q '"order":\[\]' /tmp/cancel.out || failed=1
grep -q '"lines":\[\]' /tmp/cancel.out || failed=1
grep -q '"sku":"A","stock":10' /tmp/cancel.out || failed=1
grep -q '"sku":"B","stock":20' /tmp/cancel.out || failed=1
/bin/linux-cross-open || failed=1
if [ "$failed" -eq 0 ]; then echo FLASHDB_LINUX_RUNTIME_OK; else echo FLASHDB_LINUX_RUNTIME_FAILED; fi
sync
poweroff -f
sleep 10""".splitlines()
init=(chr(10).join(boot_script)+chr(10)).encode()
class Archive:
    def __init__(self,output):self.output=output;self.inode=1
    def add(self,name,mode,data=b'',source=None,size=None,major=0,minor=0):
        if size is None:size=len(data)
        encoded=name.encode()+bytes([0]);fields=[self.inode,mode,0,0,2 if stat.S_ISDIR(mode) else 1,0,size,0,0,major,minor,len(encoded),0];self.inode+=1
        header=b'070701'+b''.join(f'{value:08x}'.encode() for value in fields)
        self.output.write(header+encoded);self.output.write(bytes((-(len(header)+len(encoded)))%4))
        if source is None:self.output.write(data)
        else:
            remaining=size
            while remaining:
                chunk=source.read(min(1024**2,remaining))
                if not chunk:raise RuntimeError('short initramfs source')
                self.output.write(chunk);remaining-=len(chunk)
        self.output.write(bytes((-size)%4))
    def file(self,name,path,mode=0o100755):
        with path.open('rb') as source:self.add(name,mode,source=source,size=path.stat().st_size)
with gzip.open(image,'wb',compresslevel=1) as output:
    archive=Archive(output)
    with tarfile.open(tools/'alpine-minirootfs-3.24.4-x86_64.tar.gz','r:gz') as rootfs:
        for entry in rootfs:
            name=entry.name
            while name.startswith('./'):name=name[2:]
            if name in ('','.'):continue
            assert not name.startswith('/') and '..' not in pathlib.PurePosixPath(name).parts
            if entry.isdir():archive.add(name,stat.S_IFDIR|entry.mode)
            elif entry.issym():archive.add(name,stat.S_IFLNK|0o777,entry.linkname.encode())
            elif entry.isfile() or entry.islnk():
                with rootfs.extractfile(entry) as source:archive.add(name,stat.S_IFREG|entry.mode,source=source,size=entry.size if entry.isfile() else rootfs.getmember(entry.linkname).size)
            elif entry.ischr():archive.add(name,stat.S_IFCHR|entry.mode,major=entry.devmajor,minor=entry.devminor)
    for directory in ['tests','examples','fixtures','fixtures/windows-db']:archive.add(directory,stat.S_IFDIR|0o755)
    archive.add('dev/console',stat.S_IFCHR|0o600,major=5,minor=1);archive.add('dev/null',stat.S_IFCHR|0o666,major=1,minor=3)
    archive.add('init',stat.S_IFREG|0o755,init)
    for name,path in artifacts:archive.file('tests/'+name,path)
    for name in ['flashdb-db','flashdb-session','linux-cross-open']:archive.file('bin/'+name,repo/'target/x86_64-unknown-linux-musl/release'/name)
    for name in example_names:archive.file('examples/'+name,repo/'examples'/name,0o100644)
    archive.file('fixtures/commands.jsonl',fixture/'commands.jsonl',0o100644)
    for path in (fixture/'instance').rglob('*'):
        name='fixtures/windows-db/'+path.relative_to(fixture/'instance').as_posix()
        if path.is_dir():archive.add(name,stat.S_IFDIR|0o755)
        elif path.is_file():archive.file(name,path,0o100644)
    archive.add('TRAILER!!!',0)
assert psutil.virtual_memory().available>=3*1024**3,'preserve host memory for other work'
bios=next((tools/'qemu').rglob('bios-256k.bin')).parent
command=[str(qemu),'-L',str(bios),'-m','1024','-smp','1','-accel','tcg,thread=single','-display','none','-monitor','none','-serial','stdio','-nic','none','-no-reboot','-kernel',str(kernel),'-initrd',str(image),'-append','console=ttyS0,115200n8 rdinit=/init panic=-1 loglevel=3']
with (root/'serial.out').open('wb') as stdout,(root/'qemu.stderr').open('wb') as stderr:
    child=subprocess.Popen(command,stdin=subprocess.DEVNULL,stdout=stdout,stderr=stderr,creationflags=subprocess.CREATE_NO_WINDOW)
    try:status=child.wait(timeout=1200)
    except subprocess.TimeoutExpired:child.kill();child.wait(timeout=30);status=124
raw=(root/'serial.out').read_bytes();groups=re.findall(rb'test result: ok[.] ([0-9]+) passed; ([0-9]+) failed',raw)
record={'scope':__doc__,'goal_complete':False,'timing_valid_for_performance_claim':False,'root':str(root),'command':command,'exit_code':status,
        'memory_mib':1024,'virtual_cpus':1,'guest_filesystem':'RAM-backed rootfs, not an ext4/device persistence test','test_executables':len(artifacts),
        'test_groups_seen':len(groups),'passed':sum(int(p) for p,f in groups),'failed':sum(int(f) for p,f in groups),
        'inputs_unchanged':before==input_hashes(),'static_elf_executables':True,'input_sha256':before,'cross_fixture':fixture_record,'serial_sha256':hashlib.sha256(raw).hexdigest(),
        'sha256':{str(p.relative_to(repo)) if p.is_relative_to(repo) else str(p):hashlib.sha256(p.read_bytes()).hexdigest() for p in [pathlib.Path(__file__),image,kernel,qemu]+[p for _,p in artifacts]}}
(root/'result.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
assert record['inputs_unchanged'] and status==0 and len(groups)==len(artifacts) and record['failed']==0 and b'FLASHDB_LINUX_RUNTIME_OK' in raw and b'FLASHDB_LINUX_RUNTIME_FAILED' not in raw and b'FLASHDB_WINDOWS_LAYOUT_CROSS_OPEN_OK' in raw,(status,str(root))
print(json.dumps({'result':str(root/'result.json'),'passed':record['passed'],'windows_layout_cross_open':True}))
