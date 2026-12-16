"""Scope probes for the learned covering reading: does it survive reopen, does it
cover another literal of the same shape, and does a non-selective filter learn?

Three questions, one seeded instance, no source change:

  reopen    learn the layout, close the process, reopen, and time the first reads.
            The correctness side is pinned by engine/tests/btree_model.rs and
            engine/tests/ordered_layouts.rs; the question here is whether the
            reopened instance serves at steady-state speed immediately or pays a
            warm-up that the single-process reading never shows.
  same-shape  read a different literal (C8 instead of C7) after learning C7. The
            learner strips constants from a shape, so this should hit, not rebuild.
  broad     read with a filter that matches every row. The Work admission rule
            needs matched*4 < rows, so this must stay on scan and the persisted
            layer must not grow.

Usage (from the repository root, after `cargo build --release --bins`):
    python bench/learned-covering/probe_scope.py
"""
import argparse
import json
import os
import pathlib
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from measure_steady import EXE, find_bin, seed_instance  # noqa: E402

TRAIN_READS = 60


def query(where=None, limit=100):
    find = {"entity": "Order", "select": ["order_no", "customer_id"],
            "order_by": ["order_no"], "limit": limit}
    if where:
        find["where"] = where
    return {"op": "read", "request": {"version": 1, "params": {},
                                      "blocks": {"q": {"find": find}}}}


class Session:
    def __init__(self, bin_dir, instance, options=()):
        self.proc = subprocess.Popen(
            [str(bin_dir / ("flashdb-session" + EXE)), str(instance), *options],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, bufsize=0)

    def read(self, q):
        frame = json.dumps(q, separators=(",", ":")).encode() + b"\n"
        t0 = time.perf_counter()
        self.proc.stdin.write(frame)
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        t1 = time.perf_counter()
        resp = json.loads(line)
        if not resp.get("ok"):
            sys.exit("read failed: " + line.decode("utf-8", "replace")[:400])
        work = resp["result"]["work"]["q"]
        return {"client_us": (t1 - t0) * 1e6, "engine_ns": work["elapsed_ns"],
                "path": work["access_path"], "examined": work["rows_examined"],
                "rows": len(resp["result"]["blocks"]["q"])}

    def inspect(self):
        self.proc.stdin.write(b'{"op":"inspect"}\n')
        self.proc.stdin.flush()
        return json.loads(self.proc.stdout.readline())["result"].get("physical") or {}

    def close(self):
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        self.proc.wait(timeout=120)


