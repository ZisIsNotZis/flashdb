Synthetic release, WSL2 ext4. 5,000 orders, identical cloned seed, all six orderings of
RAM-only (budget zero = scan), optimistic Cost, deferred Cost. 160 calls per arm,
one or four processes, 0 or 8 MiB secondary budget, stable reads or every fourth call
a committed insert plus query change halfway. Same ordered oracle as mixed ticket.
Measured client sum includes first query, excludes startup/inspect/close and final reopen
check. Compare paired ratios and rows built. Expect deferred to save build with RAM,
pay extra scans without RAM, potentially lose after repeated reopen. 64-call smoke
showed the intended admission split. No throughput or external comparison.
Follow-up: replace optimistic with base for all eight cases. Expect measured rent to reject more builds when no RAM and commit costs are high, though late admission risks spending near trace end.

Reproduce with bash run.sh and bash run.sh --base. Score using python score.py < logs/run.out
and python score.py --base < logs/base.out. Each matrix had 144 trials, 23,040 measured
calls and 144 additional ordered checks after reopening without adaptation. Smoke startup
initially preceded build completion. The first base smoke collided with the seed folder
name, corrected before measurements by naming the seed separately. Compare arms within
a matrix only. Timings varied between matrices. All file bytes are logical lengths.

With 8 MiB, deferred built zero rows and beat optimistic in 24/24 pairs. Without RAM
both built, with ratio ranges crossing 1 in every case. Base built zero in all 48 trials.
Without RAM, deferred/base ranged 1.644–2.098 for mixed across both session counts,
but 0.807–0.944 for stable single-session reads. Mixed changes ordering AND projection
and inserts, so this cannot attribute the loss to any one of those factors. Vary them
independently over longer horizons. Neither policy is established as universally better.
