"""Diagnostic control. All calls ready, fixed16 default, no arrival or queue time."""
import argparse
import itertools
import json
import pathlib
import tempfile

from compare import workload, flashdb, canonical


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", required=True, type=pathlib.Path)
    parser.add_argument("--work", required=True, type=pathlib.Path)
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    orders, expected = workload(16 if args.smoke else 256)
    schedules = list(itertools.permutations([1, 4, 16]))
    with tempfile.TemporaryDirectory(dir=args.work) as tmp:
        for i, schedule in enumerate(schedules[:1] if args.smoke else schedules):
            for batch in schedule:
                path = pathlib.Path(tmp)/f"instance-{i}-{batch}"
                times, stats, actual = flashdb(path, args.bin_dir, orders, batch)
                if actual != canonical(expected):
                    raise ValueError("state mismatch")
                print(json.dumps(dict(batch=batch, round=i, ns=times,
                                      timed_commit_ns=stats["timed_commit_ns"])), flush=True)


if __name__ == "__main__":
    main()
