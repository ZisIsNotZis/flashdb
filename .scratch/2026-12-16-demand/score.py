import json
import sys
from statistics import median

rows = [json.loads(line) for line in sys.stdin]
data = {(r['policy'],r['round']):r for r in rows}
if len(rows)!=18 or len(data)!=18:
    raise ValueError("incomplete matrix")
phases = dict(single=(1,8),small=(8,4),burst=(64,3),resume=(1,8),second=(96,1))
trace = [(k,n) for k,(n,m) in phases.items() for _ in range(m)]
for r in rows:
    if (r['crash'] != bool(r['round']%2) or
        [(s['phase'],s['size']) for s in r['samples']] != trace or
        any(not 1<=s['groups']<=s['size'] or s['ns']<=0 for s in r['samples'])):
        raise ValueError("invalid trial")
for phase in [*phases, 'all']:
    print(phase,'median total ms, group range, paired vs ready (min median max)')
    for p in ['ready','fixed16','adaptive']:
        runs = [[s for s in data[p,i]['samples'] if phase in ('all',s['phase'])] for i in range(6)]
        times = [sum(s['ns'] for s in run) for run in runs]
        groups = [sum(s['groups'] for s in run) for run in runs]
        if p=='ready':
            baseline = times
        ratios = [x/y for x,y in zip(times,baseline)]
        print(p,round(median(times)/1e6,3),min(groups),max(groups),
              *(round(f(ratios),3) for f in (min,median,max)))
print('adaptive idle resets', [r['stats']['idle_resets'] for r in rows if r['policy']=='adaptive' and not r['crash']])
