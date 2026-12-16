import json
from statistics import median
import sys

rows = [json.loads(line) for line in sys.stdin]
data = {(r["batch"],r["engine"],r["round"]):r for r in rows}
if len(data)!=54 or len(rows)!=54 or len({r["state_sha256"] for r in rows})!=1:
    raise ValueError("invalid matrix")
print("size engine | service ms | client server CPU ms (stable counts) | client server PSS MiB | DB logical allocated resident MiB | client server kernel write KiB")
for size in (1,4,16):
    for engine in ("flashdb","sqlite","postgres"):
        group = [data[size,engine,i] for i in range(6)]
        if any(len(r["ns"])*size!=256 for r in group):
            raise ValueError("bad call count")
        costs = [r["settings"]["costs"] for r in group]
        stable = [c for c in costs if c["stable_tasks"] and c["server_cpu_ns"] is not None]
        def mid(seq,scale):
            values = list(seq)
            return round(median(values)/scale,3) if values else 'NA'
        print(size,engine,'|',mid((sum(r["ns"]) for r in group),1e6),
              '|',mid((c["client_cpu_ns"] for c in costs),1e6),
              mid((c["server_cpu_ns"] for c in stable),1e6),len(stable),
              '|',mid((c["final"]["client"]["pss"] for c in costs),2**20),
              mid((sum(p["pss"] for p in c["final"]["server"].values()) for c in costs if c["final"]["server"]),2**20),
              '|',*(mid((c["final"]["files"]["database"][k] for c in costs),2**20)
                     for k in ("logical","allocated","resident")),
              '|',mid((c["final"]["client"]["write_bytes"]-c["initial"]["client"]["write_bytes"] for c in costs),1024),
              mid((sum(p["write_bytes"]-c["initial"]["server"][pid]["write_bytes"]
                       for pid,p in c["final"]["server"].items()) for c in stable),1024))
