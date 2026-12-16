"""One question: does a non-selective filter stay out of the persisted layer?
Answer on this workload: no, it is admitted — see the paragraph below and
reject.out.

A fresh instance is read with a filter that matches every row. The Work admission
rule requires matched*4 < rows and `matched` accumulates rows_returned, not rows
matched before the limit, so with `limit 100` over 5,000 rows such a filter IS
admitted: `reject.out` records it learning after 50 scans and dropping
rows_examined from 5000 to 101, which is the reading quoted in
docs/7_INTERFACE.md under "the admission rule does not mean selective". This
script reports work.<block>.access_path and the physical counters every 10 reads,
so the growth in rows_built is attributed to the served path instead of assumed
away.

Usage (from the repository root):
    python bench/learned-covering/probe_reject.py
"""
import argparse
import json
import pathlib
import shutil
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from measure_steady import EXE, find_bin, seed_instance  # noqa: E402
from probe_scope import Session, brief  # noqa: E402

BROAD = {"op": "read", "request": {"version": 1, "params": {}, "blocks": {"q": {"find": {
    "entity": "Order", "where": {"status": {"value": "open"}},
    "select": ["order_no", "customer_id"], "order_by": ["order_no"], "limit": 100}}}}}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--reads", type=int, default=60)
    ap.add_argument("--rows", type=int, default=5000)
    ap.add_argument("--bin-dir", default=None)
    ap.add_argument("--work", default=None)
    args = ap.parse_args()

    bin_dir = find_bin(args.bin_dir)
    work = pathlib.Path(args.work) if args.work else pathlib.Path(tempfile.mkdtemp(prefix="flashdb-reject-"))
    base = work / "base"
    print(f"seeding {args.rows} rows ...", flush=True)
    seed_instance(bin_dir, base, args.rows, work)
    inst = work / "inst"
    if inst.exists():
        shutil.rmtree(inst)
    shutil.copytree(base, inst)

    s = Session(bin_dir, inst)
    series = []
    for i in range(args.reads):
        series.append(s.read(BROAD))
        if (i + 1) % 10 == 0:
            p = s.inspect()
            print(f"  after {i+1:3d} broad reads: path={series[-1]['path']:17s} "
                  f"examined={series[-1]['examined']:5d} | ready={p.get('ready')} "
                  f"rows_built={p.get('rows_built')} covering_reads={p.get('covering_reads')} "
                  f"secondary_reads={p.get('secondary_reads')}")
    s.close()
    brief("broad, all reads", series)

    # And now the selective shape on the same instance: does it still learn?
    s = Session(bin_dir, inst)
    sel = {"op": "read", "request": {"version": 1, "params": {}, "blocks": {"q": {"find": {
        "entity": "Order", "where": {"customer_id": {"value": "C7"}},
        "select": ["order_no", "customer_id"], "order_by": ["order_no"], "limit": 100}}}}}
    sel_series = [s.read(sel) for _ in range(60)]
    brief("selective C7 x60", sel_series)
    brief("selective C7 last 10", sel_series[-10:])
    p = s.inspect()
    print(f"  inspect: ready={p.get('ready')} rows_built={p.get('rows_built')} "
          f"covering_reads={p.get('covering_reads')}")
    s.close()


if __name__ == "__main__":
    main()
