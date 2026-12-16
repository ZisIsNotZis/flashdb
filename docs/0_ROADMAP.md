# EXPLICIT

## Delivery goal

The user explicitly requested an active goal through actual completion, without intermediate
slice reports. The goal remains active in the current chat. Deliver the useful database in
`2_GOAL.md`: one clear whole-intent call, safe learned physical alternatives and demand-shaped
execution, bounded operation, and honest normal-setup SQLite/PostgreSQL assessment. A test count,
completed roadmap or the historical inventory pilot is not completion. The supplied WSL2 shell and Windows interop host the current work. Other projects retain
resource priority. No GPU, reboot or global installation is needed.

## November evidence and later corrections

- The typed API executes dependent reads, logical keyset pages, private stored-value
  read/compute/write programs, final-net uniqueness/references/reverse uniqueness, condition-only
  fallback and poststate returning. The server-priced order binds fresh identities, uses stored
  prices, handles repeated stock keys and commits its whole effect or its separate fallback.
  Six ordinary SQLite/PG calls match outcomes, business results and complete final state.
- `workspace-bounded-default-final.json` passed the full **426-test native workspace** with the normal B-tree default and unchanged
  source/fixtures. The Python broad check passed 237 with one skip, followed by four focused
  comparator checks after correcting rejected-write returning behavior. Historical global Temp
  cleanup warnings were retained; unrelated files were not removed.
- The redb 4.5 pager has a 32 MiB cache, page reuse, fast repair and transactional
  learned sorted/covering representations. Legacy WAL/tile remains a compatibility/control path.
  Native 256 MiB live-payload growth, delete/regrow, 4,096 hot updates and kill-after-ack/reopen
  recovered all 65,536 live identities exactly. Sampled private peak 47.3 MB; file size stayed
  939,528,192 bytes through churn. This is not an OS-cache cap or a space/speed win.
- Work and Cost physical policies, fixed16 and adaptive ready grouping are implemented as
  separate controls. Cost observes local source/entry/commit work and charges bounded investment;
  unknown values are null. Singleton calls never wait to fill groups. Unused constraints create
  neither unique nor reverse storage. Ordinary point/primary reads do not probe commit cost.
- A real Linux kernel in a one-CPU, 1 GiB user-local TCG guest passed **207 selected tests**, both
  static CLIs and Windows-created layout reuse/update/reopen. The first guest reproduced an
  unpriced-migration defect. At that time Cost retired layouts without compatible investment
  evidence, then relearned from local observations; the current guest rebuilt after 47 reads (the
  earlier guest needed 45; an observation, not a threshold). **Superseded:** that retirement was
  later shown to be a one-way loss on the ordinary business shape, where the RAM path answers
  first and observed rent never reaches the admission bound, so the layout could not be rebuilt
  (`.scratch/750/REPORT.md`). Cost now keeps such layouts serving and only prices the ones it
  admits itself (`7_INTERFACE.md`). Work can retain valid physical data. Input hashes and static
  ELF checks bind the result. Guest files were RAM-backed: no ext4/device, power-loss or Linux
  performance claim follows. No installer or Windows feature was enabled.

Evidence and reproduction: `9_IMPLEMENTATION.md`, `7_INTERFACE.md` and ticket 95
`issues.md`; raw failed and positive records are retained. Windows results remain Windows
results. The old M1--M6 ladder and Linux/container environment below are historical.

## Current host and continuation

2026-12-16 · [Project dashboard](../dashboard.html). The supplied shell is WSL2. The Windows
description below records the previous environment. In an isolated temporary target directory,
`cargo test --workspace --locked -j 2` passed 482 tests. A debug smoke of
`bench/learned-covering/measure_steady.py --rounds 1 --reads 100` on 5,000 rows checked
each ordered answer against generated keys in both arms. B built for 42 reads and served 58
covering reads. No timing inference. The instrument now distinguishes first cumulative lead
from lead maintained to the end of observation, both excluding first touch.
Backend comparisons in ticket 4565 cannot isolate adaptation. [Paired release traces](../.scratch/2026-12-16-mixed/issues.md) on WSL2 ext4 now isolate
scan, RAM and default on identical B-tree seeds. Across 160-call stable/changed projections
and 0/25% inserts, default beat scan but lost to RAM in every pair. Cost also built.
Stable default spent median 108.8 ms committing build steps, saving only about 2 ms
over RAM in the subsequent 118 calls. [Deferred Cost experiment](../.scratch/2026-12-16-deferred/issues.md)
gave RAM a chance to take over and beat optimistic in 24/24 pairs with 8 MiB, across
one or four sessions. With RAM disabled both still built. The base rent gate avoided
all builds and beat deferred in zero-RAM mixed traces but lost on stable single-session
reads. Keep defaults unchanged. [Longer traces](../.scratch/2026-12-16-horizon/issues.md)
independently varied writes and query change. At 640 calls with no RAM index, deferred
beat scan in all 36 pairs, at up to about 4× the logical file length. A shorter trace can
still lose. Timing was subject to host activity.

[Single-order comparison](../.scratch/2026-12-16-orders/issues.md) on WSL2 ext4 verified
4,608 responses and complete reconnected states. Flashdb took median paired 1.555×
SQLite WAL FULL and 2.045× PostgreSQL 18.7 client time. Separate controls put median
86.4% of singleton time in authoritative commit. Ready grouping reduced total time
but raised batch latency. [Ready-group comparison](../.scratch/2026-12-16-ready/issues.md)
verified 13,824 orders and 54 reconnected states. At sizes 1/4/16, Flashdb took
1.535/2.028/2.730× SQLite and 2.132/2.137/1.848× PostgreSQL paired median total time.
One durable group per batch on this trace only. Immediate durability and quick repair
remain enabled. Subsequent read_one changes avoid duplicate key lookup and decoding.
Median paired time ratio 0.480 on repeated unique reads and 0.989 on complete orders
(range 0.913–1.067). A second ten-pair run on the rebuilt final source gave 0.501 and
1.024 respectively. No business speedup established. 484 workspace tests passed.
[Demand changes](../.scratch/2026-12-16-demand/issues.md) tested fixed16, ready
and adaptive policies. All 6,048 outcomes and 18 reopen checks passed, including
nine kills after acknowledgement. Adaptive used 25 groups versus 38 fixed and 24
ready. Paired adaptive/ready median 0.998, no demonstrated advantage over ready.
Keep fixed16 default due to the larger possible unacknowledged suffix. 485 Rust
tests passed. [Resource observations](../.scratch/2026-12-16-resource/issues.md)
separate process CPU, endpoint PSS and file page residency for all three engines.
Singleton Flashdb commit share 84.8%. Kernel write_bytes varied with file size
at fixed payload, so physical write amplification is still unknown. [Direct sync diagnostic](../.scratch/2026-12-16-barriers/issues.md)
on an isolated timed copy put the final two sync calls at median 91.7% of singleton
commit time. File extensions also require a sync. No barriers were removed.

[Cross-session reuse](../.scratch/2026-12-16-reuse/issues.md) changes the RAM comparison.
At 4,096 calls in one session, Work/RAM median cumulative time was 1.033 read-only
and 1.092 with one insert per 64 calls. Across 16 sessions the ratios fell to
0.856 and 0.946 (5/6 below one each), at 1.997× logical file length. Retain both
options. Short sessions with no future reuse favor avoiding online construction.

[Scheduled arrivals](../.scratch/2026-12-16-capacity/issues.md) verified 257,400
orders and 57 reconnect states using the Linux release on shared WSL2. At 400/s,
median of three 3 s Flashdb latency p99s fell from 510 to 18.7 ms by grouping
up to 16 due orders. In one 30 s grouped hold, 14.03% exceeded 10 ms vs SQLite
1.51% and PostgreSQL 0.79%. At 4,800/s all three queued heavily.
[Indexed reads](../.scratch/2026-12-16-indexed/issues.md) verified 5,120 results.
Across fixed and changing customers, 160 reads cost 139–148 ms default, 28–39 ms
RAM only, 1.57–2.05 ms indexed SQLite and 32–35 ms indexed PG (SQL build separate).
Late default calls were faster than PG here. Online construction dominated totals.
These diagnostics do not complete the historical Windows assessment.

[Native packages](../.scratch/2026-12-16-native/issues.md) now build independently.
Use `python scripts/export-native.py` for the current source and
`python scripts/package-native.py` on each x86-64 host for a tested ZIP.
Both Windows GNU and Linux GNU archives passed extracted runs with clean PATH and
closed-instance exchange in both directions. Their 53 inputs match the exported
source. The Linux package needs glibc 2.34+ and libgcc_s.so.1. Windows GNU and Linux GNU each
passed 485 tests from separate clean source checkouts. The original Windows dual-proof gate now runs under optimized
Python too. Two packaging regression tests passed. No upstream publication.
The live workspace includes changes outside the shared index. Source snapshots
capture on-disk native inputs, not every research record or an upstream commit.

### Local delivery review · 2026-12-16

Use the [dashboard](../dashboard.html) for the current downloads. The revised
archive set changes only interface documentation and provenance. The RAM hit
counter reached 38 before persistent serving in a default session. The corrected
packages passed extracted smoke and bidirectional closed-instance reuse.
For durable business writes see the [failure contract](7_INTERFACE.md).
Unknown outcomes need reconciliation. Single writer, no arbitrary SQL, no
power-loss certification, no bounded OS-cache guarantee, no fixed latency
guarantee and no external performance win claimed. The available controls
and measurements support research use. They do not select an optimal policy
for every workload. Historical Windows and inventory gates below retain their
own protocols and remain separate from this delivery.

