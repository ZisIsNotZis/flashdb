"""Linux-only diagnostic. Traced timings are never used for external comparisons."""
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2]/"bench/priced-order"))
from compare import NativeSession, PROGRAM, PRODUCTS, canonical, normalize_native, snapshot, workload


def trial(folder, binary, batch, n):
    orders, state = workload(n)
    path = folder / "instance"
    subprocess.run([binary/"flashdb-db", "create", path, binary/"examples/server-priced-order-schema.json"],
                   check=True, capture_output=True)
    log = folder/"sync.trace"
    samples = []
    # Disable optional disk construction to isolate authoritative group commits.
    with NativeSession("strace", "-ttt", folder/"stderr", "-T", "-y", "-o", str(log),
                       "-e", "trace=fsync,fdatasync,ftruncate", str(binary/"flashdb-session"),
                       str(path), "--no-disk-adaptation") as c:
        mutations = [dict(op="insert",entity="Product",row=dict(sku=s,price=p,stock=k))
                     for s,p,k in PRODUCTS]
        if c.call(dict(op="atomic",request=dict(mutations=mutations)))["main"]["status"]!="committed":
            raise ValueError("seed failed")
        before = c.call({"op":"inspect"})["physical"]["authoritative_commit_ns"]
        for i in range(0,n,batch):
            chunk = orders[i:i+batch]
            commands = [dict(PROGRAM,params=p) for p,_ in chunk]
            command = dict(op="batch",requests=commands) if batch>1 else dict(op="atomic",request=commands[0])
            start = time.time_ns()
            result = c.call(command)
            stop = time.time_ns()
            if batch>1 and result["durability_groups"] != 1:
                raise ValueError("unexpected group split")
            if [normalize_native(row) for row in result.get("requests",[result])] != [x for _,x in chunk]:
                raise ValueError("response mismatch")
            samples.append((start,stop))
        after = c.call({"op":"inspect"})["physical"]["authoritative_commit_ns"]
    events = []
    resizes = []
    for line in log.read_text().splitlines():
        if "ftruncate(" in line:
            resizes.append(round(float(line.split()[0])*1e9))
        if "sync(" not in line:
            continue
        match = re.fullmatch(r"(\d+)\.(\d+) (f(?:data)?sync)\(\d+<[^>]+/data.redb>\)\s+= 0 <(\d+\.\d+)>",line)
        if not match:
            raise ValueError(line)
        sec,frac,call,duration = match.groups()
        events.append((int(sec+frac.ljust(9,"0")),call,round(float(duration)*1e9)))
    pairs = [[(call,ns) for stamp,call,ns in events if start<=stamp<=stop] for start,stop in samples]
    if any(len(pair)<2 for pair in pairs):
        raise ValueError([len(pair) for pair in pairs])
    with NativeSession(binary/"flashdb-session",path,folder/"reopen.err","--no-adaptation") as c:
        if snapshot(c,True)!=canonical(state):
            raise ValueError("wrong state after reopen")
    return dict(batch=batch,commit_ns=after-before,wall_ns=[b-a for a,b in samples],sync=pairs,
                resized=[i for i,(a,b) in enumerate(samples) if any(a<=stamp<=b for stamp in resizes)])


if __name__ == "__main__":
    root = Path(sys.argv[1]).resolve()
    smoke = "--smoke" in sys.argv
    for order in ([[1,16]] if smoke else [[1,16],[16,1]]*2):
        for size in order:
            with tempfile.TemporaryDirectory(dir=Path.home()/".cache") as tmp:
                print(json.dumps(trial(Path(tmp),root,size,16 if smoke else 128)),flush=True)
