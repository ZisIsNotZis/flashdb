from collections import Counter
import json
from statistics import median
import sys

rows = [json.loads(line) for line in open(sys.argv[1])]
arms = ("default", "ram", "sqlite", "postgres")
if len(rows) != 32:
    raise ValueError("expected 32 series")
for index, row in enumerate(rows):
    r, offset = divmod(index, 8)
    c, pos = divmod(offset, 4)
    if (row["round"],row["position"],row["case"],row["arm"]) != (
            r,pos,("fixed","varying")[c],arms[(r+pos)%4]):
        raise ValueError("series order")
    if len(row["ns"]) != 160 or min(row["ns"]) <= 0:
        raise ValueError("call count or timing")
    if row["arm"] in arms[2:] and "customer_orders" not in str(row["plan"]):
        raise ValueError("inspect plan")

print("case arm index_ms totals_ms last60_medians_us paths")
for case in ("fixed","varying"):
    for arm in arms:
        series = [r for r in rows if (r["case"],r["arm"]) == (case,arm)]
        build = series[0]["index_build_ns"]
        print(case,arm,round(build/1e6,3) if build else "online",
              [round(sum(r["ns"])/1e6,2) for r in series],
              [round(median(r["ns"][-60:])/1e3,2) for r in series],
              dict(Counter(str(path) for r in series for path in r["paths"])))
