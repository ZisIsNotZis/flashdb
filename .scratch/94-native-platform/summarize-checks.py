import hashlib
import json
from pathlib import Path
import re
import subprocess

root=Path(__file__).resolve().parent
log=root/'workspace-verified.out'
raw=log.read_bytes()
text=raw.decode('utf-16' if raw.startswith((b'\xff\xfe',b'\xfe\xff')) else 'utf-8', errors='replace')
groups=re.findall(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored',text)
assert groups and not re.search(r'test result: FAILED|error: could not compile|SOURCE CHANGED DURING CHECK',text)
assert 'verified unchanged source:' in text
snapshot=root/'workspace-source.json'
record={'scope':'native Windows correctness under concurrent training; no performance claim',
        'git_head':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root.parents[1],text=True).strip(),
        'git_head_is_not_the_dirty_source_identity':True,
        'source_snapshot_sha256':hashlib.sha256(snapshot.read_bytes()).hexdigest(),
        'log_sha256':hashlib.sha256(raw).hexdigest(),
        'source_unchanged_during_check':True,
        'test_groups':len(groups),'passed':sum(int(g[0]) for g in groups),
        'failed':sum(int(g[1]) for g in groups),'ignored':sum(int(g[2]) for g in groups)}
(root/'workspace-verified-summary.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
print(json.dumps(record,indent=2))
