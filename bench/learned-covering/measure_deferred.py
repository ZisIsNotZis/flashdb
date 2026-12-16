"""Isolate disk admission under RAM pressure and session turnover."""
import argparse
import itertools
import json
import os
import pathlib
import shutil
import tempfile

from measure_mixed import EXE, execute, find_bin, seed_instance, trace


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir")
    parser.add_argument("--work", type=pathlib.Path, required=True)
    parser.add_argument("--smoke", action="store_true")
    parser.add_argument("--base", action="store_true", help="compare measured rent gate instead of optimistic")
    args = parser.parse_args()
    binaries = find_bin(args.bin_dir)
    binary = binaries / ("flashdb-session" + EXE)
    length = 64 if args.smoke else 160
    orders = list(itertools.permutations(["ram", "base" if args.base else "optimistic", "deferred"]))
    with tempfile.TemporaryDirectory(dir=args.work) as tmp:
        root = pathlib.Path(tmp)
        base = seed_instance(binaries, root / "seed", 5000, root)
        for r, order in enumerate(orders[:1] if args.smoke else orders):
            for budget, sessions, mixed in itertools.product([0, 8388608], [1, 4], [False, True]):
                requests = list(trace(length + 1, 4 if mixed else 0, mixed))
                chunk = length // sessions
                for arm in order:
                    folder = root / arm
                    shutil.copytree(base, folder)
                    flags = [f"--ram-budget={budget}", "--disk-policy=cost"]
                    if arm == "ram":
                        flags.append("--no-disk-adaptation")
                    env = dict(os.environ, FLASHDB_COST_ARM=arm if arm != "ram" else "optimistic")
                    runs = [execute(binary, folder, flags, requests[i:i+chunk], env=env)
                            for i in range(0, length, chunk)]
                    execute(binary, folder, ["--no-adaptation"], requests[-1:])
                    print(json.dumps(dict(round=r, arm=arm, budget=budget, sessions=sessions,
                                          mixed=mixed, runs=runs)), flush=True)
                    shutil.rmtree(folder)


if __name__ == "__main__":
    main()
