"""After an abrupt process kill, does the learned projection still serve, and at what
speed?

A clean close/reopen is measured by probe_scope.py. This script uses the harsher
case: train the projection, kill the session process without closing stdin, then
reopen the same directory and time the reads. It reports the first reads
separately because they pay page-in, which is a property of the page cache rather
than of the projection.

Usage (from the repository root, after `cargo build --release --bins`):
    python bench/learned-covering/probe_crash.py
"""
import argparse
import json
import pathlib
import shutil
import statistics
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from measure_steady import find_bin, seed_instance  # noqa: E402
from probe_scope import Session, brief, query  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", type=int, default=5000)
    ap.add_argument("--train", type=int, default=60)
    ap.add_argument("--reads", type=int, default=100)
    ap.add_argument("--bin-dir", default=None)
    ap.add_argument("--work", default=None)
    args = ap.parse_args()

    bin_dir = find_bin(args.bin_dir)
    work = pathlib.Path(args.work) if args.work else pathlib.Path(tempfile.mkdtemp(prefix="flashdb-crash-"))
    base = work / "base"
    print(f"seeding {args.rows} rows ...", flush=True)
    seed_instance(bin_dir, base, args.rows, work)
    inst = work / "inst"
    if inst.exists():
        shutil.rmtree(inst)
    shutil.copytree(base, inst)

    c7 = query({"customer_id": {"value": "C7"}})

    print("\n== phase 1: train, then kill -9 the process without closing stdin ==")
    s = Session(bin_dir, inst)
    train = [s.read(c7) for _ in range(args.train)]
    brief("training last 10", train[-10:])
    phys = s.inspect()
    print(f"  inspect before kill: ready={phys.get('ready')} rows_built={phys.get('rows_built')} "
          f"covering_reads={phys.get('covering_reads')}")
    s.proc.kill()          # no stdin close, no clean shutdown
    s.proc.wait(timeout=60)
    print(f"  process killed, exit={s.proc.returncode}")

    print("\n== phase 2: reopen the same directory after the kill ==")
    s = Session(bin_dir, inst)
    phys = s.inspect()
    print(f"  inspect after reopen: ready={phys.get('ready')} rows_built={phys.get('rows_built')} "
          f"covering_reads={phys.get('covering_reads')}")
    after = [s.read(c7) for _ in range(args.reads)]
    brief("C7 after crash+reopen", after)
    brief("C7 first 5", after[:5])
    brief("C7 6-25", after[5:25])
    brief("C7 last 50", after[-50:])
    ok = all(x["path"] == "learned_covering" and x["examined"] == 50 for x in after)
    print(f"  every read served by learned_covering with rows_examined=50: {ok}")
    printed = [x["rows"] for x in after]
    print(f"  rows returned per read: {sorted(set(printed))}")
    s.close()

    (work / "crash.json").write_text(json.dumps({"train": train, "after": after}, indent=1),
                                     encoding="utf-8")


if __name__ == "__main__":
    main()