### Previous Windows host

Native Windows, 32 GiB installed RAM; other projects have resource priority. Rust/Cargo, native
PG 18.6 and isolated Linux-runtime tools are user-local. No WSL, global service, reboot or GPU
change is required. OS-specific costs are observed locally; the Linux guest is runtime and data
compatibility evidence, not a device performance model. Current verification is recorded above.
The completed quiet observer is not a reservation; each measurement acquires fresh host conditions.

## November execution and acceptance checkpoint (historical)

The pre-measurement quiet wait was stopped cleanly with no accepted arms to close a real
whole-intent gap: cancellation must read stored child rows and restore stock in one call.
`read_many` now binds a complete ordered stored set within `max_rows` (1..1000); exceeding
the bound rejects the entire intent, never silently truncates it or selects a fallback.
It shares the private overlay and ordinary read validator/executor, with no uncommitted learning.
The same server-priced schema now has `cancel-priced-order.json`; both pagers pass the focused
10-test stateful suite including rollback, overflow, staged visibility and reopen. The full 426-test native workspace passes with unchanged source/fixtures;
Native/SQLite/PostgreSQL lifecycle parity also passes (`cancel-order-equivalent.json`):
eleven calls, returned business values and complete final state agree. `linux-read-many-runtime.json`
passes 207 selected tests in a real Linux kernel, both static CLI business flows and Windows-layout
reuse/update/reopen/repricing. Static inputs and examples/fixtures remain unchanged.

The pre-default correctness checks are complete. The subsequent resource wait also accepted no
controls or database arms. During that wait, finish the normal storage choice from evidence already
available: ordinary `create` now selects the bounded-cache, page-reusing B-tree; `create-legacy`
retains compatibility/control access and open still detects both formats. This is a resource and
recovery decision, not performance tuning. Two legacy checkpoint-specific tests now request Legacy
explicitly; generic default-call tests continue through the new path. The full Windows workspace and optimized CLI rebuild pass with unchanged sources. An
expanded Linux set including default adaptive reads and normal/legacy CLI delivery smoke remain
pending. Fixed16 and Work remain unchanged until measured policy tradeoffs are available.

Packaging and the clean-PATH delivery smoke for `d6d23be` are now verified independently by the
supervising side: the bundle under `target/delivery/` (windows/linux x86_64 plus zip and
`delivery.json` with `windows_clean_path_smoke=true`) starts from a clean PATH, defaults to the
B-tree, returns the whole-intent total 1095 over three rows and restores 10/20 on cancellation.
This is a delivery-correctness check, not a performance result or a completion claim, so it is not
repeated here. The expanded Linux set (default adaptive reads, normal/legacy CLI delivery smoke)
remains pending and is tracked separately.

The delivered JSONL session entry is now smoked directly against the packaged Windows bundle
(`.scratch/95-windows-calibration/session-delivery-smoke.py`, result under
`session-delivery-smoke-1795052031322633400/result.json`). Each round creates a fresh instance
with `flashdb-db.exe create` from the packaged README, then drives one `flashdb-session.exe`
session with default options and with `--no-adaptation`: seed, priced order (total 1095 over three
rows, one repeated SKU), a two-intent batch whose duplicate `order_no` returns
`constraint_violation` while the sibling insert commits inside the same durability group, an
empty batch rejected in preflight with `requires_reopen:false` and an empty `durable` list after
which the session keeps serving, whole-intent reads of orders/lines/products, inspect,
checkpoint, a cold reopen of the same directory, and cancellation that restores stock to 10/20.
All nine stderr files are empty; both rounds agree. This covers the session surface only; it makes
no performance or power-loss claim, and the session batch arm is not part of the timed pipeline.

The same session surface is now smoked in Linux too, against the packaged
`target/delivery/flashdb-0.1.0-d6d23be0-.../flashdb-linux-x86_64` bundle inside one bounded TCG
guest (`.scratch/95-windows-calibration/linux-delivery-smoke.py`, result under
`linux-delivery-smoke-1795052511426143000/result.json`). A RAM-backed initramfs carries the shipped
`flashdb-db`, `flashdb-session` and `examples/`; each round seeds A=10/B=20, places the priced
order (total 1095 over three lines with one repeated SKU), runs the duplicate-`order_no` batch
whose sibling insert commits, has an empty batch rejected in preflight with `requires_reopen:false`
and an empty `durable` list while the session keeps serving, reads whole intents, inspects,
checkpoints, reopens cold and cancels back to A=10/B=20/C=5. Both the default and the
`--no-adaptation` round pass all 15 frames, `inputs_unchanged` is true and the qemu exit code is 0.
This host needs `noapic` on the guest kernel command line to reach init (without it setup_IO_APIC
panics before init); that is a local TCG boot flag only. It proves the delivered Linux entry points
accept the documented JSONL contract and says nothing about ext4/device durability, power loss or
Linux performance.

A fresh bounded 60-second host observation (`.scratch/95-windows-calibration/current-host-observation.json`,
run through `uv run --with psutil==7.2.2`) was rejected: CPU stayed at 16-23% against the 10%
ceiling, while available memory (~13.0 GiB) and disk (0.2-0.5 MB/s) met their thresholds. Zero of
the twelve consecutive samples qualified, consistent with another project's active work; no
exclusive or long run was started, so the paired-read/ready-business pipeline stays blocked on
host conditions rather than on the code.

After these affected checks and a usable bundle smoke, freeze again and run the supported local
pipeline. It runs `paired-read-assessment.py`, then `ready-business-assessment.py`; it waits for
fresh observed resource conditions and does not control other projects. The independent bounded
quiet observer is only a notifier, not a reservation or automatic benchmark launcher.

The read protocol has eight controls (disabled, RAM, disk, combined Work, disk Cost, combined
Cost, ordinary indexed SQLite and native PG) and prospective paired rate levels/repetitions.
Its eight-arm functional check agrees. The complete-business ready protocol compares fixed16,
adaptive, SQLite explicit ready-batch transactions and PG prepared server functions in a pipeline;
its functional phases and independent final-state oracle agree on all four arms. SQL uses typed
ordinary tables/indexes, SQLite WAL/FULL/default autocheckpoint and PG fsync/synchronous_commit.
Fresh PG clusters share D: with the other arms. Initial no-op controls were host-rejected; no
measured database capacity arm has yet been accepted.

A timing attribution concern was corrected before database measurement: whole-process kernel
CPU was mistakenly attributed to pacing. Closed/paced diagnostics and phase-local process/thread
CPU separated startup/shutdown from the actual service phase. The unnecessary private-timer
experiment was removed. Standard sleep stays; no global timer setting changes. Full lifecycle
observations remain available, while host qualification uses phase-overlapping samples. All
host/latency thresholds stay unchanged. Every unqualified scheduler control is retained and
retried only after another fresh quiet interval within the bounded deadline.

Finish the paired read/net-investment and ready-business assessments; attribute material gaps
before tuning. Then choose the normal pager/grouping/cost defaults using correctness, bounded
operation and measured tradeoffs, run checks affected by those choices, and build the verified
Windows/Linux bundles with `scripts/package-verified.py`. Its clean-PATH smoke checks the
stored-price example; Linux executable permissions and artifact hashes are explicit. Do not
substitute more benchmark infrastructure or unrelated features for this delivery chain. Report
only actual completion or a genuine boundary; do not mark the persistent goal complete for a
checkpoint.

## User realignment (2026-11-12, current conversation)

Read `docs/2_GOAL.md` section **Product intent clarified by the user** before applying the older
milestone order. The user identifies drift from the original useful-database goal: whole-intent
API, learned row/column/table relationships, freely chosen and potentially multiple maintained
physical representations, latency preference for small batches and throughput preference for
large batches, and pay-for-use constraints. Ordinary functionally equivalent PostgreSQL/SQLite
setups are the external comparison, not extreme tuning. The existing parameter/index pilot is
partial mechanism evidence, not delivery of that product.

The user now authorizes native Windows tooling investigation/setup (Rust/Cargo, SQLite,
PostgreSQL), prefers no WSL, and reports 32 GiB installed RAM. This supersedes the earlier
Linux-restoration-only continuation direction for this task. No reboot or GPU work is needed.
Windows calibration and functional validation are useful; results must identify their host and
must not be presented as Linux performance. The old quiet-window trigger and cgroup recipe
remain Linux experiment history, not a Windows execution gate. Next design decision is a
representative whole-request slice and the physical/execution alternatives that can improve it;
the M3--M6 sequence below is historical planning pending that decision, not mandatory next work.

## Historical planning and measurements

Everything below this marker is preserved October–November 12 context, including headings that
say current, blockers or next. It does not override the current goal, verified state and next
acceptance checkpoint above, or the product acceptance in `2_GOAL.md`. Earlier compile-only,
missing-server and fixed-workload boundaries describe their recorded versions.

## Decisions (2026-10-19, delegated author authority)

Historical decisions below are retained with their evidence; the 2026-11-12 user realignment
governs current scope and supersedes the old milestone ordering.

## Historical takeover sequence (2026-11-12)

Owner: the assistant in the current project chat. User authorizes implementation through a useful
result, without recurring approval. Existing training elsewhere has priority: no GPU work,
no interference with its processes, single-job compilation and serialized small correctness
tests. Timing comparisons wait for measured suitable resource conditions, not an assumed end
time inferred from the training log.

