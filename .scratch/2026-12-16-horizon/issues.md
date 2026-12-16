Synthetic WSL2 ext4 release, single session with RAM index budget zero. Six permutations
of scan, base Cost, deferred Cost. Each starts from same 5,000-order B-tree seed.
640 calls. Factorial: no inserts, every 16th, every 4th. Independently keep query fixed
or add status to projection and sort after 320 calls. Expect early construction to pay
on long stable reads, slower or interrupted payback with writes and/or new layout.
Compare cumulative client sums at 160, 320, 480, 640 within each round. Also measure
insert time, builds and file lengths. Exclude startup, close, inspect, reopen checks.
Inserted orders match C7, increasing result size until limit 100. Verify each ordered
response and check all inserts by unique lookup after reopen. Smoke 64 calls, one order.

Run bash run.sh from this directory. Score with python score.py < logs/run.out.
108 sessions × 640 timed calls, 3,708 additional checks (108 final reads and 3,600
insert lookups). Every deferred/scan pair ended below 1. Stable 25% inserts went
from median 1.051 at call 160 to 0.529 at 640. Changing query after 320 calls at
25% inserts produced median 0.712 at 320, 0.840 at 480, 0.737 at 640. This is
consistent with paying for a second layout: 10,108 rows built vs 5,014 unchanged.
File length 5,541,888 vs scan 1,388,544 bytes. Base delayed construction and ended
slower than scan by median in all three shifted cases. File lengths are logical,
not allocated. No portable cutoff: synthetic C7, growing result and session reuse,
one host, one change, no RAM index. The subsequent local PostgreSQL package download,
extraction and Python environment setup overlapped part of this run. No PostgreSQL
server or other benchmark ran concurrently. Treat timing as directional.
