"""Is a durable covering index worth building when RAM is available?"""
import argparse
import itertools
import json
from pathlib import Path
import shutil
import tempfile
import time

from measure_horizon import execute, seed_instance, trace, verify_inserts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", required=True, type=Path)
    parser.add_argument("--work", required=True, type=Path)
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    n = 256 if args.smoke else 4096
    binary = args.bin_dir/"flashdb-session"
    with tempfile.TemporaryDirectory(dir=args.work.resolve()) as tmp:
        root = Path(tmp)
        seed = seed_instance(args.bin_dir, root/"seed", 5000, root)
        for r in range(1 if args.smoke else 6):
            for sessions, interval in itertools.product((1, n//256 if not args.smoke else 2), (0,64)):
                requests = list(trace(n+1, interval, False))
                checks = [requests.pop(), *verify_inserts(requests)]
                chunk = n//sessions
                for arm in (("work","ram") if r%2 == 0 else ("ram","work")):
                    path = root/arm
                    shutil.copytree(seed,path)
                    flags = [] if arm=="work" else ["--no-disk-adaptation"]
                    start = time.perf_counter_ns()
                    runs = [execute(binary,path,flags,requests[i:i+chunk]) for i in range(0,n,chunk)]
                    elapsed = time.perf_counter_ns()-start
                    execute(binary,path,["--no-adaptation"],checks)
                    print(json.dumps(dict(round=r, sessions=sessions, interval=interval,
                                          arm=arm, elapsed=elapsed, runs=runs)), flush=True)
                    shutil.rmtree(path)


if __name__ == "__main__":
    main()
