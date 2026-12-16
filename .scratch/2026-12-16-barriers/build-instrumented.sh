#!/bin/bash
# Build a diagnostic copy only, preserving the real workspace and Cargo cache.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=${1:?supply a new absolute output directory}
[[ "$out" == /* ]]
mkdir "$out"
cp -R engine Cargo.toml Cargo.lock "$out/"
mkdir "$out/bench"
cp -R bench/nvme-bench "$out/bench/"
cd "$out"
cargo metadata --format-version 1 --locked --offline > metadata.json
python - <<'PY'
import json
from pathlib import Path
import shutil
import tomllib
metadata=json.loads(Path("metadata.json").read_text())
redb,=[p for p in metadata['packages'] if p['name']=='redb' and p['version']=='4.5.0']
shutil.copytree(Path(redb['manifest_path']).parent,'instrumented')
p=Path('instrumented/src/tree_store/page_store/file_backend/optimized.rs')
s=p.read_text()
needle='        self.file.sync_data()\n'
if s.count(needle)!=1:
    raise ValueError("unexpected implementation")
p.write_text(s.replace(needle,'''        let start = std::time::Instant::now();
        let result = self.file.sync_data();
        eprintln!("sync_ns {}", start.elapsed().as_nanos());
        result
'''))
with open("Cargo.toml","a") as f:
    f.write('\n[patch.crates-io]\nredb = { path = "instrumented" }\n')
shutil.copyfile("Cargo.lock","original.lock")
PY
cargo metadata --offline --format-version 1 > patched.json
python - <<'PY'
import tomllib
def packages(name):
    with open(name,'rb') as f:
        return [(p['name'], p['version']) for p in tomllib.load(f)['package']]
if packages('original.lock') != packages('Cargo.lock'):
    raise ValueError('dependency versions changed')
PY
cargo build --target-dir target --locked --offline --release -j2 --target x86_64-unknown-linux-gnu --bin flashdb-session