| Order | Outcome | Acceptance evidence / next checkpoint |
|---|---|---|
| A | Reliable native development environment | Implemented: persistent user-local Rust/Cargo 1.99.1, native PG 18.6, SQLite, repeatable smoke; no WSL/global service or disposable .tmp dependency |
| B | Correct physical alternatives | Native offset/directory operations preserve WAL append and publication ordering; derived indexes preserve non-unique matches and cannot answer incomplete snapshots; regression cases before further optimization |
| C | Useful whole-intent request slice | Implemented representative slice: typed catalog, general dependent reads, shared-parameter multi-line atomic order, condition fallback, returning DAG and ready batches; three-engine outcomes/state parity. Arbitrary mixed read-to-write/aggregate graphs remain open |
| D | Measured adaptive execution and representation | Small-batch latency and large-batch work/throughput experiments; fixed/simple-rule/adaptive controls; representation maintenance charged, optional constraints do no checking/index maintenance when absent; host calibration and cache conditions disclosed |
| E | Usable delivery | Runnable examples, current README/contracts, crash/reopen and maintenance checks, honest normal-setup external capacity curves; Linux deployment evidence obtained separately from Windows measurements |

Historical M1--M6 below retain their artifacts and conditions. They are not the active sequence.
New code is not verified merely because it is present. The first native full checkpoint passed
350 tests. General read/write, batch/fault and initial adaptive tests subsequently passed focused
checks; the expanded full checkpoint is `.scratch/94-native-platform/workspace-verified.out`.
The persistent-session process check includes repeated learning, 40 ready requests, the directory
lease, and kill-after-acknowledgement/reopen. D is in progress: the general RAM representation uses
a simple observed-work admission rule, not a completed cost learner, and no comparison against
SQLite or PostgreSQL is claimed. One narrower reading now exists and is bounded in
`docs/7_INTERFACE.md`: on a repeated identical read in steady state, the learned arm answered in
3.13x less client wall-clock time than its own unlearned scan arm (3.12x per-round median) on
5,000 rows, with the build cost and the measured scope stated beside it. Still unmeasured: any
comparison against SQLite or PostgreSQL, concurrency, and sustained mixed read/write load.

The author delegated every open decision before leaving. Recorded here so no later session reopens
them without new evidence:

1. **The external bar replaces T6.** "Win" is the `2_GOAL.md` §0 ladder: efficiency no worse with
   one strict gain, then sustained level at least the best baseline's, then tail latency reported. The
   3x ratio is withdrawn as structurally unpassable. `.scratch/STATUS.md` §5(b) is thereby closed;
   the learner's 15% / 5% / 10-seed thresholds stand for T1-T4 exactly as pre-registered.
2. **§7.1 is closed.** Schedule-lag p99 <= 10 ms is the throughput-feasibility rule; the service
   ceiling is reported, not used as a veto, and counts against the ladder only when a baseline holds
   the same level without breaching.
3. **M2 structural proposal accepted.** No general L2 co-location in v0. The narrow `star_fanout`
   case stays a conditional future item, reopened only if a real star-schema workload makes it worth
   the engine contract change. The three missing engine capabilities are therefore **not** planned.
4. **The baseline setup is un-handicapped.** sqlite keeps its default WAL autocheckpoint; postgres is
   tuned as a competent operator would tune it inside the same memory budget; both are driven
   open-loop. Any arm that fails this is invalid and is re-run, not reported.

## Non-goals for v0 (explicit)

- Multi-node operation, online SQL, the full 128 GiB / 8 GiB regime, and tuning any baseline into a
  race.
- General L2 co-location (decision 3); a claim about it before it is measured on a real run.
- Treating the simulator's verdict as evidence before the <=25% p90 per-region calibration gate.
- Any performance claim from an arm that fails the fair-setup rules in `2_GOAL.md` §0.

# CONFIRMED

## Decisions (2026-10-21, the node that now owns this roadmap)

Taken by the layer above and relayed as a contract answer; recorded here because they change what this
roadmap's own text means.

5. **M3's clause (c) is the roadmap's definition, not the workplan's paraphrase.** (c) is
   `cargo test --workspace` green with the pinned mirror flags and a policy-off run unchanged, which is
   locally decidable. The efficiency KPI comparison against sqlite and postgres is **M5's** work, and
   `docs/0_ROADMAP.md` §M3 status carried a stale restatement of it. Recorded as assumed by the
   layer above; reversing it would move M3 from "awaiting a quiet box" to "needs postgres too", which
   this roadmap's own text does not support.
6. **The claim splits: mechanism now, throughput in a window.** "Is the defect fixed" is work done
   per request — counted from the engine's own counters, invariant under foreign load, and measured at
   ticket 84. "Does it now beat sqlite and postgres at 200 rps" is a rate and needs a quiet box; the
   window is granted on a trigger in decision 7, which replaces this decision's "deferred" with
   `unmeasured`. No throughput number is claimed until a block runs, and the comparison may not be
   taken early under load — the twelve invalid `.scratch/83-index-probe/runs/` probe files are the
   measured cost of doing that.

7. **The quiet window is granted on a trigger, and (b) may not be deferred a third time.** The layer
   above granted one exclusive window in root's contract (`e5fb0e1:inbox/2026-10-21-next-contract.md`,
   deleted after landing): the trigger is `uptime` reading loadavg under 2 for one minute with no other
   agent writing in this tree, and the reading the block started at is recorded in the log. The pair
   lives in `.scratch/89-m3b-paired-200/`. What the grant changes: clause (b) is `unmeasured` until a
   block runs — not "deferred", which names a state where nobody is expected to measure it — and its
   instrument (the paired block, the regeneration chain, the trigger) is written where the clause is.
   Everything else in the tree runs under load and does not wait for the window.

