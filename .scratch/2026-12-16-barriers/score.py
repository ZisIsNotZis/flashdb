import json
from statistics import median
import sys

runs = [json.loads(line) for line in sys.stdin]
if [r['batch'] for r in runs] != [1,16,16,1]*2:
    raise ValueError("incomplete run")
for batch in [1,16]:
    shares, first, second, extra = [], [], [], []
    for r in runs:
        if r['batch'] != batch:
            continue
        if len(r['sync'])*batch != 128 or len(r['wall_ns']) != len(r['sync']):
            raise ValueError("wrong group count")
        for i, group in enumerate(r['sync']):
            if any(call != 'fdatasync' for call,_ in group) or len(group) != 2 + (i in r['resized']):
                raise ValueError(f"unexpected sync pattern at {i}")
            if len(group)==2:
                first.append(group[0][1])
                second.append(group[1][1])
            else:
                extra.append(group[0][1])
        # On growth the additional sync may fall outside txn.commit(), so use
        # only the last two synchronous calls for the comparison to commit time.
        shares.append(sum(t for g in r['sync'] for _,t in g[-2:])/r['commit_ns'])
    print('batch',batch,'ordinary',len(first),'resized',len(extra),
          'ordinary first/second median us',median(first)/1000,median(second)/1000,
          'last-two/commit min median max',*(round(f(shares),3) for f in (min,median,max)))
