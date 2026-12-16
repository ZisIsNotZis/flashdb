import json
import math
import sys
from statistics import median

rows = [json.loads(line) for line in sys.stdin]
data = {(r['batch'], r['engine'], r['round']): r for r in rows}
if len(rows) != 54 or len(data) != 54 or len({r['state_sha256'] for r in rows}) != 1:
    raise ValueError('incomplete or inconsistent states')
print('size engine | pooled call p50 p99 ms | total median ms | paired flashdb/engine min median max | median commit fraction')
for b in (1, 4, 16):
    totals = {}
    for engine in ('flashdb', 'sqlite', 'postgres'):
        group = [data[b, engine, i] for i in range(6)]
        if any(len(r['ns'])*b != 256 or min(r['ns']) <= 0 for r in group):
            raise ValueError('invalid call count or duration')
        times = sorted(x for r in group for x in r['ns'])
        totals[engine] = [sum(r['ns']) for r in group]
        ratios = [a/t for a,t in zip(totals['flashdb'], totals[engine])]
        share = None
        if engine == 'flashdb':
            share = median(r['settings']['timed_commit_ns']/sum(r['ns']) for r in group)
        print(b, engine, '|', *(round(times[math.ceil(q*len(times))-1]/1e6,3)
              for q in (0.50,0.99)), '|', round(median(totals[engine])/1e6,2),
              '|', *(round(f(ratios),3) for f in (min,median,max)),
              '|', round(share,3) if share is not None else '-')
