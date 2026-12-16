"""Assemble and retest a local offline review snapshot from the repository root."""
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import zipfile

native = Path("target/native")
source = native/"flashdb-source-618126320b48.zip"
files = set()
for pattern in (
    "dashboard.html", "assets/logo.svg", "README*.md", "CONTRIBUTING.md",
    "fair-eval-gap.md", "docs/0_ROADMAP.md", "docs/2_GOAL.md",
    "harness/flashdb_harness/native_session.py", "harness/flashdb_harness/priced_order_sql.py",
    "harness/tests/test_delivery_checks.py", "scripts/package-verified.py",
    "bench/priced-order/*.py", "bench/learned-covering/*.py", "bench/learned-covering/run.out",
    ".scratch/2026-12-16-*/*", ".scratch/2026-12-16-*/logs/*", "target/native/SHA256SUMS",
):
    files.update(p for p in Path().glob(pattern) if p.is_file() and not p.is_symlink())
for line in (native/"SHA256SUMS").read_text().splitlines():
    sha, name = line.split()
    if hashlib.sha256((native/name).read_bytes()).hexdigest() != sha:
        raise ValueError(name)
    files.add(native/name)
with zipfile.ZipFile(source) as src:
    for entry in src.namelist():
        path = Path(entry.removeprefix("flashdb-source/"))
        if path == Path("README.md"):
            continue
        if src.read(entry) != path.read_bytes():
            raise ValueError(path)
        files.add(path)
with tempfile.TemporaryDirectory() as tmp:
    temp = Path(tmp)/"review.zip"
    with zipfile.ZipFile(temp,"w",zipfile.ZIP_DEFLATED) as z:
        z.writestr("flashdb/START.txt", """解压整个目录，打开 dashboard.html。试用请从看板选择对应平台包，解压并按 README.txt 操作。
Open dashboard.html locally. Extract the linked platform ZIP and follow README.txt.
The current binaries and previous comparison builds have identical executable bytes.
Keep the .scratch and target subdirectories for evidence and downloads.
This private review snapshot includes the December 16 diagnostics. Older historical
references, third-party toolchains and external databases are outside this bundle.
Use test data only. Back up a closed instance. Reconcile unknown writes before retry.
""")
        for path in sorted(files):
            z.write(path, Path("flashdb")/path)
    with zipfile.ZipFile(temp) as z:
        z.extractall(tmp)
    root = Path(tmp)/"flashdb"
    for link in re.findall('href="([^"]+)"', (root/"dashboard.html").read_text()):
        if not (root/link).is_file():
            raise ValueError(link)
    def run(*args):
        return subprocess.check_output([sys.executable,*args],cwd=root)
    run("bench/priced-order/test_capacity.py")
    for test in ("capacity","indexed","reuse"):
        folder = Path(".scratch/2026-12-16-"+test)
        logs = folder/"logs"
        result = (run("bench/priced-order/score_capacity.py",logs) if test=="capacity"
                  else run(folder/"score.py",logs/"formal.out"))
        if result != (root/logs/"score.out").read_bytes():
            raise ValueError(test)
    run("scripts/export-native.py","--output",tmp)
    if (Path(tmp)/source.name).read_bytes()!=source.read_bytes():
        raise ValueError("source")
    dest = Path("target/flashdb-review.zip")
    dest.write_bytes(temp.read_bytes())
    print(len(files)+1, dest.stat().st_size, hashlib.sha256(dest.read_bytes()).hexdigest())
