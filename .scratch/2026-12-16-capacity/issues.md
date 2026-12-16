Prospective diagnostic, WSL2 ext4, synthetic stored-price order. Same delivery
and database settings as the resource ticket. Constant precomputed arrival times,
one FIFO consumer per trial, no drops. Dispatch one or up to 16 already arrived
orders immediately, no future-fill wait. One response timestamp for all orders in
a call. Verification after that response may delay the next dispatch. Record start,
stop (ns from epoch), size. Derive order wait and latency from the original due
time even during overload. Drain the entire queue and verify every order and
complete paged state after reconnect. New database per trial, one private cluster.
Triangular rotation balances engine position over three rounds, not host drift.
Sweep 3 seconds each: cap 1 at 200,400,800/s and cap 16 at 400,1600,4800/s.
Additional hold: one 30 s trial per engine at 400/s cap 16. No warm-up exclusions.
Predict singleton queue growth near 400/s for Flashdb, later for SQL; draining
already due calls may arrest growth. Report nearest-rank p99 and fractions beyond
10 ms as descriptive readings only. No substitution for prior Windows assessment,
quiet M3 protocol or a production SLO. Smoke includes multi-page final states.

Reproduce with bash .scratch/2026-12-16-capacity/run.sh [fresh-output-dir]
from repo root in the Python/libpq/PG_BIN environment documented in
../2026-12-16-orders/issues.md. Requires the archived Linux release and unzip.
The output directory defaults to a temporary one. To rescore originals run
python bench/priced-order/score_capacity.py .scratch/2026-12-16-capacity/logs
in that environment. The scorer checks the pinned session digest recorded
by the producer, exact series order, key engine settings, generated state
hash, arrival eligibility and coverage. The producer checks every reply
in memory. Logs keep timings and state hashes, not the replies themselves.
peak_due counts orders available just before dispatch, including the group
dispatched. ontime_by_end counts responses by the trial horizon, not by a
per-request deadline. Service includes transport and response normalization.
Window stats assign orders by due time. The three p99s need not add.

Results in logs/score.out. All 221,400 sweep orders and 36,000 hold orders
matched, including complete state after reconnect. Both closed-loop resource
smokes (compare.py --smoke --resources --batch 1 or 16) also passed.
One-minute guest load at sweep starts ranged from 7.75 to 24.06. Shared host,
no isolation. At 400/s singleton Flashdb p99 service was 7.0–9.9 ms, but
wait p99 was 171–1,569 ms. Capping at 16 already due orders reduced latency
p99 from 174–1,572 to 15.5–20.0 ms. At 4,800/s even cap 16 drained for
5.03–5.86 s beyond 3 s. All three engines accumulated queues at this rate.
In the 30 s hold Flashdb made 7,608 calls for 12,000 orders. Five-second p99
ranged from 15.2 to 25.2 ms, rising in the last two windows. Only 12 orders
remained at 30 s and cleared in 10.2 ms. No sustained runaway here, no evidence
of indefinite stability or the cause of the late rise. Fraction beyond 10 ms
was 14.03% vs SQLite 1.51% and PG 0.79%. Different arms form different groups.
This evaluates a common policy, not equal group sizes. Native groups can
acknowledge a prefix on exceptional errors unlike a shared SQL transaction.