8. **The postgres leg runs from a container, and every result names the version it measured.**
   Root's answer of 2026-10-23 (`mail/2026-10-23-answer-postgres-present.md`) reads this box as
   carrying **postgres 16.15 (Debian 16.15-1.pgdg13+2)** in container `jolly_lamarr` on 5432 and no
   18.x, and forbids installing a system package. The M5 arm therefore comes from a docker image
   (`docker pull postgres:18` for the major version ticket 82 measured; a second container on 5433
   with the M1 record's settings block, read back from the running server), and
   `.scratch/90-m5-postgres-env/postgres-server.sh` is the one command that starts and checks it.
   No document inherits the 18.6 conclusion for a server of another version, and an environment
   fact is written with the moment it was read and the method that read it.

# INFERRED

## Historical host and continuation (2026-11-12)

Current native continuation (20:40 checkpoint): Rust/Cargo 1.99.1 and native PostgreSQL 18.6
are restored to persistent `%LOCALAPPDATA%/flashdb/tools`; the earlier .tmp tool files had
disappeared between chat turns and must not be a dependency. `scripts/windows-dev-env.ps1`
selects the persistent toolchain and defaults to one build job. No WSL, reboot, GPU task or
Windows service was used. Latest full native checkpoint: 376 passed / 0 failed, single test thread,
with the 66 relevant source files unchanged throughout;
four SQLite comparator cases passed. A shared request/corpus returned equal Flashdb/SQLite/PG
results, including native publication/reopen and the file-based query CLI. PG stopped afterward.
Evidence: `.scratch/94-native-platform/{workspace-verified-summary.json,workspace-verified.out,read-parity.json}`.
These are correctness results under concurrent training, not external capacity evidence.

General reads, typed atomic programs, condition-only fallback and poststate returning are
executable through `Database`, `flashdb-db` and the persistent `flashdb-session` JSONL shell.
Ordinary candidate-key planning stays active with adaptation off. The new bounded general
secondary representation collects complete keys during an existing scan after repeated selective
access, maintains successful mutations, and drops whole representations on budget pressure.
It is a deterministic admission-rule baseline; general column/covering/disk layouts and learned
arrival scheduling remain unimplemented. The movement index preserves non-unique matches and falls back
when its coverage is not current; its changed in-memory representation needs new footprint
measurement. The expanded full suite and file-backed SQLite/PG batch parity are the current
verification checkpoint. Next useful work is the costed adaptation/maintenance chain in D/E,
including fixed/simple/adaptive controls and a competent whole-intent performance driver;
the functional SQL staging comparator is not that performance driver. No quiet/exclusive-resource
requirement blocks ordinary correctness work. Do not turn the training end-time estimate into
evidence of a quiet host. A Windows working-set cap does not cap the system file cache.

Sustained-ingest review added foreground checkpoint/WAL retirement before standalone writes and
ready groups at a default 64 MiB retained-WAL trigger. The source-bound focused suite passed
196 tests, including pre-write maintenance failure, prior-ack preservation, orphan-name avoidance
and reopen. Publication/rotation counters are exposed. This bounds accumulated ingest with group
overshoot, not total RSS; background compaction/orphan cleanup and recovery-time bounds remain.
The source-bound expanded full verification passed 376 tests / 0 failures after that code change; the previous
source-changed run is retained as workspace-before-maintenance.out and is not the current green
checkpoint. Linux all-target compile-only passed before this addition; the latest library
compile-only refresh also passed. No Linux runtime/throughput or physical power-loss claim is made.

The lower-level Python SQLite arm and m1-baseline-run.sh now both default to ordinary 1000-page
WAL autocheckpointing; zero requires an explicit historical override. Old records keep their
original settings. A host-speed-sensitive old pacer unit test now uses synchronization events
to verify dispatch progresses while a commit is blocked; actual benchmark scoring is unchanged.

Current Python suite: 225 passed / one Linux-only probe skipped. The complete executable chain
passed through the shared native PG lifecycle helper: six atomic cases including a 20-request
ready batch, the persistent 40-request/three-group session and acknowledged-process-kill/reopen,
and the dependent read graph. SQLite was observed at WAL/FULL/1000; PG 18.6 at fsync/on and
synchronous_commit/on. All owned PG processes stopped. functional-verified.json is the evidence
index; check-executables.py reproduces the chain. No external capacity winner is declared.

Next implementation checkpoint is the bounded general disk/covering representation and its
maintenance/reopen proof, not tuning RAM admission thresholds. The specialized disk index still
sorts base+delta in RAM; reuse its tile/key/coverage pieces, not that unbounded merge mechanism.
Fixed/simple/adaptive net-cost controls, equal-queue whole-intent performance driving, automatic
compaction/recovery bounds and general arrival scheduling remain open. Full product acceptance
in 2_GOAL.md is not complete. Only the bounded host-calibration worker below remains active from
this checkpoint; no autonomous coding service is implied after the current chat turn ends.

The bounded native host calibration worker is actually running (ticket 95), waiting for observed
CPU/memory/disk quiet conditions, not monitoring or controlling the training job. Its API/data
verification passed with timing deliberately disabled. It waits at most eight hours from launch,
then either produces host-probe.json or a clear failed/invalidated status. Live state/owner identity
is `.scratch/95-windows-calibration/status.json` / worker-launch.json; verify process ownership from
that command/source before any intervention, rather than trusting a reused PID. Busy samples near
50--60% CPU, 7--8 GiB available and tens/hundreds of MB/s disk traffic did not pass the gate.

### Earlier morning continuation — historical below

The following environment and ownership observations were made before the current conversation's
native Windows authorization and implementation. They do not supersede the current state above.

Resource constraint (user direction relayed by root at 09:33, superseding earlier permission):
all local GPU training, inference, benchmarks and validation are paused until explicit user
reauthorization. No GPU tasks, PIDs, reservations or automatic retries belong to flashdb;
CPU-only harness/storage work continues, with no large-training CPU substitute. This remains
in force after restart; do not operate sys_gal or unrelated processes.

Goal remains the author-decided external win in `2_GOAL.md` section 0, plus the
pre-registered learner claims; restoring tests alone is not a substitute for the storage workload.
The October Linux measurements below remain historical evidence, not this host's state.

Observed on the current Windows checkout: Python 3.14 and uv run; cargo/rustc, a C compiler,
postgres and Docker were not found on PATH; WSL has no installed distribution. Root further
verified WSL and VirtualMachinePlatform are disabled and owns shared Linux restoration, including
any reboot decision. No distribution, global toolchain or system feature was installed here.
The engine directly uses Unix FileExt in manifest/tile/WAL code, and the fair experiment relies on
Linux /proc and systemd memory scopes: a Windows port is not the shortest trustworthy comparison.
The old quiet-window and container statements below do not describe the migrated host.
Root reports a minimal QEMU TCG Alpine prototype with proc/cgroup/unshare exercised, but no
Python/Rust/Docker/project entry yet (09:38). If exposed later, this can support correctness
preflight only: emulated storage/CPU results cannot establish original-machine fair I/O or
throughput. No engine migration is planned to accommodate the prototype.

Completed CPU-only continuation package: the harness worker repaired missing-counter KPI
accounting through the raw normalizer; absent instruments now produce unknown totals/ratios,
not a false zero-I/O advantage. Manager independently ran the full Python suite: 221 passed,
1 skipped (Linux ps probe), exit 0 on Python 3.15.2; evidence in
`.scratch/92-takeover/manager-harness-final.log` and `harness-report.md` beside it.
Historical normalized records retain their existing sums, but their old raw missingness is not
recoverable from zero-filled fields. No new performance result or external win is claimed.
The project manager owns paired-evidence validation and the Linux experiment recipe.
Open defect found by root review: unavailable/nonzero ps scans currently become an empty
concurrent-work list and the machine-state CLI permits continuation; failure injection confirms
this is a real gating path, not just a display issue. Production remains unchanged while root
reviews the proposed explicit-status/fail-closed repair. Evidence:
`.scratch/92-takeover/audit_process_instrument_failure.py` and the linked issues record. The paired scorer
now refuses INVALID-marked arms, missing/nonfinite/non-quiet start load, wrong offered rung, and
campaigns other than five pairs before declaring a result. The shell also refuses partial/mixed campaigns and invalidates failed-driver output; eight
focused scorer/shell regressions passed (including actual guards in Git Bash).
This improves evidence safety and makes no throughput claim. Evidence and reproduction:
`.scratch/92-takeover/`; next real load action is the existing five-pair M3 run after a fresh Linux
preflight, then a same-corpus three-engine M5 comparison, never an inherited October container.


The plan is milestone-based, not feature-based: each milestone is an ordered user gate that delivers
a vertical slice with a decidable done-criterion. The product bar and the KPI ladder are owned by
`2_GOAL.md` §0; the measurement method and the gap-attribution protocol by `9_IMPLEMENTATION.md`; the
pre-registered falsification contract (`.scratch/15-objective-v0/pre-registration.md`) is the fixed
acceptance contract for the *learner* claim (T1-T4) only. No pre-registered learner threshold is
changed here.

## Goal and done-criterion

- Goal: prove or reject that a per-region layout policy chosen by observing data and access patterns
  sustains a higher offered load than a fixed declared policy, without losing on a no-locality
  workload, without buying the win with unbounded reorganisation and with drift recovery — **and**
  that the engine as a whole wins the external comparison, in the ladder's order (`2_GOAL.md` §0).
- Done: the external comparison resolves to **win** under `2_GOAL.md` §0 on one reasonably
  specified machine, the learner verdicts T1-T4 are evaluated on a >=10x instance with the
  pre-registered aggregation over 10 seeds, both are independently reviewed, and the result is
  published. A rejected thesis, or an attributed architecture gap with a published negative result,
  is a valid outcome.

## Where we are (measured)

- **External (M1, ticket 82):** T5 PASS (deficit 1.001), T7 PASS, **T6 measured and withdrawn** as
  structurally unpassable. At 200 rps flashdb-declared sustained 3/5 blocks while sqlite and postgres
  (**18.6, Ubuntu 18.6-3build2**) each sustained 5/5 (highest-level ratio 0.5x); the postgres version
  is the one that arm read from its running server, and a claim from another version names it. The
  external-superiority claim is **not supported at this revision**, and the cause is now diagnosed
  (ticket 83): the derived `order_no` index is built from tiles only and was empty on this workload,
  so every scan request paid a 5.6 MB full scan.
  That defect is fixed and the fix is **measured, not argued** (ticket 84): on a rebuilt instance of
  this record's shape the index holds 2,785 entries for 2,785 rows against 0 before the fix, 0 of 188
  scan requests enter the merged scan, and read bytes per request fall 42,240 → 13,466 against the
  predicted 43,298 → 13,460. **The 200 rps comparison itself is `unmeasured`** (decision 7): the window
  is granted on a trigger (loadavg under 2 for one minute, no other agent writing in this tree) and no
  paired block has run, so no throughput number is claimed anywhere; the arms and the chain that
  regenerates what they need are `.scratch/89-m3b-paired-200/`.
- **Learner (pilot-grade, 3 seeds + 1 repeat, 12.25x):** T1 supported (+41.3% to +50.7%, median
  +47.6%, vs a ~4.0% noise band); T2 supported (reorg median 0.933x, 0 index builds on the 0-scan
  region); T3 supported (median 0.767x, max 0.941x); T4 evaluable, **not supported** (a real ~8-9%
  write-spike capacity drop, neither arm recovers). Not the pre-registered 10-seed matrix.
- **Device-bound residual:** rung 50 is not lag-sustained for any arm; the shared device's own fsync
  tail (77-166 ms) sits above the 10 ms lag ceiling with no build concurrent. Attribution to the
  device is recorded, not inferred.
- **Footprint:** postgres 16.40x by data directory (inside the regime), sqlite 4.04x (below the 10x
  floor, so its 5/5 is a reading at a smaller physical size). Both figures are against **postgres
  18.6 (Ubuntu 18.6-3build2)**, ticket 82; a run against another version re-takes them.
- **M2 (join-heavy descriptors):** delivered and merged; its gate is UNMET (2/4) because the >=10x
  and learned-vs-declared join measurements need three engine capabilities that do not exist
  (multi-row `$block.field` binding, a validator wider than `cust -> take`, aggregate-to-write).

## Milestones

| # | Milestone (user gate) | Deliverable / vertical slice | Acceptance (decidable) | Depends |
|---|---|---|---|---|
| M1 | External baseline scoreboard (T5-T7) | One request-level harness driving flashdb (declared + learned), sqlite and postgres on the same frozen trace at matched durability in the same memory-capped regime | **DONE (ticket 82)**: T5 PASS, T7 PASS, T6 measured and withdrawn; two fairness defects removed and measured | none |
| M2 | Motivating join-heavy workload and layout-space decision | The four join-heavy shapes in the generator, frozen and hashed; a headroom measurement at >=10x; a go/no-go on L2 co-location | **DELIVERED, gate UNMET (2/4)**, proposal accepted — no general L2 (decision 3) | none |
| M3 | Access-path parity (**reached** on (a) and (c); (b) unmeasured, window granted on a trigger — decision 7) | The derived `order_no` index and the startup scan warm built from the merged memtable+tile view; a quiet-box paired 200 rps comparison of declared vs indexed | (a) an index built over a memtable-only region has one entry per row and `coverage_csn` = max covered csn; an empty build while `scan_primary` yields rows is a hard error naming both counts, bound by a test; the same for `startup_warm scan_entries` — **met**: the entries half is measured at scale (ticket 84: 2,785 entries for 2,785 rows, 0 of 188 scans entering the merged scan, `engine/tests/index_defect_mechanism.rs`), the `coverage_csn` half is bound by `engine/tests/order_no_index.rs:171` (a memtable-only region, handles committed out of order, covered csn 3 = the maximum over the rows, which "the last row's csn" would fail) and by `:221` (the maximum over *live* versions, not the tombstone's), and the startup-warm half by `readahead::tests::warm_startup_counts_rows_that_live_only_in_the_memtable` (`engine/src/readahead.rs:583`: 2 scan entries for a region with no tile at all) — all three green in the pinned run at `f38ec63` (`.scratch/88-m3-notes/logs/workspace-head.out`); (b) at 200 rps the indexed arm sustains at least as many paired blocks as declared, or every remaining breach is attributed to a named phase with evidence — **unmeasured** (decision 7): no decidable pair has run, so the clause is neither met nor falsified; the window is granted on a trigger and the instrument is `.scratch/89-m3b-paired-200/` (two arms on the same frozen trace, the chain that regenerates what they need, a loadavg gate that refuses an arm above it, and a digest-verified restore per arm); the gate polled 191 times over 16 minutes on 2026-10-21 and **not one reading was under 2.0** (min 4.92, max 20.59; `logs/paired-200-gate.out`, summary `logs/window-observation.out`), and on 2026-10-27 it held for one minute (0.87, opened 15:30:03) so the first pair ran inside it (0.88 / 1.63), after which the box carried 2.15-6.75 and the remaining nine blocks were refused by the AGENTS.md per-arm rule and marked `# INVALID - do not cite:` in `runs/invalid-2026-10-27/`; the script now re-checks the gate before every arm and moves a lost run's blocks out of the scorer's glob. No throughput number is claimed anywhere, and the invalid blocks' declared 11-13 vs indexed 2-5 lag-rejected windows per 20 is recorded as a hint, not evidence; (c) `cargo test --workspace` green with the pinned mirror flags and a policy-off run unchanged — **met**: exit 0 with **340 passed / 0 failed**, rerun after the answers comparison was widened — `.scratch/88-m3-notes/logs/workspace-head.out` at `f38ec63` (loadavg 13.20 at start) and `logs/workspace-after-rowbytes.out` at `1870e77` are both 340/0; the earlier log at `ba248dd` is `.scratch/85-m3-clause-c/workspace-pinned.out`; every log carries its own loadavg on line 1 — 13.20 / 8.24 / 23.35 at start for the three, `head -1 .scratch/88-m3-notes/logs/*.out .scratch/85-m3-clause-c/workspace-pinned.out` — and no reading here is timing-derived. The no-index arm returns the same 188 answers byte for byte — status and serialized row, not a row count — as the indexed arm (`before_answers == after_answers` in `engine/tests/index_defect_mechanism.rs`; `.scratch/88-m3-notes/logs/index-defect-mechanism-rowbytes.out`). The policy-off reading is one in-process arm through `execute_request`, not a run through the driver's policy gate | M1 |
| M4 | Gap attribution and the theoretical floor (**DONE** — accepted as met by the layer above, 2026-10-21; `docs/6_ARCHITECTURE.md`) | The forensic report required by `2_GOAL.md` §0 and `9_IMPLEMENTATION.md` §Gap attribution: per-phase ledger for the M1 and M3 records, each phase compared with its theoretical floor, each gap classified (a) not learned enough / (b) defect / (c) architecture, plus the byte-level format forensics (on-disk and in-memory bytes per row) | every losing phase has a classification with its evidence and revision; the ranked fix list names each fix's predicted effect on the KPI ladder and its instrument; unclassifiable phases are recorded as unmeasured | M3 |
| M5 | Fair external re-run under the KPI ladder | The three-arm comparison re-run on a quiet box with the efficiency instruments wired: write amplification, bytes read/request, CPU µs/request, resident bytes/data byte, recovery seconds, next to the sustained level and the tail | the comparison resolves to win / not-worse / loss per `2_GOAL.md` §0 with every number conditioned; any remaining loss carries its M4 classification | M3, M4 |
| M6 | Pre-registered 10-seed verdict and publication | T1-T4 re-run at 10 independent seeds on the >=10x instance; the integrated, independently reviewed evidence package; README and docs reflect the present; the verdict published | 10 seeds, median and IQR, thresholds exactly as pre-registered; every acceptance criterion either passes or is disclosed unverified; an outsider can read the result from the artefacts | M5 |

Milestones are ordered by dependency, not by appeal. M3 -> M4 -> M5 is one chain: the access path
must be correct before a gap is attributable, and the gap must be attributed before anything is
tuned or re-measured.

## Current milestone

**M3 — access-path parity** (ticket 83): reached on (a) and (c), **unmeasured** on (b) — the quiet
window is granted on a trigger (decision 7) and `.scratch/89-m3b-paired-200/` is its instrument; the
trigger has opened twice and the gate has refused both runs (2026-10-21: never under 2.0 in 191 readings;
2026-10-27: one quiet minute, first pair inside it, then 2.15-6.75 and the rest refused and marked), so
both readings are accepted by the layer above (2026-10-21), and WP-4's review of
the evidence (PASS with notes) landed its three text notes at `31c85c6` with the runs that back them in
`.scratch/88-m3-notes/`. `docs/0_ROADMAP.md` §M3 status carries the clause-by-clause state and the
reopening condition. **M4** is met at `docs/6_ARCHITECTURE.md` — one reading, the ~573 ms group, is
recorded **unmeasured** with its instrument named, and that instrument needs the same quiet box. So
**the next milestone is M5**, and it is held, not idle: it needs a quiet window (person), and the
postgres leg's server is no longer the blocker it was — this box carries 16.15 in container
`jolly_lamarr` (read 2026-10-23, method in `.scratch/90-m5-postgres-env/issues.md`), the M5 server
starts and checks on 5433 with the M1 record's settings, and `scripts/m1-baseline-run.sh` now runs
the **postgres arm through that checked container**: the version is read back from the running server
and carried in the record (`16.15 (Debian 16.15-1.pgdg13+2)`, arm log
`.scratch/90-m5-postgres-env/logs/arm-16.15-chain-203101.out`), a setting or a required version that
differs stops the arm, and the data directory is restored under a stopped container. That run was
under loadavg 3.77, so it is a chain check and no rate is claimed; one further block, taken inside
the quiet trigger at 20:34 (1-minute loadavg 0.92), measured the arm at **200 rps: 199.87 achieved,
21 windows, 0 rejected, service p99 41,652 µs, serving peak 39.5 MiB**, with the version 16.15
stated — not the three-arm comparison and not comparable to ticket 82's 200k/2.65M rung. An 18.x
arm follows only if the image pull lands (`pull-postgres18.sh`), and then it names the 18.x it reads. Nothing in this tree can
produce the quiet window. What
the project does while it is held is the box-free work on M4's own ranked fix list, because that can be
done under load and it re-ranks what M5's re-run has to measure: the record-side re-scoring of the M1
blocks under the decided lag rule is **done** (WP-12: 0 of 45 rows move, so the headline is
rule-invariant), the barrier-path reading is **in flight** as WP-6's code half (a WAL-preallocation
switch, off by default, built and unit-tested; its timing verdict waits for the same quiet box), and what
is left after those is fix #4's per-group phase timer, which is the instrument the ~573 ms group has no
substitute for. Work packages, owners, acceptance and budgets are in
`docs/0_ROADMAP.md`; the open-item inventory with leverage ranking is `docs/9_IMPLEMENTATION.md`.

Owner: the main agent. Status is a field of each work package, rewritten in place. The product bar is
`2_GOAL.md` §0; the method and gap-attribution protocol are `9_IMPLEMENTATION.md`; milestone order is
`0_ROADMAP.md`; the item inventory with leverage ranking is `9_IMPLEMENTATION.md`.

## M3 — access-path parity (current)

Budget: 8 writer dispatches, 2 review cycles per package, 3 no-progress attempts per package, fresh
context for every child. One writer per worktree or file area; the main agent integrates.

| id | status | owner | scope (exact files) | acceptance and proof | depends |
|---|---|---|---|---|---|
| WP-1 | **integrated `8640a80`; review found D1-D8; superseded by WP-1b on the blocked items** | worker (fresh) | `engine/src/index.rs`, `engine/src/engine.rs` (merged primary scan with csn), `engine/src/readahead.rs` (startup warm source), `engine/src/bin/flashdb-load.rs` (eager build call site) + their tests | the index is built from the **merged** memtable+tile view: a region whose rows are all in the memtable yields one entry per row and `coverage_csn` = max covered csn, bound by a test; an empty build while the merged scan yields rows is a hard `io::Error` naming both counts; `startup_warm scan_entries` is non-zero for a memtable-only region; `cargo --config 'source.crates-io.replace-with="aliyun"' --config 'source.aliyun.registry="sparse+https://mirrors.aliyun.com/crates.io-index/"' test --workspace --offline` green; policy-off path unchanged | none |
| WP-2 | **unmeasured, instrument armed and hardened** — the window is granted on a trigger (`0_ROADMAP.md` decision 7); 2026-10-27 the trigger held for one minute, the first pair ran inside it, the box then carried 2.15-6.75 and the remaining nine blocks were refused and marked invalid; the arms and the regeneration chain are `.scratch/89-m3b-paired-200/`, which now re-checks the gate before every arm and moves a lost run's blocks out of the scorer's glob | writer (fresh) | measurement only: `scripts/` + `.scratch/83-index-probe/` (no engine edits) | quiet box (loadavg < 2 sustained before each arm run), 5 paired 200 rps blocks with arm rotation, snapshot restore verified, stderr kept; reports paired per-block sustainment declared vs indexed plus `lag_breach_attribution` for every rejected window; verdict "indexed sustains >= declared" or the named phase still responsible | WP-10 |
| WP-3 | **integrated `4916fb7`, harness 210 tests green** | worker (fresh) | `harness/flashdb_harness/baseline_0b.py` (+ its tests) | the run record carries the KPI-ladder instruments: bytes written/ingested, bytes read/request, CPU µs/request, resident bytes/data byte, recovery seconds — each with the command that read it; recomputing the M1 records yields a table whose throughput and latency columns reproduce ticket 82's report within its stated error band | none |
| WP-6 | **held on its measurement half, code half in flight** — dispatched 2026-10-22 to a fresh worker in a worktree (`wp6-wal-prealloc-code-half`): the preallocation switch, default off, with extent-level and recovery tests; its verdict may not be claimed until the paired block runs, so it lands as *built and unit-tested, unmeasured* | worker (fresh) | `engine/src/wal.rs`, the `Wal` construction call site in `engine/src/engine.rs`, the flag in `engine/src/bin/flashdb-load.rs` + one 200 rps paired block in `.scratch/83-index-probe/` | preallocating the WAL segment is tested as the mechanism behind the +1,432 us barrier gap vs postgres (`docs/6_ARCHITECTURE.md` §5.1 mechanism 1, ranked fix #2): the block reports service p50/p99 with and without preallocation, and if the gap does not close the sync-count-per-commit measurement is taken instead; verdict names the mechanism or records it unconfirmed. **Box-free half**: the switch off by default leaves `file_len == valid_len` and every pre-existing WAL test unchanged; on, the file is really allocated (`metadata().blocks()*512 >= chunk*3/4`, not a sparse hole), fills in chunks, and `open_or_recover` replays exactly the appended payloads and truncates the zero tail | WP-3, quiet box |
| WP-1b | **integrated `f1f9912`, 316 green; re-review PASS with notes** | worker (fresh) | same five files as WP-1 | the loud error is reachable in production: an empty build is refused when a signal derived from a *different* structure (`active_tile_regions` / `serving_memtable_entries`) says the region holds rows, naming visited rows, entries and the signal, bound by a test whose scan yields nothing while the engine holds rows; the tautological `debug_assert_eq!` is gone; the boundary-time scan is timed on the window record as `index_scan_us` and a failed scan is one-shot; metrics rotate after the eager build and warm so window 0's region telemetry is clean; the memory docstring matches the caller's copy; a tombstone + re-versioned handle test binds one-entry-per-live-row and `.max()` csn; counts move from 311 by exactly the new tests | WP-1, review |
| WP-8 | **integrated `cf6bf9a`, 327 green; review OK-with-notes** (carried the four WP-1c items) | worker (fresh) |
| WP-9 | **integrated `79f5a5f`, 335 green; review OK with notes** | worker (fresh) | base+delta incremental index instead of a whole-index rewrite, the read path probing delta then base, an amortised merge, and the WP-8 review's P2s (end-of-run drain, startup refusal fallback, honest byte accounting, single-flight slot in the type, true docstrings, a bound that survives region growth). Acceptance includes a scripted test that total index bytes written stay <= ~2x the rows' own bytes, replacing any benchmark claim. **Measured**: 4,200 rows / 579,600 B of documents -> 292,133 B of index (0.504x row bytes), >= 13.6x less than the per-boundary whole rebuild | WP-8 | `engine/src/bin/flashdb-load.rs`, `engine/src/index.rs`, `engine/src/readahead.rs` | after a memtable publish the adopted index is rebuilt off-path (or marked stale and rebuilt at the next boundary), so a region that was empty at build time is not served by the full scan for the whole run with no log line; the tile half of the scan runs on the builder thread, not the driver, with the memtable rows snapshotted inline under a stated byte bound; acceptance: a run whose region grows after the build ends with a covering index, and no inline scan exceeds the bound | WP-1b |
| WP-10 | **integrated `a01cb15`, 339 green** | worker (fresh) | the WP-9 review notes: the adopt-refusal latch race (a policy toggle while a delta is in flight latches a transient error permanently), a negative test for the mismatched base coverage, an absolute delta entry cap (`INDEX_DELTA_MAX_ENTRIES = 200_000`) beside the ratio so the RAM bound does not grow with the base, charging the tile half of a delta build against the inline bound, and recording that a repeated `order_no` collapses in the delta (hint quality, not correctness) | WP-9 |
| WP-7 | **integrated `e5a3020`** | worker (fresh) | `README.md`, `docs/8_DETAIL.md`, `docs/9_IMPLEMENTATION.md` | every current-state sentence resolves to a code path or a record path; no false absence and no false capability; every printed command ran; README states the negative external result, the licence and where to report a problem; `docs/9_IMPLEMENTATION.md` becomes the current reconciliation record (closes PLAN-readme-stale, PLAN-engine-doc-stale, PLAN-evidence-reconciliation) | none |
| WP-11 | **integrated** — the deferral wording and the (c) definition, with (c)'s evidence; pointer: `git log -1 -- README.md` and `.scratch/85-m3-clause-c/workspace-pinned.out` | the node that owns this roadmap (not dispatched: the fixed cost of a contract is large against the work) | `README.md`, `0_ROADMAP.md`, this file, `evidence.md`, `AGENTS.md` | the 200 rps comparison reads **deferred, not pending** wherever the external claim is stated (README, the M3 row, §M3 status, `evidence.md`), and (c) is evidenced by a pinned-flag `cargo test --workspace` run whose log is committed with its loadavg; the deferral wording is superseded by `0_ROADMAP.md` decision 7, which reads **unmeasured** with its instrument named | none |
| WP-4 | **PASS with notes** — review of M3's evidence (`.scratch/84-index-defect-mechanism/`, `engine/tests/index_defect_mechanism.rs`) at `1f31c44`; report `.scratch/86-index-mechanism-review/issues.md`. All three figures re-derived exactly; the pre-fix log fails at the entries assertion, not an unrelated one. Its three text notes are landed in `0_ROADMAP.md` (M3 row) and in §M3 status below: the answers comparison was `status:rows` and is now row bytes too (`.scratch/88-m3-notes/`), (a)'s `coverage_csn` and startup-warm halves are cited to the tests that carry them, and the policy-off arm is restated as one in-process arm, not a run through the driver's policy gate | reviewer (fresh) | read-only review of WP-1..WP-3 at the integrated revision | package verdicts with defect evidence (location, criterion, reproduction); no commit | WP-1..WP-3 |

**WP-1b re-review (PASS with notes, folded into WP-8).** P1: the memtable arm of the witness counts the whole memtable, so a restored target with a non-empty memtable and no live `StockMovement` row aborted the eager build at startup (`?` on the build) rather than falling back — the "over-report is harmless" acceptance I recorded was wrong. Fixed in WP-8 (`cf6bf9a`): the memtable arm counts the region's live rows from the memtable prefix. P2a: the Global-mode limit is misdescribed (`active_tile_regions()` reports the first key's region, so the witness can be wrong in either direction). P2b: a refused build re-scans at every boundary because the latch is only set on snapshot failure. P2c: no negative control for a legitimately empty region.

**WP-1b stated limit (recorded at integration, `f1f9912`).** The `RegionRows` witness derives "the region holds rows" from a tile that names the region or from a non-empty serving memtable. Under `RegionMode::Global` a tile does not name one region, so tile-resident rows are invisible to the witness and it under-reports; the merged scan keeps reads correct, and the guard simply cannot fire there. The memtable arm can over-report ("some rows are live"), which is safe for its purpose (it can only turn a would-be-silent empty build into an error) but would refuse a build on a region with no rows while another region sits in the memtable — accepted, because that state is served by the full scan either way and the refusal names both counts.

**WP-1 known risk (recorded at integration, `8640a80`).** The async build now snapshots the merged rows into a `Vec` on the driver thread at a window boundary (`movement_rows`), because the memtable is not shareable with the builder thread. For a memtable-only region that is bounded RAM work, but for a tiled 624 KiB region it streams from device on the pacer — the same stall class M3 exists to remove. Follow-up if the review confirms the exposure: keep the tile scan on the worker and snapshot only the memtable rows inline (the hybrid), with a bound on the inline bytes.

Stop conditions: a package that cannot meet acceptance reports incomplete with the exact blocker
rather than widening scope; WP-2 never runs while the box carries foreign load and queues with an
explicit resume trigger instead of reporting a contended result as a verdict.

## M5 — fair external re-run (server leg advanced; the run waits on the quiet window)

| id | status | owner | scope (exact files) | acceptance and proof | depends |
|---|---|---|---|---|---|
| WP-13 | **the postgres arm runs through the checked container at 16.15; the refusal is in the chain** — `postgres-server.sh check` read back `PostgreSQL 16.15 (Debian 16.15-1.pgdg13+2)` and the M1 record's settings block (shared_buffers 16MB, max_connections 32, work_mem 4MB, maintenance_work_mem 16MB, fsync on, synchronous_commit on, wal_level minimal, max_wal_senders 0) from the running container at 128 MiB; `smoke-migration.sh` built the harness's postgres instance (database `m1-controlled`, 200 customers, 2,000 stocks, 8,150,039 B) and read the counts back from the server. `scripts/m1-baseline-run.sh`'s postgres branch now starts/stops that container, refuses a setting or a `M5_PG_REQUIRE` version that differs, refuses a cap other than `--cap-mib`, removes the container before a restore writes the data directory, and writes `server_version` read back from the server into `postgres-server.jsonl`; the arm ran end to end through the chain at 16.15 (`.scratch/90-m5-postgres-env/logs/arm-16.15-chain-203101.out`, loadavg 3.77 at start — a chain check, not a rate), and one block inside the quiet trigger (1-minute loadavg 1.84 → 0.92 → 0.95, 20:32:35-20:34:57) measured it at **200 rps: achieved 199.87, 21 windows, 0 rejected, service p99 41,652 µs, lag p99 4 µs, serving peak 39.5 MiB, oracle PASS** (`.scratch/90-m5-postgres-env/logs/arm-16.15-200rps-quiet-203431.out`); not the three-arm comparison, and not comparable to ticket 82's 200k-customer / 2.65M-SKU rung. `psycopg[binary]==3.3.6` resolves offline (re-read 2026-10-23T20:30). Open: the 18.x arm (pull in flight) and the three-arm comparison's own window | worker (fresh) | `.scratch/90-m5-postgres-env/*`, `scripts/m1-baseline-run.sh`, `scripts/m1-ladder-run.sh`, `scripts/m1-controlled-run.sh` (postgres arm only), `scripts/baseline-env.sh` (header fact) | one committed command starts the postgres arm's server and refuses when a setting or a required version differs; the M1/ladder chains launch the postgres arm against it with a digest-verified restore of `/var/tmp/m5-pg/data`; the run record's `postgres_settings` carries `server_version` read from the running server; the `psycopg[binary]==3.3.6` pin resolves offline or is replaced by a version read from `import psycopg`; `scripts/baseline-env.sh` no longer claims Docker Hub is unreachable as a present fact | none |

## M4 — gap attribution (after M3)

| id | status | owner | scope | acceptance |
|---|---|---|---|---|
| WP-5 | **delivered** — `6_ARCHITECTURE.md`, 23.5 KB; M4's acceptance is met as written, with the ~573 ms group recorded unmeasured and its instrument named | scout/analyst (fresh) | `.scratch/82-controlled-m1/runs/b1..b5`, the M3 records, `docs/8_DETAIL.md` device constants; writes `docs/6_ARCHITECTURE.md` | every losing phase classified (a) not learned enough / (b) defect / (c) architecture with its evidence and revision; the byte-level format forensics (on-disk and in-memory bytes per row vs the format's declared minimum); a ranked fix list, each fix naming its predicted effect on the KPI ladder and its instrument |

