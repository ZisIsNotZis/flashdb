"""Extract user-local QEMU; no installer, service, WSL or host feature change."""
import hashlib,importlib.util,json,os,pathlib,subprocess,urllib.request
import truststore
truststore.inject_into_ssl()
here=pathlib.Path(__file__).resolve().parent;repo=here.parents[1]
spec=importlib.util.spec_from_file_location('restore_rust',repo/'.scratch/94-native-platform/restore-rust.py');restore=importlib.util.module_from_spec(spec);spec.loader.exec_module(restore)
root=restore.ROOT/'linux-runtime';root.mkdir(exist_ok=True)
with restore.open_url('https://api.github.com/repos/ip7z/7zip/releases/tags/26.06') as response:release=json.load(response)
assets={asset['name']:asset for asset in release['assets']}
records=[]
for name in ('7zr.exe','7z2606-x64.exe'):
    asset=assets[name];algorithm,digest=asset['digest'].split(':');assert algorithm=='sha256'
    path=root/name;restore.fetch(asset['browser_download_url'],path,digest);records.append({'url':asset['browser_download_url'],'sha256':digest})
seven=root/'7zip';seven.mkdir(exist_ok=True)
subprocess.run([str(root/'7zr.exe'),'x',str(root/'7z2606-x64.exe'),'-o'+str(seven),'-y'],capture_output=True,check=True,timeout=60,creationflags=subprocess.CREATE_NO_WINDOW)
assert (seven/'7z.exe').is_file() and (seven/'7z.dll').is_file()
qemu_url='https://qemu.weilnetz.de/w64/qemu-w64-setup-20260811.exe'
qemu_sha512='5bcf9eed634e8575a37b74f445af41a2fe4106da512d0c30c368301d4c105037fdfab40a5287367a28a957624cddebbc8c07e16c88ab6634f554cdf3d16bf543'
qemu_archive=root/'qemu-w64-setup-20260811.exe';restore.fetch(qemu_url,qemu_archive,qemu_sha512,'sha512')
qemu=root/'qemu';qemu.mkdir(exist_ok=True)
listing=subprocess.run([str(seven/'7z.exe'),'l','-ba',str(qemu_archive)],capture_output=True,check=True,timeout=60,creationflags=subprocess.CREATE_NO_WINDOW)
(root/'qemu-archive-list.txt').write_bytes(listing.stdout)
extracted=subprocess.run([str(seven/'7z.exe'),'x',str(qemu_archive),'-o'+str(qemu),'qemu-system-x86_64.exe','*.dll','share/*','COPYING*','-r','-y'],capture_output=True,check=True,timeout=120,creationflags=subprocess.CREATE_NO_WINDOW)
(root/'qemu-extract.out').write_bytes(extracted.stdout+extracted.stderr)
assert (qemu/'qemu-system-x86_64.exe').is_file()
records.append({'url':qemu_url,'sha512':qemu_sha512,'checksum_source':qemu_url.replace('.exe','.sha512')})
base='https://dl-cdn.alpinelinux.org/alpine/v3.24/releases/x86_64/'
for name in ('alpine-virt-3.24.4-x86_64.iso','alpine-minirootfs-3.24.4-x86_64.tar.gz'):
    with restore.open_url(base+name+'.sha256') as response:digest=response.read().decode('ascii').split()[0]
    restore.fetch(base+name,root/name,digest);records.append({'url':base+name,'sha256':digest,'checksum_source':base+name+'.sha256'})
boot=root/'alpine';boot.mkdir(exist_ok=True)
subprocess.run([str(seven/'7z.exe'),'x',str(root/'alpine-virt-3.24.4-x86_64.iso'),'-o'+str(boot),'boot/vmlinuz-virt','-y'],capture_output=True,check=True,timeout=60,creationflags=subprocess.CREATE_NO_WINDOW)
version=subprocess.run([str(qemu/'qemu-system-x86_64.exe'),'--version'],capture_output=True,check=True,timeout=30,creationflags=subprocess.CREATE_NO_WINDOW).stdout.decode()
record={'scope':'user-local extracted emulator for Linux correctness; not Linux performance','version':version,'downloads':records,'sha256':{str(p):hashlib.sha256(p.read_bytes()).hexdigest() for p in [qemu/'qemu-system-x86_64.exe',boot/'boot/vmlinuz-virt',pathlib.Path(__file__)]}}
(here/'linux-tools.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
print(json.dumps({'root':str(root),'qemu':version}))
