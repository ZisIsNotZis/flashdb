"""Refuse incomplete runs and summarize paired ratios, never ratios of medians."""
import itertools
import json
import sys
from statistics import median


def load(lines):
    records = {}
    for line in lines:
        r = json.loads(line)
        interval = r['interval']
        key = interval, r['shift'], r['arm'], r['round']
        inserts = 640 // interval if interval else 0
        if (key in records or len(r['ns']) != 640 or len(r['paths']) != 640
                or min(r['ns']) <= 0 or r['checks'] != 1 + inserts
                or any((path == 'insert') != bool(interval and i % interval == 0)
                       for i, path in enumerate(r['paths'], 1))
                or (r['arm'] == 'scan' and set(r['paths']) - {'insert', 'scan'})):
            raise ValueError(f'invalid trace {key}')
        records[key] = r
    if len(records) != 108:
        raise ValueError(f'expected 108 records, got {len(records)}')
    return records


def report(records):
    print('interval shift arm | median ms total, inserts | paired /scan median at 160 320 480 640 | final min max wins | rows built min max | median file bytes')
    for interval, shift in itertools.product((0, 16, 4), (False, True)):
        groups = {arm: [records[interval, shift, arm, r] for r in range(6)]
                  for arm in ['scan', 'base', 'deferred']}
        for arm, group in groups.items():
            total = median(sum(r['ns']) for r in group)
            writes = median(sum(t for t, p in zip(r['ns'], r['paths']) if p == 'insert')
                            for r in group)
            ratios = [[sum(r['ns'][:i]) / sum(s['ns'][:i])
                       for r, s in zip(group, groups['scan'])] for i in [160, 320, 480, 640]]
            built = [r['physical']['rows_built'] for r in group]
            print(interval, shift, arm, '|', round(total/1e6, 1), round(writes/1e6, 1),
                  '|', *(round(median(v), 3) for v in ratios),
                  '|', round(min(ratios[-1]), 3), round(max(ratios[-1]), 3),
                  sum(x < 1 for x in ratios[-1]), '|', min(built), max(built),
                  '|', int(median(r['file_bytes'] for r in group)))


if __name__ == '__main__':
    report(load(sys.stdin))
