Diagnostic on the shipped Linux GNU binary with disk adaptation disabled to isolate
the authoritative write. WSL2 ext4, 128 committed orders or condition fallbacks per
run, sizes 1 and 16 in ABBA ABBA order. Check outcomes and full reopened state.
Trace session fdatasync/fsync with -ttt -T -y and ftruncate. Require at least two
successful syncs targeting data.redb in each measured call; preserve extras.
First 16-call smoke assumed exactly two and failed on call 11 (three). Expanded
the probe before formal measurement to check for associated file length changes.
Hypothesis: the two durable syncs explain most commit wall time. Measure combined
sync time / authoritative commit time and separate the two on ordinary calls.
Tracing and concurrent Windows tests can distort latency; no external comparison.

Follow-up because ptrace can inflate non-syscall time: compare six alternating pairs
of the shipped session and a diagnostic copy using same locked dependency versions
and one timer around the unchanged FileBackend::sync_data call, printing elapsed ns
to a private log after each sync. No skipped calls or changed ordering. Include all
128 calls or eight groups of 16 per arm. Log stat after each response outside timers.
Check both arms against independent business state.

Results. The trace (logs/run.out) counted two fdatasync calls in all 528 non-resize
groups, three in all 16 groups with ftruncate. redb 4.5.0 page_manager.rs at
2420–2427 syncs after growing the file before publishing its layout, and at 1849
and 1868 flushes before and after switching the primary commit slot. Keep both
barriers. For comparison with the transaction timer only the last two are used:
a growth sync can precede txn.commit(). Under strace these took median 52.9% of
singleton commit time. The diagnostic copy (logs/inside.out) measured 91.7% and
94.5% of commit time at 1 and 16 orders respectively, and 78.0% and 53.9% of
whole call time. Untraced diagnostic/control client ratios spanned 0.809–1.219
and 0.775–1.454; do not treat the percentages as precise or portable. Reporting
elapsed syscall time excludes trace stops and extra traced calls can inflate
the transaction denominator. No durability or runtime dependency changes shipped.
Reducing allocator bookkeeping alone is unlikely to eliminate the single-order
gap here. Keep the two barriers and test amortization with ready work; faster
storage or another durable protocol would require independent comparisons.

Reproduce in Linux with strace on PATH, the Python environment from the orders
ticket, and the Linux ZIP extracted via unzip. Set PKG to its extracted directory.
From this ticket run bash run.sh "$PKG" and python score.py < logs/run.out.
For the probe copy set OUT to an unused absolute path and run
bash build-instrumented.sh "$OUT" then
python inside.py "$PKG" "$OUT/target/x86_64-unknown-linux-gnu/release/flashdb-session"
and python score-inside.py < logs/inside.out. Append --smoke for a shorter check.
The dependency path patch applies only inside OUT. The build requires cached
locked dependencies. The first local strace startup needed a local libunwind8.
