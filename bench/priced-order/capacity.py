"""Deterministic offered arrivals, single ordered consumer, no fill wait or drops."""
import argparse
from bisect import bisect_right
import hashlib
import json
import os
from pathlib import Path
import tempfile
import time

from compare import canonical, cluster, flashdb, sql, workload

ENGINES = ("flashdb", "sqlite", "postgres")
LEVELS = ((1, 200), (1, 400), (1, 800), (16, 400), (16, 1600), (16, 4800))


def dispatch(orders, execute, execute_batch, rate, cap, clock=time.perf_counter_ns, sleep=time.sleep):
    due = [i*1_000_000_000//rate for i in range(len(orders))]
    calls = []
    i = 0
    epoch = clock()
    while i < len(orders):
        start = clock() - epoch
        while start < due[i]:
            sleep((due[i]-start)/1e9)
            start = clock() - epoch
        # Only orders already due at dispatch may share the commit.
        end = bisect_right(due, start, i, min(i+cap, len(orders)))
        chunk = orders[i:end]
        actual = [execute(chunk[0][0])] if len(chunk) == 1 else execute_batch(chunk)
        stop = clock() - epoch
        if actual != [answer for _,answer in chunk]:
            raise ValueError(f"business mismatch at {i}")
        calls.append([start, stop, len(chunk)])
        i = end
    return calls


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ["bin-dir", "pg-bin", "work"]:
        parser.add_argument("--"+key, type=Path, required=True)
    parser.add_argument("--mode", choices=["smoke","curve","hold"], default="curve")
    args = parser.parse_args()
    seconds = dict(smoke=1, curve=3, hold=30)[args.mode]
    levels = dict(smoke=[(1, 400),(16, 1600)], curve=LEVELS, hold=[(16, 400)])[args.mode]
    rounds = 3 if args.mode=="curve" else 1
    binary = hashlib.sha256((args.bin_dir/"flashdb-session").read_bytes()).hexdigest()
    with tempfile.TemporaryDirectory(dir=args.work.resolve()) as tmp:
        root = Path(tmp)
        with cluster(root, args.pg_bin) as pg:
            for r in range(rounds):
                for j, (cap,rate) in enumerate(levels):
                    orders, expected = workload(rate*seconds)
                    expected = canonical(expected)
                    def schedule(orders, execute, execute_batch):
                        return dispatch(orders, execute, execute_batch, rate, cap)
                    for k in range(3):
                        engine = ENGINES[(k+r+j)%3]
                        path = root/f"{engine}_{j}_{r}"
                        load = os.getloadavg()
                        if engine == "flashdb":
                            calls,settings,actual = flashdb(path,args.bin_dir,orders,schedule=schedule)
                        else:
                            calls,settings,actual = sql(path,engine,orders,pg,schedule=schedule)
                        if actual != expected:
                            raise ValueError(f"{engine} state mismatch")
                        digest = hashlib.sha256(json.dumps(actual,sort_keys=True).encode()).hexdigest()
                        print(json.dumps(dict(engine=engine, position=k, round=r, mode=args.mode,
                                              cap=cap, rate=rate, seconds=seconds, calls=calls,
                                              load=load, settings=settings, state_sha256=digest,
                                              session_sha256=binary),separators=(",",":")),flush=True)


if __name__ == "__main__":
    main()
