Paired Linux release Work vs RAM only on identical 5,000-row seeds, default
RAM budget, six rounds alternating order. Fixed 4,096 calls. One session or
16 sequential reopens. Stable C7 or insert every 64th call. Predict that
session turnover amortizes early Work construction by avoiding repeated RAM
relearning, while maintenance reduces gains. Check cumulative paired ratio
at 256, 1024, 2048 and 4096, number of pairs faster, added file length.
Client wire time includes commits and learning, excludes serialization, parsing,
setup and session restart. Also report whole loop elapsed including restarts,
inspect, client checks and file stats. Verify replies and reopened inserts.
Smoke 256 calls and two sessions in place of 16.

Run bash .scratch/2026-12-16-reuse/run.sh [fresh-output-dir] at repo root with
Python 3, unzip and the archived x86_64 Linux package. Rescore with python
.scratch/2026-12-16-reuse/score.py .scratch/2026-12-16-reuse/logs/formal.out.
Logs show paired Work and RAM arrays (ns at four prefixes, elapsed ns, final
logical bytes) then min/median/max Work divided by RAM and count below one.

196,608 timed calls plus 48 final ordered reads and 1,536 inserted-key checks.
At 2,048 calls all four median ratios were >1. At 4,096 the single-session
ratios were 1.033 (1/6 faster) and 1.092 with inserts (0/6). With 16 sessions
the ratios were 0.856 and 0.946 (both 5/6), whole-loop 0.898 and 0.957
(5/6 and 4/6). Ranges crossed 1 for both turnover cases. Work file length
2,772,992 bytes vs RAM 1,388,544 in all cases. The earlier short-run loss
can reverse under reuse. This does not isolate maintenance from changes in
result size. Repeated restarts also affect cache and scheduling. Do not set
a universal break-even threshold or silently disable persistence by default.

Run python .scratch/2026-12-16-reuse/counters.py /path/to/extracted-linux-package
for the counter diagnostic (logs/counters.out). Default B-tree hit RAM at call 5.
Call 43 hit persistent covering, with adaptation.indexed_reads still 38 and
834,500 bytes charged to RAM. Both representations can coexist. These client
measurements include no estimate of the opportunity cost of that RAM.
