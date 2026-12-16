import json
import sys
from statistics import median

rows = [json.loads(line) for line in sys.stdin]
if len(rows) != 18 or len({(r["batch"], r["round"]) for r in rows}) != 18:
    raise ValueError("incomplete groups")
for b in (1, 4, 16):
    group = [r for r in rows if r["batch"] == b]
    if len(group) != 6 or any(len(r["ns"])*b != 256 for r in group):
        raise ValueError("invalid batch count")
    print(b, "median total ms, timed commit ms, share, per-call ms",
          round(median(sum(r["ns"]) for r in group)/1e6, 2),
          round(median(r["timed_commit_ns"] for r in group)/1e6, 2),
          round(median(r["timed_commit_ns"]/sum(r["ns"]) for r in group), 3),
          round(median(t for r in group for t in r["ns"])/1e6, 3))
