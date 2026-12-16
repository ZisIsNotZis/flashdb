"""Audit the frozen arrival experiment and report order-weighted latency in ms."""
from bisect import bisect_right
from functools import lru_cache
import hashlib
import json
from pathlib import Path
import statistics
import sys

from capacity import ENGINES, LEVELS, canonical, workload

SECOND = 10**9
SESSION = "ca48042b85d87ac4dff47eacdae61dc2ad228b08d5a260ed95ec94c60982d5dd"


@lru_cache(None)
def state_digest(n):
    return hashlib.sha256(json.dumps(canonical(workload(n)[1]), sort_keys=True).encode()).hexdigest()


def replay(calls, rate, cap, seconds):
    due = [i*SECOND//rate for i in range(rate*seconds)]
    orders = []
    last = 0
    peak = 0
    for start, stop, count in calls:
        i = len(orders)
        available = bisect_right(due, start) - i
        if (any(type(v) is not int for v in (start, stop, count))
                or not last <= start <= stop or count <= 0 or count != min(cap, available)):
            raise ValueError(f"invalid dispatch at order {i}")
        peak = max(peak, available)
        orders.extend((start-t, stop-start, stop-t, stop) for t in due[i:i+count])
        last = stop
    if len(orders) != len(due):
        raise ValueError("incomplete trace")
    return orders, peak


def p99(values):
    return sorted(values)[(99*len(values)-1)//100]/1e6


def metrics(orders, deadline):
    wait, service, elapsed, stops = zip(*orders)
    return [p99(wait), p99(service), p99(elapsed),
            100*sum(t > 10**7 for t in elapsed)/len(orders),
            sum(t <= deadline for t in stops), max(0, stops[-1]-deadline)/1e6]


def score(path, mode):
    seconds, rounds, levels = {
        "curve": (3, 3, LEVELS), "smoke": (1, 1, [(1,400),(16,1600)]),
        "hold": (30, 1, [(16,400)])}[mode]
    rows = iter(path.read_text().splitlines())
    groups = {}
    print(mode, "round cap rate engine calls peak_due wait99 service99 latency99 over10pct ontime_by_end drain_ms")
    for r in range(rounds):
        for j, (cap, rate) in enumerate(levels):
            for k in range(3):
                row = json.loads(next(rows, "null"))
                engine = ENGINES[(k+r+j)%3]
                expected = dict(mode=mode, round=r, cap=cap, rate=rate, seconds=seconds,
                                engine=engine, position=k, session_sha256=SESSION,
                                state_sha256=state_digest(rate*seconds))
                if not row or any(row[key] != value for key, value in expected.items()):
                    raise ValueError(f"unexpected or missing row for {r} {j} {engine}")
                settings = row["settings"]
                required = {
                    "flashdb": dict(enabled=True, policy="work"),
                    "postgres": dict(fsync="on", synchronous_commit="on", full_page_writes="on"),
                    "sqlite": dict(journal_mode="wal", synchronous=2, foreign_keys=1),
                }
                if any(settings[key] != value for key, value in required[engine].items()):
                    raise ValueError("engine configuration")
                orders, peak = replay(row["calls"], rate, cap, seconds)
                stats = metrics(orders, seconds*SECOND)
                print(mode, r, cap, rate, engine, len(row["calls"]), peak,
                      *(round(v, 3) for v in stats))
                groups.setdefault((cap, rate, engine), []).append(stats[2])
                if mode == "hold":
                    for end in range(5, 31, 5):
                        window = orders[(end-5)*rate:end*rate]
                        print("due_window_end_s", end, engine,
                              *(round(v, 3) for v in metrics(window, end*SECOND)))
    if next(rows, None) is not None:
        raise ValueError("extra row")
    if mode == "curve":
        for group, values in sorted(groups.items()):
            print("latency99_min_median_max", *group,
                  *(round(f(values), 3) for f in (min, statistics.median, max)))


if __name__ == "__main__":
    for mode in ("smoke", "curve", "hold"):
        score(Path(sys.argv[1])/(mode+".out"), mode)
