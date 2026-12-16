"""One-off interface correction for the two previously verified local archives."""
import json
from pathlib import Path
import runpy
import tempfile
from zipfile import ZipFile

from pair import check, digest, verify

base = Path("target/native")
smoke = runpy.run_path("scripts/package-native.py")["smoke"]
doc = "flashdb-source/docs/7_INTERFACE.md"
original = dict((name, sha) for sha,name in (line.split() for line in
                (base/"SHA256SUMS").read_text().splitlines()))
with ZipFile(base/"flashdb-source-f5849600ee9b.zip") as old, \
        ZipFile(base/"flashdb-source-618126320b48.zip") as new:
    check(old.namelist()==new.namelist(), "source set")
    check([p for p in old.namelist() if old.read(p)!=new.read(p)] == [doc], "source drift")
    for release, suffix in (("f2f6567b3b2b",""), ("d6ba1799a9cf",".exe")):
        path, = base.glob("*-"+release+".zip")
        check(digest(path.read_bytes())==original[path.name], "original hash")
        with tempfile.TemporaryDirectory(dir=base.resolve()) as tmp, ZipFile(path) as archive:
            root = Path(tmp)
            prefix = path.stem.rsplit("-",1)[0]
            interface = prefix+"/INTERFACE.md"
            manifest = prefix+"/BUILD.json"
            data = json.loads(archive.read(manifest))
            text = archive.read(interface)
            a = b"This implements a simple observed-work admission rule"
            b = b"### Measured: repeated identical read"
            fresh = new.read(doc)
            start = fresh.index(b"The RAM index uses observed work for admission")
            updated = text[:text.index(a)] + fresh[start:fresh.index(b)] + text[text.index(b):]
            data["files"]["INTERFACE.md"] = digest(updated)
            data["inputs"]["docs/7_INTERFACE.md"] = digest(fresh)
            data["documentation_refresh_of"] = original[path.name]
            changes = {interface:updated, manifest:(json.dumps(data,indent=2)+"\n").encode()}
            dest = root/"new.zip"
            with ZipFile(dest,"w") as out:
                for info in archive.infolist():
                    raw = archive.read(info)
                    out.writestr(info,changes.get(info.filename,raw))
            sha = digest(dest.read_bytes())
            final = base/(prefix+"-"+sha[:12]+".zip")
            dest.replace(final)
            verify(final,new,root,suffix)
            smoke(root/prefix,suffix)
            print(sha,final.name)
