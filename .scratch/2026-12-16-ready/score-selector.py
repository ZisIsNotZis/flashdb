import json
from statistics import median
import sys
rows = [json.loads(line) for line in sys.stdin]
d = {(r['arm'],r['round']):r for r in rows}
if len(rows)!=20 or len(d)!=20 or any(len(r['lookup_ns'])!=40 or len(r['orders_ns'])!=16 for r in rows):
    raise ValueError('incomplete run')
hashes = {arm: {d[arm, i]['binary_sha256'] for i in range(10)} for arm in ('before', 'after')}
if any(len(values) != 1 for values in hashes.values()) or hashes['before'] == hashes['after']:
    raise ValueError('each arm requires a single distinct binary')
for name in ['lookup_ns','orders_ns','noncommit_ns']:
    def total(r):
        if name=='noncommit_ns':
            return sum(r['orders_ns'])-r['commit_ns']
        return sum(r[name])
    a,b = [[total(d[arm,i])/1e6 for i in range(10)] for arm in ['before','after']]
    ratios = [y/x for x,y in zip(a,b)]
    print(name,'median ms before after',round(median(a),3),round(median(b),3),
          'paired after/before min median max',*(round(f(ratios),3) for f in (min,median,max)),
          'wins',sum(r<1 for r in ratios))
