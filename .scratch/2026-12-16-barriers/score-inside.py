import json
from statistics import median
import sys
rows = [json.loads(line) for line in sys.stdin]
data = {(r['round'],r['batch'],r['instrumented']):r for r in rows}
if len(rows)!=24 or len(data)!=24:
    raise ValueError("incomplete set")
for batch in (1,16):
    ratios, shares, first, second, wall = [], [], [], [], []
    for i in range(6):
        control, diag = [data[i,batch,d] for d in (False,True)]
        if any(len(r['wall_ns'])*batch!=128 or len(r['sync'])!=len(r['wall_ns']) for r in (control,diag)):
            raise ValueError("length")
        sync = diag['sync']
        if any(len(pair) not in (2,3) for pair in sync) or any(control['sync']):
            raise ValueError("unexpected sync count")
        elapsed = sum(sum(pair[-2:]) for pair in sync)
        shares.append(elapsed/diag['commit_ns'])
        wall.append(elapsed/sum(diag['wall_ns']))
        ratios.append(sum(diag['wall_ns'])/sum(control['wall_ns']))
        first.extend(pair[0] for pair in sync if len(pair)==2)
        second.extend(pair[1] for pair in sync if len(pair)==2)
    print('batch',batch,'first/second median us',round(median(first)/1000,1),round(median(second)/1000,1))
    for name,values in [('diag/control',ratios),('two/commit',shares),('two/wall',wall)]:
        print(name,*(round(f(values),3) for f in (min,median,max)))
