# Harness validation and missing-KPI fix (2026-11-12, Windows)

## Outcome and scope

The Python harness tests run here, but this is not a flashdb-vs-sqlite/postgres performance result.
No engine benchmark, Rust test or postgres server was run; the historical negative external result
and INVALID Linux blocks were left unchanged. Implementation changes are only in harness/.

## Reproduction and observed results

From D:/vibe/flashdb/harness:

- Initial `python -X utf8 -m unittest discover -s tests -v`: import failures because pytest was absent;
  unittest is not the project's runner. System Python is 3.14.10.
- `uv run --with pytest python -m pytest -q`: **208 passed, 2 failed**, 45.42 s.
  See `harness-before.log`. uv selected CPython **3.15.2**, pytest **9.2.0** in a local/cache environment;
  no system dependency was installed. Its incidental uv.lock rewrite was restored byte-for-byte to HEAD.
- New missing-counter regressions before implementation: **6 failed, 1 passed** (`harness-kpi-before.log`).
- After first local KPI fix, the raw JSON -> normalizer integration regressions still exposed the
  upstream zero-filling: **2 failed, 1 passed** (`harness-raw-before.log`). This prevented a shallow fix.
- Final `uv run --frozen --with pytest python -m pytest -q`: **220 passed, 1 skipped**, 17.53 s,
  exit 0 (`harness-after.log`). Eight warnings are pytest temporary-directory cleanup WinError145,
  not assertion failures. The skipped check requires a real Linux ps/bash process.
- `harness-environment.log` records the actual test interpreter and pytest version;
  `harness-diff-check.log` records diff whitespace validation.

## Defect, correction and relevant interfaces

`baseline_0b._region_totals` treated missing regions/counters, explicit nulls and an empty run as zero.
A partial write sum could therefore become a low write amplification KPI without all instruments.
`cold_0b.window_records` also zero-filled absent raw counters *before* KPI accounting, so fixing just
`flashdb_kpi` would not protect actual driver output.

- `harness/flashdb_harness/cold_0b.py:window_records` preserves missing-counter provenance in an
  additive `missing_region_counters` list, only when missing. Legacy numeric defaults and throughput
  reducers are unchanged; existing consumers do not have to accept null numeric fields.
- `harness/flashdb_harness/baseline_0b.py:_region_totals,flashdb_kpi` propagate absence per counter:
  a missing counter in any window/region makes that total null; write total/write_amp or read total/
  bytes-per-request are null with a reason naming the missing source. Available independent counters
  still contribute valid readings. The audit `readings.region_totals` also retains nulls.
- Explicit empty regions are a valid idle zero: engine/src/metrics.rs documents idle region omission.
  Explicit all-zero counters remain measured zero. Complete existing KPI arithmetic is unchanged.
- Tests in `harness/tests/test_baseline_0b.py` cover missing and null regions/counters, partial sums,
  empty runs, explicit idle zeros and raw JSON normalizer integration.

The two host-specific initial failures received minimal treatment: recompute_records serializes its
relative workdir as POSIX (same output on Linux), and hardware-presence assertions no longer demand
this particular Linux laptop's sysfs features on every host. A separate real Linux probe test keeps
concurrent-work detector coverage, skipped only outside Linux. Linux measurement code was not ported.

## Independent scorer review (read-only, report to manager)

Reviewed score-pair.py and paired-200.sh plus the manager's five regression tests. Fixed five-pair
requirement matches roadmap WP-2's five blocks; smoke files are named separately and bypass scoring,
so the fixed requirement does not break smoke semantics. INVALID/start-load/rung rejections are useful
and existing complete met/falsified branches remain covered (synthetic reducer fixtures, not load).

Two pre-existing shell interactions still mattered: --pairs 1 could replace p1 while old p2..p5 stayed
and the scorer could then accept a mixed campaign; a nonzero driver exit was not checked before adding
an end header and scoring a potentially truncated arm. These were reported at 09:15; manager accepted
ownership at 09:17 to harden shell preflight/stale-output/driver-exit handling. I did not edit those files.

## Limits and next useful verification

Manager review/acceptance and Linux full-suite run remain appropriate. Synthetic telemetry tests prove
missing-source handling, not instrumentation equivalence across engines or physical I/O totals.
Already-normalized historical files that lost missing-source provenance cannot be repaired from zeros
alone: re-read raw driver logs when auditing them. Current flashdb write sums still exclude ordinary
memtable-publish output as their method explicitly says; SQL byte counters differ in meaning. This fix
does not establish fair efficiency comparability, sustained load, learner success, or an external win.


## Historical-file audit and final checkpoint

Reproduction: `python -X utf8 .scratch/92-takeover/harness-audit.py` from repository root;
output `harness-historical-audit.json` records source SHA256, dialect, windows and KPI fields.
All 15 saved M1 flashdb windows files have populated byte counters in their *stored normalized*
representation, so none newly become unknown. For b1/rung-200 the stored sums are write 1,369,792 B,
read 173,192,464 B. This is not proof the instruments were complete before historical normalization:
its former zero filling cannot be reversed without matching raw logs. These files are deliberately
read through saved_window_rows, not incorrectly passed through the raw-driver dialect parser.

One existing raw file, `89-m3b-paired-200/runs/invalid-2026-10-27/p1-declared.out`, was also parsed
through window_records -> flashdb_kpi: those raw counter fields are complete. It remains explicitly
INVALID; this checks parser/counter compatibility only, and its rates must not be cited.
The audit uses a placeholder ingest denominator and reports no write_amp conclusions.

Added a raw explicit-null index_output_bytes integration case at manager request; this remains
synthetic (unlike the historical audits above). An attempted final whole-suite rerun after adding
that test timed out at 180s in a wrapper; the prior completed 220-pass log must not be relabelled as
a newer result. A new run uses an isolated --basetemp to avoid pytest's Windows temporary-directory
garbage collection. Manager is independently running final acceptance; no further source edits.


### Final accepted execution evidence

Final complete source state (including raw explicit null case):
`uv run --frozen --with pytest python -m pytest -q --basetemp=D:/vibe/flashdb/.scratch/92-takeover/harness-pytest-final`
completed with **221 passed, 1 skipped in 50.14s**, exit 0, no warnings (`harness-final.log`).
The manager independently reran and reported **221 passed, 1 skipped in 52.19s**, exit 0
(`manager-harness-final.log`). The isolated basetemp run succeeded but that does NOT establish
the earlier 180s timeout cause; the cause remains unknown. Prior 220-pass and timeout records are
retained as historical intermediate evidence, not the final test count.

User GPU hard pause relayed by manager at 09:33: this work package has **no GPU PID, no GPU
reservation, no GPU inference/training/benchmark, and no scheduled GPU retry**. No GPU work will
be started without explicit renewed authorization. Only the reported CPU/Python tests were run.

Handoff complete: manager owns review, SSOT integration and commit; no further implementation
or resource retries scheduled by this worker.
