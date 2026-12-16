import itertools
import json
import sys
from statistics import median

reference = 'base' if '--base' in sys.argv else 'optimistic'
arms = ('ram',reference,'deferred')
records = {}
for r in map(json.loads,sys.stdin):
    key = r['budget'],r['sessions'],r['mixed'],r['arm'],r['round']
    runs = r['runs']
    if (key in records or len(runs)!=r['sessions'] or
            any(len(x['ns'])!=160//r['sessions'] for x in runs) or
            sum(x['paths'].count('insert') for x in runs)!=40*r['mixed']):
        raise ValueError(key)
    records[key] = (sum(sum(x['ns']) for x in runs)/1e6,
                    sum(x['physical']['rows_built'] for x in runs))
if len(records)!=144:
    raise ValueError('incomplete matrix')
print(f'MiB sessions mixed | median ms RAM-only {reference} deferred | deferred/{reference} min median max | {reference}, deferred built')
for case in itertools.product((0,8388608),(1,4),(False,True)):
    times = [[records[case+(a,i)][0] for i in range(6)] for a in arms]
    ratios = [d/o for d,o in zip(times[2],times[1])]
    print(case[0]>>20,*case[1:], '|',*(round(median(t),2) for t in times),
          '|',*(round(f(ratios),3) for f in (min,median,max)),
          '|',*(sorted({records[case+(a,i)][1] for i in range(6)}) for a in arms[1:]))
