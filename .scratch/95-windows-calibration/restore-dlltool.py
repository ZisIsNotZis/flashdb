"""Install verified, user-local native DLL import tooling; no MSYS shell or global PATH."""
import concurrent.futures
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import tempfile
import urllib.request
import time
import truststore
import sys

# Keep certificate verification and use Windows' native trusted certificate
# chains (including intermediate retrieval), rather than disabling TLS checks.
truststore.inject_into_ssl()

root=Path(os.environ.get("FLASHDB_TOOL_ROOT",str(Path(os.environ["LOCALAPPDATA"])/"flashdb/tools"))).resolve()
destination=root/"binutils"
if destination.exists():
    manifest=json.loads((destination/"manifest.json").read_text(encoding="utf-8"))
    for name,digest in manifest["files"].items():
        path=(destination/name).resolve()
        assert path.is_relative_to(destination.resolve())
        if hashlib.sha256(path.read_bytes()).hexdigest()!=digest:
            raise SystemExit("Existing binutils failed verification; refusing to overwrite: "+name)
    result=subprocess.run([str(destination/"bin/dlltool.exe"),"--version"],capture_output=True,text=True,timeout=30,check=True)
    print(json.dumps({"verified":str(destination),"dlltool":result.stdout.splitlines()[0]}))
    raise SystemExit(0)
root.mkdir(parents=True,exist_ok=True)
names=["binutils","gettext-runtime","libwinpthread","zlib","zstd","libiconv","gcc-libs"]
cache=root/"downloads/msys2"
cache.mkdir(parents=True,exist_ok=True)

def download(url,maximum):
    for attempt in range(3):
        try:
            with urllib.request.urlopen(url,timeout=60) as response:
                data=response.read(maximum+1)
            if len(data)>maximum:
                raise RuntimeError("Download exceeds size bound: "+url)
            return data
        except OSError:
            if attempt==2:
                raise
            time.sleep(1)

def fetch(name):
    package="mingw-w64-x86_64-"+name
    source="https://packages.msys2.org/packages/"+package
    page=download(source,2*1024*1024).decode("utf-8")
    urls=re.findall(r'https://mirror\.msys2\.org/mingw/mingw64/'+re.escape(package)+r'-[^\s"<>]+\.pkg\.tar\.zst',page)
    hashes=re.findall(r'SHA256:\s*([0-9a-f]{64})',re.sub(r'<[^>]*>'," ",page))
    if not urls or len(hashes)!=1:
        raise RuntimeError("Cannot verify package metadata: "+source)
    url=urls[0];expected=hashes[0]
    cached=cache/url.rsplit("/",1)[1]
    data=cached.read_bytes() if cached.is_file() else b""
    if hashlib.sha256(data).hexdigest()!=expected:
        data=download(url,32*1024*1024)
    if len(data)>32*1024*1024 or hashlib.sha256(data).hexdigest()!=expected:
        raise RuntimeError("Package size/hash validation failed: "+url)
    cached.write_bytes(data)
    return {"package":package,"metadata":source,"url":url,"sha256":expected,"bytes":len(data)},data

with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    packages=list(pool.map(fetch,names))
with tempfile.TemporaryDirectory(dir=root,prefix="binutils-install-") as temporary:
    stage=Path(temporary)
    (stage/"bin").mkdir()
    manifest=[]
    for metadata,blob in packages:
        with tarfile.open(fileobj=io.BytesIO(blob),mode="r:zst") as archive:
            for member in archive:
                parts=PurePosixPath(member.name).parts
                if any(part in (".","..") for part in parts):
                    raise RuntimeError("Unsafe archive path")
                if not member.isfile():
                    continue
                if len(parts)==3 and parts[:2]==("mingw64","bin"):
                    target=stage/"bin"/parts[-1]
                elif member.name.startswith("mingw64/share/licenses/"):
                    target=stage/"licenses"/metadata["package"]/Path(*parts[3:])
                    target.parent.mkdir(parents=True,exist_ok=True)
                else:
                    continue
                assert target.resolve().is_relative_to(stage.resolve())
                contents=archive.extractfile(member).read()
                if target.exists() and target.read_bytes()!=contents:
                    raise RuntimeError("Conflicting package files: "+target.name)
                target.write_bytes(contents)
        manifest.append(metadata)
    result=subprocess.run([str(stage/"bin/dlltool.exe"),"--version"],capture_output=True,text=True,timeout=30)
    if result.returncode:
        raise RuntimeError("Native dlltool failed: "+result.stderr)
    (stage/"manifest.json").write_text(json.dumps({"packages":manifest,"version":result.stdout,
        "files":{str(p.relative_to(stage)):hashlib.sha256(p.read_bytes()).hexdigest() for p in (stage/"bin").iterdir()}},indent=2),encoding="utf-8")
    assert destination.parent.resolve()==root
    stage.rename(destination)
print(json.dumps({"installed":str(destination),"dlltool":result.stdout.splitlines()[0]}))
