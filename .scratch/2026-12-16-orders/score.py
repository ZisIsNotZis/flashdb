import json
import math
import sys
from statistics import median

records = [json.loads(line) for line in sys.stdin]
data = {(r['engine'], r['round']): r['ns'] for r in records}
if (len(data) != 18 or len(records) != 18 or
        len({r['state_sha256'] for r in records}) != 1 or
        any(len(t) != 256 or min(t) <= 0 for t in data.values())):
    raise ValueError('incomplete or inconsistent comparison')
for engine in ['flashdb','sqlite','postgres']:
    times = sorted(x for i in range(6) for x in data[engine, i])
    ratios = [sum(data['flashdb',i])/sum(data[engine,i]) for i in range(6)]
    print(engine, 'pooled p50 p99 ms', *(round(times[math.ceil(q*len(times))-1]/1e6,3)
          for q in (0.50,0.99)), 'paired flashdb/engine min median max',
          *(round(f(ratios),3) for f in (min,median,max)))