def brief(label, series):
    cl = [x["client_us"] for x in series]
    print(f"  {label:28s} n={len(series):3d} client p50={statistics.median(cl):8.1f}us "
          f"min={min(cl):8.1f}us max={max(cl):8.1f}us  paths={sorted({x['path'] for x in series})} "
          f"examined={sorted({x['examined'] for x in series})} rows={sorted({x['rows'] for x in series})}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", type=int, default=5000)
    ap.add_argument("--reopen-reads", type=int, default=150)
    ap.add_argument("--bin-dir", default=None)
    ap.add_argument("--work", default=None)
    args = ap.parse_args()

    bin_dir = find_bin(args.bin_dir)
    work = pathlib.Path(args.work) if args.work else pathlib.Path(tempfile.mkdtemp(prefix="flashdb-scope-"))
    work.mkdir(parents=True, exist_ok=True)
    print(f"binaries : {bin_dir}\nscratch  : {work}")

    base = work / "base"
    print(f"seeding {args.rows} rows ...", flush=True)
    seed_instance(bin_dir, base, args.rows, work)

    inst = work / "inst"
    if inst.exists():
        shutil.rmtree(inst)
    shutil.copytree(base, inst)

    c7 = query({"customer_id": {"value": "C7"}})
    c8 = query({"customer_id": {"value": "C8"}})
    broad = query({"status": {"value": "open"}})

    print("\n== phase 1: learn C7 in one process ==")
    s = Session(bin_dir, inst)
    train = [s.read(c7) for _ in range(TRAIN_READS)]
    brief("C7 during training", train)
    brief("C7 last 10 of training", train[-10:])
    phys = s.inspect()
    print(f"  inspect: ready={phys.get('ready')} rows_built={phys.get('rows_built')} "
          f"covering_reads={phys.get('covering_reads')}")

    print("\n== phase 2: same shape, different literal (C8), same process ==")
    c8_series = [s.read(c8) for _ in range(20)]
    brief("C8 first 20", c8_series)
    phys = s.inspect()
    print(f"  inspect: ready={phys.get('ready')} rows_built={phys.get('rows_built')} "
          f"covering_reads={phys.get('covering_reads')} charged_bytes={phys.get('charged_bytes')}")

    print("\n== phase 2b: same filter, different select list / different limit ==")
    narrow_sel = {"op": "read", "request": {"version": 1, "params": {}, "blocks": {"q": {"find": {
        "entity": "Order", "where": {"customer_id": {"value": "C7"}},
        "select": ["order_no"], "order_by": ["order_no"], "limit": 100}}}}}
    small_limit = {"op": "read", "request": {"version": 1, "params": {}, "blocks": {"q": {"find": {
        "entity": "Order", "where": {"customer_id": {"value": "C7"}},
        "select": ["order_no", "customer_id"], "order_by": ["order_no"], "limit": 20}}}}}
    ns = [s.read(narrow_sel) for _ in range(20)]
    brief("select=[order_no] x20", ns)
    sl = [s.read(small_limit) for _ in range(20)]
    brief("limit=20 x20", sl)
    phys = s.inspect()
    print(f"  inspect: ready={phys.get('ready')} rows_built={phys.get('rows_built')}")
    back = [s.read(c7) for _ in range(5)]
    brief("C7 again after those", back)

    print("\n== phase 3: non-selective filter (status=open, all rows match) ==")
    b0 = s.inspect()
    broad_series = [s.read(broad) for _ in range(20)]
    b20 = s.inspect()
    print(f"  rows_built before={b0.get('rows_built')} after={b20.get('rows_built')} "
          f"ready {b0.get('ready')}->{b20.get('ready')}")
    brief("broad first 20", broad_series)
    phys = s.inspect()
    print(f"  inspect: ready={phys.get('ready')} rows_built={phys.get('rows_built')} "
          f"covering_reads={phys.get('covering_reads')} rejected={phys.get('rejected')}")
    s.close()

    print("\n== phase 4: reopen the same directory, time the first reads ==")
    s = Session(bin_dir, inst)
    phys = s.inspect()
    print(f"  inspect immediately after open: ready={phys.get('ready')} "
          f"rows_built={phys.get('rows_built')} covering_reads={phys.get('covering_reads')}")
    reopen = [s.read(c7) for _ in range(args.reopen_reads)]
    brief("C7 after reopen (all)", reopen)
    brief("C7 reopen read 1-5", reopen[:5])
    brief("C7 reopen read 11-50", reopen[10:50])
    brief("C7 reopen last 50", reopen[-50:])

    print("\n== phase 5: interleaved writes against a learned layout ==")
    # 40 updates to C7's rows, interleaved with the same read, so the layout has
    # to stay correct while it is being served. Only the read is timed.
    inter = []
    for i in range(40):
        k = (i * 7) % 100
        write = {"params": {}, "steps": [{
            "op": "replace_one", "entity": "Order",
            "where": {"order_no": {"value": f"O{k}"}},
            "row": {"order_no": {"value": f"O{k}"},
                    "customer_id": {"value": f"C{k % 100}"},
                    "status": {"value": "moved"},
                    "lines": {"value": []}}}]}
        frame = json.dumps({"op": "atomic", "request": write}, separators=(",", ":")).encode() + b"\n"
        s.proc.stdin.write(frame)
        s.proc.stdin.flush()
        line = s.proc.stdout.readline()
        resp = json.loads(line)
        if not resp.get("ok"):
            print("  write rejected: " + line.decode("utf-8", "replace")[:300])
            break
        inter.append(s.read(c7))
    if inter:
        brief("C7 amid 40 updates", inter)
    phys = s.inspect()
    print(f"  inspect: ready={phys.get('ready')} rows_built={phys.get('rows_built')} "
          f"covering_reads={phys.get('covering_reads')} charged_bytes={phys.get('charged_bytes')}")
    s.close()

    # Does a new row and a deleted row still give the right answer afterwards?
    s = Session(bin_dir, inst)
    after_write = [s.read(c7) for _ in range(5)]
    brief("C7 after reopen + updates", after_write)
    s.close()

    (work / "probe.json").write_text(json.dumps({
        "train": train, "c8": c8_series, "narrow_select": ns, "small_limit": sl,
        "back_to_c7": back, "broad": broad_series, "reopen": reopen,
        "interleaved": inter,
    }, indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
