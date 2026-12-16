"""End-to-end timing: unlearned scan vs learned covering, same instance bytes.

Two arms, one binary, one seeded instance copied per arm:
  A = --no-adaptation   (turns off the RAM *and* the persisted layer)
  B = default           (learns a persisted covering projection)

The read request is fixed and repeated: 5000 Order rows, 100 customers, one
`where customer_id=C7`, `limit 100`, 50 rows returned per read.

Why the split matters: the persisted layer builds its projection incrementally
and pays a durable commit on every read while doing so. On this workload that
is roughly rows_built += 128 and build_commit_ns 1.6-2.5 ms per read, and those
timers sit outside the block window that produces work.<block>.elapsed_ns. The
engine's own timer is therefore structurally blind to its own learning cost, so
the client wall clock here is the instrument to trust for ROI, and the engine
timer is reported only to show engine work.

Reported: per-round steady-state p50 for both arms, pooled detail, the read at
which cumulative client time of B overtakes A, and the persisted-layer build
readings from `inspect`.

Usage (from the repository root, after `cargo build --release --bins`):
    python bench/learned-covering/measure_steady.py
Options:
    --rounds N   --reads N   --rows N   --bin-dir DIR   --work DIR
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

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCHEMA = ROOT / "examples" / "place-order-schema.json"
EXE = ".exe" if os.name == "nt" else ""

CUSTOMERS = 100
SLICE = 400  # one atomic program is capped at 64 KiB encoded

QUERY = {
    "op": "read",
    "request": {
        "version": 1,
        "params": {},
        "blocks": {
            "q": {
                "find": {
                    "entity": "Order",
                    "where": {"customer_id": {"value": "C7"}},
                    "select": ["order_no", "customer_id"],
                    "order_by": ["order_no"],
                    "limit": 100,
                }
            }
        },
    },
}


def find_bin(explicit):
    """Locate the built binaries without assuming one fixed absolute path."""
    candidates = []
    if explicit:
        candidates.append(pathlib.Path(explicit))
    if os.environ.get("FLASHDB_BIN"):
        candidates.append(pathlib.Path(os.environ["FLASHDB_BIN"]))
    candidates += [ROOT / "target" / "release", ROOT / "engine" / "target" / "release"]
    for c in candidates:
        if (c / ("flashdb-db" + EXE)).is_file() and (c / ("flashdb-session" + EXE)).is_file():
            return c.resolve()
    sys.exit("cannot find flashdb-db/flashdb-session; build first with "
             "`cargo build --release --bins`, or pass --bin-dir")


def run(argv):
    return subprocess.run(argv, capture_output=True)


def seed_instance(bin_dir, dest, rows, work):
    if dest.exists():
        shutil.rmtree(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    r = run([str(bin_dir / ("flashdb-db" + EXE)), "create", str(dest), str(SCHEMA)])
    if r.returncode:
        sys.exit("create failed: " + r.stderr.decode("utf-8", "replace"))
    # `batch` takes a JSON array of atomic programs; row values are Expression
    # objects, i.e. {"value": ...}, and one program is capped at 64 KiB.
    steps = [
        {"op": "insert", "entity": "Order",
         "row": {"order_no": {"value": f"O{i}"},
                 "customer_id": {"value": f"C{i % CUSTOMERS}"},
                 "status": {"value": "open"},
                 "lines": {"value": []}}}
        for i in range(rows)
    ]
    payload = work / "seed.json"
    for k in range(0, len(steps), SLICE):
        payload.write_text(json.dumps([{"params": {}, "steps": steps[k:k + SLICE]}]),
                           encoding="utf-8")
        r = run([str(bin_dir / ("flashdb-db" + EXE)), "batch", str(dest), str(payload)])
        if r.returncode:
            sys.exit("seed failed: " + r.stderr.decode("utf-8", "replace"))
    return dest


def arm(bin_dir, instance, options, reads, expected):
    proc = subprocess.Popen(
        [str(bin_dir / ("flashdb-session" + EXE)), str(instance), *options],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL, bufsize=0)
    out = []
    try:
        for _ in range(reads):
            frame = json.dumps(QUERY, separators=(",", ":")).encode() + b"\n"
            t0 = time.perf_counter()
            proc.stdin.write(frame)
            proc.stdin.flush()
            line = proc.stdout.readline()
            t1 = time.perf_counter()
            response = json.loads(line)
            if not response.get("ok"):
                sys.exit("read failed: " + line.decode("utf-8", "replace")[:400])
            if response["result"]["blocks"]["q"] != expected:
                sys.exit(f"{instance.name} read {len(out)+1}: incorrect rows or ordering")
            work = response["result"]["work"]["q"]
            out.append({
                "engine_ns": work["elapsed_ns"],
                "client_us": (t1 - t0) * 1e6,
                "path": work["access_path"],
                "examined": work["rows_examined"],
                "decoded": work["decoded_bytes"],
            })
        proc.stdin.write(b'{"op":"inspect"}\n')
        proc.stdin.flush()
        inspected = json.loads(proc.stdout.readline())["result"]
    finally:
        try:
            proc.stdin.close()
        except OSError:
            pass
        proc.wait(timeout=120)
    return out, inspected


def phase_split(series):
    """Index of the first read served from a persistent layout."""
    return next((i for i, x in enumerate(series) if x["path"] == "learned_covering"),
                len(series))


def stats(values):
    return {
        "n": len(values),
        "min": round(min(values), 1),
        "p50": round(statistics.median(values), 1),
        "max": round(max(values), 1),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--reads", type=int, default=200)
    ap.add_argument("--rows", type=int, default=5000)
    ap.add_argument("--bin-dir", default=None)
    ap.add_argument("--work", default=None, help="scratch dir (default: a temp dir)")
    args = ap.parse_args()

    bin_dir = find_bin(args.bin_dir)
    work = pathlib.Path(args.work) if args.work else pathlib.Path(tempfile.mkdtemp(prefix="flashdb-covering-"))
    work.mkdir(parents=True, exist_ok=True)
    print(f"binaries : {bin_dir}")
    print(f"scratch  : {work}")

    base = work / "base"
    print(f"seeding {args.rows} rows ({CUSTOMERS} customers) ...", flush=True)
    t0 = time.perf_counter()
    seed_instance(bin_dir, base, args.rows, work)
    print(f"seed done in {time.perf_counter()-t0:.2f}s", flush=True)

    # Independent oracle for the seeded rows, including lexical ordering and limit.
    keys = sorted(f"O{i}" for i in range(7, args.rows, CUSTOMERS))[:100]
    expected = [{"customer_id": "C7", "order_no": key} for key in keys]
    rounds = []
    for r in range(args.rounds):
        arms = {}
        for name, options in (("A", ["--no-adaptation"]), ("B", [])):
            inst = work / f"r{r}-{name}"
            if inst.exists():
                shutil.rmtree(inst)
            shutil.copytree(base, inst)
            arms[name] = arm(bin_dir, inst, options, args.reads, expected)
            shutil.rmtree(inst, ignore_errors=True)
        rounds.append(arms)
        b_series, b_insp = arms["B"]
        split = phase_split(b_series)
        phys = b_insp.get("physical") or {}
        print(f"round {r}: B build-phase reads={split}, "
              f"rows_built={phys.get('rows_built')} ready={phys.get('ready')} "
              f"cov={phys.get('covering_reads')}", flush=True)

    (work / "steady.json").write_text(json.dumps(rounds, indent=1), encoding="utf-8")

    print(f"\n== per-round steady-state client_us (read 42..{args.reads}) ==")
    a_med, b_med = [], []
    for r, arms in enumerate(rounds):
        a_steady = arms["A"][0][41:]
        b_split = phase_split(arms["B"][0])
        b_steady = arms["B"][0][max(41, b_split):]
        am = statistics.median([x["client_us"] for x in a_steady])
        bm = statistics.median([x["client_us"] for x in b_steady])
        a_med.append(am)
        b_med.append(bm)
        print(f"  round {r}: A p50={am:7.1f}us (n={len(a_steady)})  "
              f"B p50={bm:7.1f}us (n={len(b_steady)})  A/B={am/bm:5.2f}x")
    ratios = [a / b for a, b in zip(a_med, b_med)]
    print(f"  per-round A/B: " + " ".join(f"{v:.2f}" for v in ratios)
          + f"   median={statistics.median(ratios):.2f}x range=[{min(ratios):.2f},{max(ratios):.2f}]")

    print(f"\n== steady-state detail (all rounds pooled, reads 42..{args.reads}) ==")
    a_all = [x for arms in rounds for x in arms["A"][0][41:]]
    b_all = [x for arms in rounds for x in
             arms["B"][0][max(41, phase_split(arms["B"][0])):]]
    for metric, scale, unit in (("client_us", 1, "us"), ("engine_ns", 1000, "us")):
        a = [x[metric] / scale for x in a_all]
        b = [x[metric] / scale for x in b_all]
        print(f"  {metric}: A {stats(a)}  B {stats(b)}  "
              f"p50 A/B={statistics.median(a)/statistics.median(b):.2f}x  "
              f"min A/B={min(a)/min(b):.2f}x")
    print(f"  rows_examined: A={a_all[0]['examined']} B={b_all[0]['examined']}"
          f"   decoded_bytes: A={a_all[0]['decoded']} B={b_all[0]['decoded']}")

    print("\n== cumulative client time, per round (read 1 excluded: first-touch page-in) ==")
    for r, arms in enumerate(rounds):
        a_cum = b_cum = 0.0
        cross = sustained = None
        for i, (a, b) in enumerate(zip(arms["A"][0][1:], arms["B"][0][1:]), start=2):
            a_cum += a["client_us"]
            b_cum += b["client_us"]
            if cross is None and b_cum < a_cum:
                cross = i
            if b_cum >= a_cum:
                sustained = None
            elif sustained is None:
                sustained = i
        print(f"  round {r}: cumulative B lead through end starts at read {sustained}")
        total = sum(x["client_us"] for x in arms["A"][0][1:])
        saved = total - sum(x["client_us"] for x in arms["B"][0][1:])
        print(f"  round {r}: B overtakes A at read {cross}; over {args.reads-1} reads "
              f"A={total/1000:7.1f}ms B={(total-saved)/1000:7.1f}ms saved={saved/1000:7.1f}ms "
              f"({100*saved/total:+.1f}%)")

    print("\n== B read sequence, round 0, phase boundaries ==")
    b0 = rounds[0]["B"][0]
    split = phase_split(b0)
    tail = [i for i in (49, 99, args.reads - 1) if i < len(b0)]
    for i in list(range(0, min(split + 4, len(b0)))) + tail:
        x = b0[i]
        print(f"  read{i+1:03d} {x['path']:17s} exam={x['examined']:5d} "
              f"decoded={x['decoded']:7d} engine={x['engine_ns']/1000:9.1f}us "
              f"client={x['client_us']:9.1f}us")


if __name__ == "__main__":
    main()
