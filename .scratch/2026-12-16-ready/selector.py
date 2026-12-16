"""Isolate repeated indexed read_one, then recheck the complete order workload."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2]/"bench/priced-order"))
from compare import ROOT, NativeSession, flashdb, workload, canonical, PROGRAM


def lookup(directory, binary, repeat):
    path = directory/"lookup"
    subprocess.run([binary/"flashdb-db", "create", path, ROOT/"examples/server-priced-order-schema.json"],
                   check=True, capture_output=True)
    with NativeSession(binary/"flashdb-session", path, directory/"lookup.err") as client:
        rows = [dict(sku=f"P{i}", price=i, stock=10) for i in range(256)]
        seed = [dict(op="insert", entity="Product", row=row) for row in rows]
        result = client.call(dict(op="atomic", request=dict(mutations=seed)))
        if result["main"]["status"] != "committed":
            raise ValueError(result)
        step = PROGRAM["steps"][2]["steps"][0]
        loop = dict(op="for_each", source=dict(param="products"), steps=[step])
        request = dict(params=dict(products=[dict(sku=row["sku"]) for row in rows]), steps=[loop])
        command = dict(op="atomic", request=request)
        times = []
        for _ in range(repeat):
            start = time.perf_counter_ns()
            response = client.call(command)
            times.append(time.perf_counter_ns()-start)
            if response["main"]["status"] != "unchanged":
                raise ValueError(response)
        return times


parser = argparse.ArgumentParser()
for name in ["before", "after", "work"]:
    parser.add_argument("--"+name, type=Path, required=True)
parser.add_argument("--smoke", action="store_true")
args = parser.parse_args()
orders, expected = workload(16 if args.smoke else 256)
for i in range(1 if args.smoke else 10):
    for arm in (["before","after"] if i%2==0 else ["after","before"]):
        binary = getattr(args,arm)
        with tempfile.TemporaryDirectory(dir=args.work) as tmp:
            directory = Path(tmp)
            lookups = lookup(directory, binary, 1 if args.smoke else 40)
            times, settings, actual = flashdb(directory/"orders",binary,orders,16)
            if actual != canonical(expected):
                raise ValueError("state mismatch")
            print(json.dumps(dict(round=i, arm=arm, lookup_ns=lookups, orders_ns=times,
                                  commit_ns=settings["timed_commit_ns"],
                                  binary_sha256=hashlib.sha256((binary/"flashdb-session").read_bytes()).hexdigest())),
                  flush=True)
