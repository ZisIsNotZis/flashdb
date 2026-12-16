import itertools
import json
import statistics
import sys

rows = iter(open(sys.argv[1]))
groups = {}
for r in range(6):
    for sessions, interval in itertools.product((1,16),(0,64)):
        pair = {}
        for arm in (("work","ram") if r%2==0 else ("ram","work")):
            row = json.loads(next(rows))
            if (row["round"], row["sessions"], row["interval"], row["arm"]) != (r,sessions,interval,arm):
                raise ValueError("trial order")
            runs = row["runs"]
            times = [t for run in runs for t in run["ns"]]
            if len(runs)!=sessions or len(times)!=4096 or min(times)<=0:
                raise ValueError("incomplete")
            pair[arm] = [sum(times[:n]) for n in (256,1024,2048,4096)]
            pair[arm].extend([row["elapsed"],runs[-1]["file_bytes"]])
        ratios = [a/b for a,b in zip(pair["work"],pair["ram"])]
        groups.setdefault((sessions,interval),[]).append(ratios)
        print(r,sessions,interval,pair["work"],pair["ram"])
for key, pairs in groups.items():
    print("sessions interval",*key)
    for name, values in zip(("256","1024","2048","4096","elapsed","size"),zip(*pairs)):
        print(name,*(round(f(values),3) for f in (min,statistics.median,max)),
              sum(x<1 for x in values))
