"""Balanced paired traces on the same B-tree seed. See README for scope."""
import argparse
import copy
import itertools
import json
import pathlib
import shutil
import subprocess
import tempfile
import time

from measure_steady import EXE, QUERY, find_bin, seed_instance

FLAGS = {"scan": ["--no-adaptation"], "ram": ["--no-disk-adaptation"], "default": []}
CASES = {"stable": (0, False), "writes": (4, False), "shift": (0, True), "both": (4, True)}


def trace(count, interval, shift):
    keys = [f"O{i}" for i in range(7, 5000, 100)]
    query = copy.deepcopy(QUERY)
    find = query["request"]["blocks"]["q"]["find"]
    for i in range(count):
        if shift and i == count // 2:
            find["select"].append("status")
            find["order_by"] = ["status", "order_no"]
        if interval and (i + 1) % interval == 0:
            key = f"N{i:04}"
            keys.append(key)
            values = dict(order_no=key, customer_id="C7", status="open", lines=[])
            step = dict(op="insert", entity="Order", row={k: {"value": v} for k, v in values.items()})
            yield dict(op="atomic", request=dict(params={}, steps=[step])), None
        else:
            rows = [dict(order_no=k, customer_id="C7", status="open") for k in sorted(keys)[:100]]
            yield copy.deepcopy(query), [{k: row[k] for k in find["select"]} for row in rows]


def call(proc, command):
    frame = json.dumps(command, separators=(",", ":")).encode() + b"\n"
    start = time.perf_counter_ns()
    proc.stdin.write(frame)
    proc.stdin.flush()
    line = proc.stdout.readline()
    elapsed = time.perf_counter_ns() - start
    response = json.loads(line)
    if not response["ok"]:
        raise RuntimeError(response)
    return response["result"], elapsed


def execute(binary, folder, flags, requests, *, env=None):
    times, paths = [], []
    with subprocess.Popen([binary, folder, *flags], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, env=env) as proc:
        call(proc, {"op": "inspect"})  # exclude process startup
        for command, expected in requests:
            result, elapsed = call(proc, command)
            times.append(elapsed)
            if expected is None:
                if result["main"]["status"] != "committed":
                    raise RuntimeError(result)
                paths.append("insert")
            else:
                if result["blocks"]["q"] != expected:
                    raise ValueError(f"{folder} incorrect ordered result at operation {len(times)}")
                paths.append(result["work"]["q"]["access_path"])
        stats, _ = call(proc, {"op": "inspect"})
        proc.stdin.close()
        if proc.wait(timeout=60):
            raise RuntimeError("session exit failure")
    return dict(ns=times, paths=paths, physical=stats["physical"],
                file_bytes=sum(p.stat().st_size for p in folder.rglob("*") if p.is_file()))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir")
    parser.add_argument("--work", required=True, type=pathlib.Path)
    parser.add_argument("--smoke", action="store_true")
    parser.add_argument("--cost", action="store_true", help="compare Cost against RAM and default")
    args = parser.parse_args()
    binaries = find_bin(args.bin_dir)
    binary = binaries / ("flashdb-session" + EXE)
    count = 64 if args.smoke else 160
    with tempfile.TemporaryDirectory(dir=args.work) as tmp:
        root = pathlib.Path(tmp)
        base = seed_instance(binaries, root / "base", 5000, root)
        flags = {"cost": ["--disk-policy=cost"], "ram": FLAGS["ram"], "default": []} if args.cost else FLAGS
        orders = list(itertools.permutations(flags))
        for r, order in enumerate(orders[:1] if args.smoke else orders):
            for case, params in CASES.items():
                requests = list(trace(count, *params))
                # Include the last insert in a separate untimed verification after reopen.
                check = list(trace(count + 1, *params))[-1]
                for arm in order:
                    folder = root / arm
                    shutil.copytree(base, folder)
                    result = execute(binary, folder, flags[arm], requests)
                    execute(binary, folder, FLAGS["scan"], [check])
                    print(json.dumps(dict(case=case, round=r, arm=arm, **result)), flush=True)
                    shutil.rmtree(folder)


if __name__ == "__main__":
    main()
