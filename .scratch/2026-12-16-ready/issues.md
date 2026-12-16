Ready groups on WSL2 ext4, synthetic, 256 orders per arm. Same seed, order,
oracle and durability settings as the previous singleton ticket. Independently
repeat sizes 1, 4 and 16 in six permutations on fresh instances. Measure full
client batch latency and time to service all 256 requests. SQL groups share one
outer transaction with per-order savepoints/subtransactions. PostgreSQL pipelines
prepared function calls. Require one Flashdb durability group per successful
batch and exact ordered results, including the insufficient-stock fallback.
These tiny inputs stay under the group byte cap. Verify all tables on reconnect.
Comparable on this closed single-client trace, not on arbitrary crashes/errors:
Flashdb batches can have durable prefixes and are not SQL transactions.
Expect the commit gap to narrow with grouping. No queue time, checkpoint at end,
power-loss, concurrent client or saturation claims. 16-order smoke per size.

Follow-up: benchmark before/after lazy selector fallback and in-place projection.
Expect less lookup time, uncertain end-to-end benefit because commits dominate.
Ten alternating AB/BA pairs, 40 calls of 256 distinct declared-key reads, then
256 priced orders at batch 16 per arm. Check unchanged lookup outcomes and exact
business outputs and state. No checkpoint timing. Before and after executable
hashes in logs/selector.out. The external measurements above predate this edit.

Use the PostgreSQL 18.7 and Python setup in ../2026-12-16-orders/issues.md.
Run bash run.sh --smoke then bash run.sh, redirect stdout and score via
python score.py < logs/run.out. Each size used six permutations, 4,608 orders
per size. All 13,824 normalized results and all 54 full snapshots matched.
Compare within sizes: each size ran separately. Paired total Flashdb/SQLite
medians 1.535, 2.028, 2.730 and Flashdb/PostgreSQL 2.132, 2.137, 1.848.
The gap did not consistently narrow as hypothesized. Pooled p99 for groups
of 16 rests on only 96 calls per engine. No strong tail inference.
PostgreSQL was stopped after every experiment. This is a delivered-interface
assessment with setup, final state verification and connection close excluded.
Engine, driver and process costs differ. No device-level or cache attribution.

Run bash run-selector.sh --smoke then bash run-selector.sh and score via
python score-selector.py < logs/selector.out. The control patch applies only
in a temporary source copy. Repeated unique-key reads improved in all 10
pairs (median paired after/before 0.480). Full order median ratio was 0.989,
range 0.913–1.067, with 6/10 improvements. Subtracting measured commit duration
leaves other storage, transport and client costs together, not a pure CPU measure.
The release code avoids redundant candidate generation for _ref and declared
keys and projects the decoded matching row. Staged ambiguity is still checked.
The workspace suite passed 484 tests, including the direct-selector regression.

Invalid replay smoke: logs/replay-smoke.out used identical binary hashes because Cargo
reused a shared target across temporary and live source roots. The original measurements
in logs/selector.out used binaries copied before editing and rebuilt after editing,
with distinct hashes. run-selector.sh now cleans the engine package between builds,
refuses identical binaries and the scorer independently rejects identical/changing hashes.
The corrected smoke is in logs/rebuilt.out. Its control hash matches the original.
The candidate gained the direct-selector test after the first measurement, changing
source line numbers and binary hash. A separate confirm run uses the final build.
logs/confirm.out matched both corrected smoke hashes. Ten further pairs gave median
ratios 0.501 for lookups (10/10 faster), 1.024 for orders (4/10 faster). The
microbenchmark effect reproduced. The business result remains inconclusive.
