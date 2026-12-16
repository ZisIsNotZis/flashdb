Synthetic WSL2 ext4, release, sequential session, 5,000 orders, identical cloned seed.
Before measurement: compare scan, RAM only and default in all six permutations per case.
160 calls including first query. Stable C7 vs adding status to projection and sort halfway,
each with zero or 25% committed C7 inserts. Expect RAM to remove scans, disk to incur
build cost before saving per-read work, changes to shorten reuse. Compare paired total
client time, insert time, file lengths and access paths. No device or external comparison.
Exclude startup, final inspect, close and independent reopen check. Smoke 64 calls per arm.
Follow-up: replace scan with Cost in all six permutations. Predict lower build spending when RAM already serves reads. Keep every other parameter fixed.

Both matrices finished with all answers in lexical order checked against generated rows,
including one extra read after reopening with adaptation off per arm. 144 sessions × 160
measured calls. No restart amortization, startup, concurrent sessions or cold-cache claim.
Client time spans frame write through response receipt. File length is logical, not allocated.
The changed query keeps customer C7 and changes projection and ordering only.

Score with python score.py < logs/run.out and python score.py --cost < logs/cost.out.
Repeat via bash run.sh and bash run.sh --cost respectively. Compare within matrices only.
In the first matrix default/scan paired ratios range 0.583–0.953, default/RAM 1.776–6.232.
In the second, Cost built the same number of covering reads as default in all four cases,
contrary to the prediction. Default/Cost ranges straddle 1 in every case.
Stable first matrix, medians of per-session sums in ms: first 42 calls default 136.015,
RAM 12.426. Remaining 118 default 14.231, RAM 16.296. Median build_commit_ns / 1e6
108.815 and build_ns / 1e6 11.613. These are separate medians, not additive identities.
Test deferred admission against RAM service after it becomes available, including workloads
that cannot fit RAM and repeated reopen before drawing any default-policy conclusion.