| WP-12 | **integrated** — `.scratch/87-m1-decided-rule/` (report, `rows.json`, `rows.md`, `analysis.py`, `run.sh`, `reproduce/`); the finding, and its one sentence, is that the 3 of 5 is rule-invariant: **0 of 45** rows and **0 of 47** arm-runs differ, because no saved M1 arm-run was ever scored with a service ceiling (`"service_ceiling_us": null` in 45 of 45 window files), and `scripts/m1-controlled-score.py` re-emits `table.md` byte-identically (diff 0 lines, sha256 `cda02ab0…ccad7`). Landed: the README's rule-invariance bullet, `9_IMPLEMENTATION.md` rows `T-84` and leverage item 2 | worker (fresh) | the saved M1 records `.scratch/82-controlled-m1/runs/**`, `harness/flashdb_harness/baseline_0b.py` (`summarize_curve`), `scripts/m1-controlled-score.py`; no engine change, no new run | every rung/arm row re-read from the record with `sustained`, `sustained_primary` and `service_ceiling_reported_windows`; the count of rows whose verdict differs and which ceiling decided each; and one sentence stating whether the README's "3 of 5 blocks at 200 rps" is rule-invariant under the decided lag-only rule or must be restated — plus `scripts/m1-controlled-score.py` reproducing `table.md` byte-identically (T-84's own claim) |
**Index maintenance design (decided 2026-10-19, WP-9).** Three candidates were priced before building; the chosen one is **B: RAM delta over a disk base**. The rejected ones, with the number that rejects them:
- *A single cumulative delta sidecar* (the literal reading of "base + delta"): each rebuild must rewrite every entry accumulated since the last base merge, so cost within a cycle is quadratic in the interval. At the ticket-83 region that is ~6x ingest, at 30k rows ~53x — worse than the whole-index rebuild it was meant to replace, and worsening with base size. Rejected.
- *A append-only delta generations*: each generation is written once (good), but the tier reaches `base/interval` files (~216 transient files at 30k rows) and a crash leaves orphans, which is the `PLAN-orphan-cleanup` failure class again. Rejected on complexity, not on write amp.
- **B, chosen:** the delta is a RAM map (order_no -> handle plus handle tombstones) built on the builder thread and written nowhere; the read path probes the RAM delta then the base tile; when `delta_entries >= max(1024, base_entries)` an off-path merge writes a new base and drops the delta. Every entry is written once into the delta (no device bytes) and once into the merged base, so total index bytes <= ~2x entry bytes, independent of base size. RAM cost is the delta, bounded by the threshold (~1.9 MB at 30k rows, 0.13% of the 1.57 GiB instance). The delta is not durable, which is irrelevant: the index is a hint, rebuilt at every open and never on the correctness path.

**Rebuild cadence — superseded by the WP-8 review (2026-10-19).** The estimate below priced device time only. The review priced it on the KPI ladder and the answer changes: rebuilding the whole index every window writes ~0.19 MB (ticket-83 region) to ~2.1 MB (30 k rows) per rebuild, which is **1.4-3.6x ingest on the WP-2 snapshot and 15-40x on the 30 k-row instance** against a T3 baseline write amp of 3.92 — up to ~10x the entire existing amplification, charged to `index_output_bytes`, which is also the learner's reorg reward. A cadence floor alone cannot fix it: the floor needed to bound write amp (~10^4 csn at 200 rps) makes the index tens of seconds stale, and a scan that targets recent order numbers then misses, restoring the 6 ms full scan. **The fix is incremental maintenance (base + delta), not a longer interval**; WP-9 owns it. No 200 rps arm runs until it lands.

**Original estimate (kept as the rejected reading).** The demand arm fires at every boundary where the state moved and the movement scan consulted the index once, so under continuous scan demand a run can rebuild once per window (~2.1 MB of index tile + a directory fsync each, charged to `index_output_bytes`). Measured scale: the win workload writes ~139 movements/s at 200 rps and issues ~9.4 scans/s, so one rebuild per window costs ~6 ms of device time against up to ~56 ms of full-scan time it avoids — favourable while scans are being missed, which is exactly when the demand arm fires. **No cadence floor is added before WP-2**: the run record now carries `index_output_bytes` and the decision lines, so WP-2 decides the floor from measurement rather than from this estimate. If WP-2 shows the index rewriting more than a few percent of the instance per run or the rebuild competing with the barrier, the floor lands as `max(demand lag, N csn)` in `rebuild_trigger` and is re-measured.

**WP-9 review numbers (2026-10-19).** The index write amp is now 0.504x row bytes, but the review corrected the RAM accounting: at a 30,000-entry base the merge instant peaks at ~16.5 MB (serving delta ~3.3 MB + merge snapshot clone ~3.3 MB + merge entries ~8.6 MB + ~1.3 MB), and the delta alone is ~110 B/entry, so at a 1M-entry base it reaches ~110 MB — inside a 128 MiB cap that is fatal, and it is why WP-10 adds an absolute `INDEX_DELTA_MAX_ENTRIES` cap beside the ratio. The review also found one real bug (a transient adopt failure after a policy toggle latches permanently) and one hint-quality note (a duplicated `order_no` collapses to one delta entry, so the pre-merge delta handle wins and the post-merge lowest handle wins; every answer stays correct through the document cross-check).

## M3 status

- (a) **Met, and measured as work per request.** The index is built from the merged view, the empty/partial build is a loud error against a witness the scan does not walk, the adopted index is maintained incrementally (RAM delta over a durable base) with a logged decision line per rebuild, and index write amp is 0.504x row bytes in the scripted test. Ticket 84 adds the scale measurement on a rebuilt append-heavy instance (156 tiles, 2,785 movements, 188 scan requests): 2,785 index entries for 2,785 rows against 0 pre-fix, 0 of 188 scan requests entering the merged scan, 188 consultations, 188 cross-checked point probes, tile bytes per scan request 616,428 → 0 (memtable-resident) or → 4,218 (tile-resident), i.e. 42,240 → 13,466 B/request against the predicted 43,298 → 13,460. Bound by `engine/tests/index_defect_mechanism.rs`, which fails on pre-fix `f584ecc` with `left: 0, right: 2785`. **The clause's other two halves are bound by their own tests, not by ticket 84** (review WP-4 note 2): `coverage_csn` = max covered csn by `engine/tests/order_no_index.rs:171` (memtable-only region, handles out of order, covered csn 3 = the max over the rows, not the last row's) and `:221` (the max over live versions, not the tombstone's); `flashdb-load`'s `a_stale_adopted_index_is_rebuilt_and_coverage_advances` (`engine/src/bin/flashdb-load.rs:3065`) binds the narrower fact that a rebuild advances coverage, not the max-over-rows reading, and `startup_warm scan_entries` for a memtable-only region by `readahead::tests::warm_startup_counts_rows_that_live_only_in_the_memtable` (`engine/src/readahead.rs:583`). Both green at `f38ec63` in `.scratch/88-m3-notes/logs/workspace-head.out`.
- (b) **Unmeasured** (`0_ROADMAP.md` decision 7). The paired 200 rps declared-vs-indexed comparison (WP-2) has not produced a decidable run, so the clause is neither met nor falsified; its instrument is `.scratch/89-m3b-paired-200/` — two arms on the same frozen trace and rebuilt instance, the chain that regenerates both from committed specs, a gate that refuses an arm whose start loadavg is not under the granted trigger, and a digest-verified restore per arm. The gate has decided against a run twice: on 2026-10-21 it polled 191 times over 16 minutes and no reading was under 2.0 (min 4.92, max 20.59); on 2026-10-27 it held for one minute (0.82 → 0.87, opened 15:30:03) so the first pair ran inside it (0.88 / 1.63), after which the box carried 2.15-6.75 and the remaining nine blocks were refused and marked `# INVALID - do not cite:` in `runs/invalid-2026-10-27/` — `AGENTS.md` requires refusing an arm above the threshold and the script had gated only once, so it now re-checks before every arm and moves a lost run's blocks out of the scorer's glob (`refuse_run`, both behaviours exercised in `logs/paired-200.out`). Nothing is claimed about throughput, including the invalid blocks' direction (declared 11-13 lag-rejected windows per 20 vs indexed 2-5), which the ticket records as a hint, not evidence. The twelve invalid `.scratch/83-index-probe/runs/` files are what an early pair under load cost, and they stay marked.
- (c) **Met.** This is the roadmap's definition (`0_ROADMAP.md` decision 5) — `cargo test --workspace` green with the pinned mirror flags and a policy-off run unchanged — and it is locally decidable: the pinned-flag `--offline` workspace suite returned exit 0 with **340 passed, 0 failed** at `f38ec63` (`.scratch/88-m3-notes/logs/workspace-head.out`, loadavg 13.20 at start) and again at `1870e77` after the answers comparison was widened (`logs/workspace-after-rowbytes.out`, loadavg 23.35 at start; `logs/index-defect-mechanism-rowbytes.out` started at 21.43; every log states its own reading on line 1, `head -1 .scratch/88-m3-notes/logs/*.out`); the same result at `ba248dd` is `.scratch/85-m3-clause-c/workspace-pinned.out`, and the no-index arm of the ticket-84 test returns the **same 188 answers byte for byte** — status plus the serialized row, not a row count — as the indexed arm (`before_answers == after_answers`, `.scratch/88-m3-notes/logs/index-defect-mechanism-rowbytes.out`; the §4 note of the WP-4 review is why the comparison was widened from `status:rows`). Two limits on that reading, stated rather than implied: the policy-off arm is one in-process arm through `execute_request`, not a run through the driver's policy gate, and `movement_scan_falls_back_to_full_scan_when_index_absent` is what binds the fallback path itself. The efficiency KPI comparison against sqlite and postgres is **M5's** work; the earlier line here that put it under M3 was a stale restatement and is superseded.

## Known blockers

- **Postgres: the arm runs at 16.15, and a result never inherits another version's sentence.**
  Root's answer of 2026-10-23 reads this box as carrying **16.15 (Debian 16.15-1.pgdg13+2)** in
  container `jolly_lamarr` on 5432 and no 18.x. The M5 server is a container this tree starts and
  checks (`.scratch/90-m5-postgres-env/postgres-server.sh up|check|env`), and
  `scripts/m1-baseline-run.sh`'s postgres branch now drives it: `down` before each step, `up` with a
  pull only when the image is absent, the M1 record's settings and an optional `M5_PG_REQUIRE` read
  back with a non-zero refusal on any difference, the container cap compared with `--cap-mib`, the
  container removed before a restore writes `$M1_PG_ROOT/data`, and `server_version` written into
  `postgres-server.jsonl` from the running server. The arm ran end to end at **16.15**
  (`logs/arm-16.15-chain-203101.out`, oracle PASS, 128 MiB, serving peak 36.8 MiB) under loadavg 3.77,
  so it is a chain check and **no rate is claimed there**. One block inside the quiet trigger measured
the arm at 200 rps (above); what still blocks M5: (i) the 18.x arm — the
  image pull is a repeatable background attempt (`pull-postgres18.sh`, no layer completed at 20:32),
  and if it lands the arm is re-run and names the 18.x it reads, never 18.6 by inheritance; (ii) the
  quiet window, which no work in this tree can produce. `scripts/m1-ladder-run.sh` and
  `m1-controlled-run.sh` build their own clusters through `baseline-env.sh` in their own setup and
  still need the same wiring before they drive postgres end to end.
- **The quiet window for M3 clause (b) is granted and armed, not denied.** Root granted one exclusive
  window (root's contract, `e5fb0e1:inbox/2026-10-21-next-contract.md`, landed as `0_ROADMAP.md`
  decision 7): the trigger is `uptime` reading loadavg under 2 for one minute with no other agent
  writing in this tree, and each arm records the reading it started at. The trace and instance are regenerable from committed specs;
  the chain, the gate and the arms are `.scratch/89-m3b-paired-200/` (`issues.md`,
  `paired-200.sh`). While the trigger is unmet the clause reads **unmeasured** with that instrument
  named, and no throughput number is claimed.

## Not planned (bounded backlog)

Multi-node, online SQL, general L2 co-location, the three M2 engine capabilities
(`$block.field` multi-row binding, wider validator, aggregate-to-write), and tuning a baseline into a
race. Reopening any of these needs a measured reason recorded here first.

## Completion evidence

Each work package closes with: the revision (commit hash), the command and its observed result, the
artefact path, and the reviewer verdict. The main area stays on `main`; a worktree's branch is pushed
at every safe point and merged once its review passes.

## How the doc base is filed

One home per meaning, and the level is a property of the file rather than of a section inside it:
`1_PROBLEM.md` why · `2_GOAL.md` the bar · `5_PRODUCT.md` the learner · `6_ARCHITECTURE.md` invariants,
components and gap attribution · `7_INTERFACE.md` the contracts · `8_DETAIL.md` the engine inside ·
`9_IMPLEMENTATION.md` method, evidence and open items · `0_ROADMAP.md` this file · `0_STAGING.md`
unfiled · `glossary.md` the term index, which carries no level of its own.

Inside each file the H1 zoning is the source tier, lower index first: `EXPLICIT` (the author said it),
`CONFIRMED` (agreed without rephrasing), `INFERRED` (this node concluded it, by measurement or by
reasoning, with the evidence quoted where it is used).

Migrated 2026-10-27 out of twelve files that mixed levels. What the move did, and what it refused:

- **Split.** `design.md` fed three levels — its thesis to 1, its goals and non-goals to 2, its component
  map and invariants to 6, its open questions to 5. `plan/` dissolved: the workplan into this file, the
  evidence record and the open-item inventory into 9, the gap attribution into 6.
- **Merged.** The workplan became part of this file, because a roadmap by definition holds the worksets
  and workpackages, and the split had already drifted once: decision 5 records a stale restatement that
  lived only in the workplan.
- **Deleted**, each line with its reason in `.scratch/91-docs-migration/docs-dropped.txt`: per-file line
  budgets, the source titles (the filename now carries level and name, the H1 carries the tier), and two
  sections that restated a higher tier within their own file — design's prior-art summary, and the
  workplan's recap of decisions 1-4.
- **Refused.** A full editorial rewrite, and sentence-level zoning of every section: the move is
  section-granular and byte-preserving (`.scratch/91-docs-migration/migrate.py`), so no measured number
  or revision pin was retyped, and the mixed sections are zoned by hand as they are next touched.
- **Enforced.** `python3 scripts/check-docs.py` before every commit that touches docs: it fails on a
  non-level filename, an out-of-order or missing tier, a duplicated heading, or a dangling `docs/`
  reference. The migration's own acceptance is `--only preserved` against the commit before it, which
  fails on a line of the previous doc base that left without an entry in the dropped list.

- **One sweep rule was too greedy, and the checker now carries the scar.** The bare-name rule that turned
  a design reference into its level file also fired inside two ticket-side filenames — the design
  ticket's issue file and the provisional objective — where a level filename landed after a hyphen and
  produced nine broken references across nine files. The cause was a character-class guard that excluded
  letters and `/` but not `-`; the fix is those nine files repaired, plus a standing check that fails when
  a level filename is glued to a hyphen, a shape that has no legitimate use.

A source-tier judgement is not permanent: a claim that moves from `INFERRED` to `CONFIRMED` moves when
the author agrees to it, and the line changes tier rather than being duplicated.
