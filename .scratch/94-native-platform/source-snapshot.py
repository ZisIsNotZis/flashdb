"""Bind a check to source bytes, including new files absent from Git's index."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys

repo = Path(__file__).resolve().parents[2]
files = subprocess.check_output(['rg', '--files', 'engine/src', 'engine/tests', 'engine/examples', 'bench', 'examples'], cwd=repo, text=True).splitlines()
files += ['Cargo.toml', 'Cargo.lock', 'engine/Cargo.toml', 'scripts/windows-dev-env.ps1']
snapshot = {name.replace('\\','/'): hashlib.sha256((repo/name).read_bytes()).hexdigest() for name in sorted(set(files)) if (repo/name).is_file()}
path = Path(sys.argv[2])
if sys.argv[1] == 'write':
    path.write_text(json.dumps(snapshot, indent=2), encoding='utf-8')
elif sys.argv[1] == 'verify':
    previous = json.loads(path.read_text(encoding='utf-8'))
    changed = [name for name in sorted(set(previous) | set(snapshot)) if previous.get(name) != snapshot.get(name)]
    if changed:
        print('SOURCE CHANGED DURING CHECK:', ', '.join(changed))
        raise SystemExit(1)
    print('verified unchanged source:', len(snapshot), 'files')
else:
    raise SystemExit('usage: source-snapshot.py write|verify <snapshot.json>')
