import json
import sys
from statistics import median

rows = [json.loads(line) for line in sys.stdin]
arms = ['cost' if '--cost' in sys.argv else 'scan','ram','default']
cases = ['stable','writes','shift','both']
data = {(r['case'],r['arm'],r['round']):r for r in rows}
if len(rows)!=72 or len(data)!=72:
    raise ValueError('expected 72 distinct records')
for case in cases:
    times = {}
    for arm in arms:
        group = [data[case,arm,i] for i in range(6)]
        if any(len(r['ns'])!=160 or len(r['paths'])!=160 for r in group):
            raise ValueError('incomplete trace')
        times[arm] = [sum(r['ns'])/1e6 for r in group]
        print(case,arm,'median ms',round(median(times[arm]),2),
              'insert ms',round(median(sum(t for t,p in zip(r['ns'],r['paths']) if p=='insert')/1e6 for r in group),2),
              'file bytes',sorted(set(r['file_bytes'] for r in group)),
              'covering',sorted(set(r['paths'].count('learned_covering') for r in group)))
    for base in arms[:2]:
        ratios = [a/b for a,b in zip(times['default'],times[base])]
        print('default/'+base,*(round(x,3) for x in [min(ratios),median(ratios),max(ratios)]))
