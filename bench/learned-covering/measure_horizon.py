"""Measure build payback with independently varied write frequency and query change."""
import argparse
import copy
import itertools
import json
import os
import pathlib
import shutil
import tempfile

from measure_mixed import EXE, QUERY, execute, find_bin, seed_instance, trace


def verify_inserts(requests):
    # A limited C7 read alone cannot see all inserted keys after 100 matches.
    for command, expected in requests:
        if expected is not None:
            continue
        key = command["request"]["steps"][0]["row"]["order_no"]["value"]
        query = copy.deepcopy(QUERY)
        find = query["request"]["blocks"]["q"]["find"]
        find["where"] = {"order_no": {"value": key}}
        find["select"] = ["order_no", "customer_id", "status", "lines"]
        yield query, [dict(order_no=key, customer_id="C7", status="open", lines=[])]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir")
    parser.add_argument("--work", type=pathlib.Path, required=True)
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    binaries = find_bin(args.bin_dir)
    binary = binaries / ("flashdb-session" + EXE)
    length = 64 if args.smoke else 640
    orders = list(itertools.permutations(["scan", "base", "deferred"]))
    with tempfile.TemporaryDirectory(dir=args.work) as tmp:
        root = pathlib.Path(tmp)
        seed = seed_instance(binaries, root / "seed", 5000, root)
        for r, order in enumerate(orders[:1] if args.smoke else orders):
            for interval, shift in itertools.product((0, 16, 4), (False, True)):
                requests = list(trace(length + 1, interval, shift))
                checks = [requests.pop(), *verify_inserts(requests)]
                for arm in order:
                    folder = root / arm
                    shutil.copytree(seed, folder)
                    flags = ["--ram-budget=0", "--disk-policy=cost"]
                    if arm == "scan":
                        flags.append("--no-disk-adaptation")
                    env = dict(os.environ, FLASHDB_COST_ARM="base" if arm == "scan" else arm)
                    result = execute(binary, folder, flags, requests, env=env)
                    execute(binary, folder, ["--no-adaptation"], checks)
                    print(json.dumps(dict(round=r, arm=arm, interval=interval, shift=shift,
                                          checks=len(checks), **result)), flush=True)
                    shutil.rmtree(folder)


if __name__ == "__main__":
    main()
