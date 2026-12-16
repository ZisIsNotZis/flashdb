Synthetic WSL2 ext4 release. Same 336 orders per session (every 16th falls back),
8 singleton batches, 4 × 8, 3 × 64, idle 250 ms, 8 singleton batches then 96.
Compare six permutations fixed16, ready (up to 256), adaptive. Expect adaptive
to reduce commits vs fixed16 in bursts. Ready tests whether history helps beyond
using the current size. No future arrivals, size cap and byte bounds retained.
Measure wall time from NativeSession.call through decoded response, excluding idle
and verification. Compare within round. Verify every response and all four tables
after reopen. Odd rounds kill session after final ack, even inspect and close.
Smoke one permutation with forced kill. No OS crash or power-loss claim.

All 6,048 orders and 18 recovered states matched. Nine forced process terminations.
Inspect on the three normally closed adaptive runs showed one idle reset each.
Medians over 336 orders (24 ready batches): fixed16 166.693 ms,
ready 118.975 ms, adaptive 114.318 ms. Paired adaptive/ready median 0.998,
range 0.916–1.259; no incremental advantage established. The 96-order burst after
returning to singletons took two groups adaptive, one ready, six fixed16. Adaptive
was slower than ready on that burst in all six pairs. Fixed remains default:
a larger group increases the number of orders whose outcome may be unknown
after an error. At zero-based failure index 500 the tests confirm 496 previously
acknowledged orders for fixed16 vs 256 for ready on these tiny requests.
The new Ready Rust enum variant requires downstream exhaustive matches to add a case.

Run bash run.sh --smoke then bash run.sh using the Python environment described
in ../2026-12-16-orders/issues.md. Score stdout via python score.py. 485 tests
passed in cargo test --workspace --locked --offline -j2. Logs in logs/.
