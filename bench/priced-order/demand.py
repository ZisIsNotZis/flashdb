"""One changing ready stream, three durability grouping policies, identical intents."""
import argparse
import itertools
import json
import pathlib
import subprocess
import tempfile
import time

from compare import (ROOT, PRODUCTS, PROGRAM, NativeSession, canonical, normalize_native,
                     snapshot, workload)

PHASES = [("single", 1, 8), ("small", 8, 4), ("burst", 64, 3),
          ("resume", 1, 8), ("second", 96, 1)]
POLICIES = ("fixed16", "ready", "adaptive")


def trial(binaries, root, policy, orders, expected, crash):
    path = root / "instance"
    schema = ROOT / "examples/server-priced-order-schema.json"
    subprocess.run([binaries/"flashdb-db", "create", path, schema], check=True,
                   capture_output=True, timeout=60)
    executable = binaries / "flashdb-session"
    client = NativeSession(executable, path, root/"session.err", "--group-policy="+policy)
    samples = []
    try:
        seed = [dict(op="insert", entity="Product", row=dict(sku=s, price=p, stock=n))
                for s, p, n in PRODUCTS]
        if client.call(dict(op="atomic", request=dict(mutations=seed)))["main"]["status"] != "committed":
            raise ValueError("seed failed")
        start = 0
        for phase, size, count in PHASES:
            if phase == "resume":
                time.sleep(0.25)
            for _ in range(count):
                chunk = orders[start:start+size]
                command = dict(op="batch", requests=[dict(PROGRAM, params=p) for p, _ in chunk])
                begin = time.perf_counter_ns()
                result = client.call(command)
                elapsed = time.perf_counter_ns()-begin
                if [normalize_native(row) for row in result["requests"]] != [x for _, x in chunk]:
                    raise ValueError(f"{phase} business mismatch at {start}")
                groups = result["durability_groups"]
                if not 1 <= groups <= size:
                    raise ValueError("invalid group count")
                if policy != "adaptive" and groups != ((size+15)//16 if policy == "fixed16" else 1):
                    raise ValueError("unexpected control split")
                samples.append(dict(phase=phase, size=size, groups=groups, ns=elapsed))
                start += size
        # Kill directly after the last acknowledged response, without an inspect or checkpoint.
        if crash:
            client.abort()
            if client.process.wait(timeout=30) >= 0:
                raise RuntimeError("expected signal termination")
            stats = None
        else:
            stats = client.call({"op":"inspect"})["grouping"]
            if stats["policy"] != policy:
                raise ValueError(stats)
    finally:
        if crash or client.process.poll() is not None:
            client.abort()
            client.process.wait(timeout=30)
            client.process.stdin.close()
            client.process.stdout.close()
            client.stderr.close()
        else:
            client.close()
    with NativeSession(executable, path, root/"reopen.err", "--no-adaptation") as reopened:
        if snapshot(reopened, True) != expected:
            raise ValueError("recovered state differs")
    return dict(policy=policy, crash=crash, samples=samples, stats=stats)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", required=True, type=pathlib.Path)
    parser.add_argument("--work", required=True, type=pathlib.Path)
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    orders, expected = workload(sum(size*count for _,size,count in PHASES))
    for i, order in enumerate(itertools.permutations(POLICIES)):
        for policy in order:
            with tempfile.TemporaryDirectory(dir=args.work) as tmp:
                record = trial(args.bin_dir, pathlib.Path(tmp), policy, orders,
                               canonical(expected), i%2 == 1 or args.smoke)
                print(json.dumps(dict(round=i, **record)), flush=True)
        if args.smoke:
            break


if __name__ == "__main__":
    main()
