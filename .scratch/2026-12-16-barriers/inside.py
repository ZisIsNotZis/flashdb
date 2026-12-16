"""Pair the issued session with an isolated time-only redb diagnostic build."""
from probe import (json, Path, subprocess, tempfile, sys, time, NativeSession, PROGRAM,
                   PRODUCTS, canonical, normalize_native, snapshot, workload)


def measure(root, session, size, count, instrumented):
    orders, state = workload(count)
    with tempfile.TemporaryDirectory(dir=Path.home()/".cache") as tmp:
        path = Path(tmp)/"instance"
        subprocess.run([root/"flashdb-db", "create", path, root/"examples/server-priced-order-schema.json"],
                       check=True, capture_output=True)
        log = Path(tmp)/"log"
        with NativeSession(session,path,log,"--no-disk-adaptation") as c:
            mutations = [dict(op="insert",entity="Product",row=dict(sku=s,price=p,stock=k))
                         for s,p,k in PRODUCTS]
            if c.call(dict(op="atomic",request=dict(mutations=mutations)))["main"]["status"]!="committed":
                raise ValueError("seed failed")
            def commit():
                return c.call({"op":"inspect"})["physical"]["authoritative_commit_ns"]
            before = commit()
            offset = log.stat().st_size
            samples = []
            for i in range(0,count,size):
                chunk = orders[i:i+size]
                commands = [dict(PROGRAM,params=p) for p,_ in chunk]
                command = dict(op="batch",requests=commands) if size>1 else dict(op="atomic",request=commands[0])
                start = time.perf_counter_ns()
                result = c.call(command)
                elapsed = time.perf_counter_ns()-start
                if size>1 and result["durability_groups"]!=1:
                    raise ValueError("group split")
                if [normalize_native(row) for row in result.get("requests",[result])] != [x for _,x in chunk]:
                    raise ValueError("response mismatch")
                end = log.stat().st_size
                samples.append((elapsed, offset, end))
                offset = end
            duration = commit()-before
        with NativeSession(root/"flashdb-session",path,Path(tmp)/"open.err","--no-adaptation") as c:
            if snapshot(c,True)!=canonical(state):
                raise ValueError("state mismatch")
        data = log.read_bytes()
        sync = []
        for _,a,b in samples:
            lines = data[a:b].splitlines()
            if any(not line.startswith(b"sync_ns ") for line in lines):
                raise ValueError(lines)
            sync.append([int(line.split()[1]) for line in lines])
            if len(lines) not in ((2,3) if instrumented else (0,)):
                raise ValueError(lines)
        return dict(batch=size, instrumented=instrumented, wall_ns=[s[0] for s in samples],
                    commit_ns=duration, sync=sync)


if __name__ == "__main__":
    package = Path(sys.argv[1]).resolve()
    instrument = Path(sys.argv[2]).resolve()
    smoke = "--smoke" in sys.argv
    for i in range(1 if smoke else 6):
        for batch in (1,16):
            for diag in ((False,True) if i%2==0 else (True,False)):
                exe = instrument if diag else package/"flashdb-session"
                result = measure(package,exe,batch,16 if smoke else 128,diag)
                print(json.dumps(dict(round=i,**result)),flush=True)
