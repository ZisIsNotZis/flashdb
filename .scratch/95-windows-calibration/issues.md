# Windows host and bounded storage acceptance

The project goal and authoritative current decisions remain `docs/0_ROADMAP.md` and
`docs/2_GOAL.md`. This ticket holds reproducible experiments, not another roadmap.

- `host_probe.py` / `host-probe.json`: completed quiet-window native API/data/cost
  calibration. Windows host probes do not establish engine capacity or Linux performance.
- `storage-probe/`: pure-Rust pager component experiment, 8 MiB configured cache,
  exact 32 MiB payload recovery after owned-process kill; positive result.json.
- `fence-tests.out`: 37 legacy tile tests, including byte-identical bounded-fence
  spill, corruption detection and owned temporary-file cleanup.
- `current-storage-tests.out`: integrated redb 4.5 focused library/catalog/adaptive
  checks passed. The subsequently added drift case belongs to workspace-current.out.
- `check-covering-process.py`: process resource/recovery proof with 64 MiB payload
  and explicit 32 MiB pager cache; writes covering-process.json only on success.
  An initial runner attempt stopped at 150 ticks: its test bound assumed every
  step reached 128 rows, overlooking the 256 KiB limit (~62 of these 4 KiB rows).
  Corrected the runner to derive its step bound from both limits and assert at
  most 128 built rows per call. This was a runner assumption error, not evidence
  of a stalled builder; the initial failed attempt produced no positive record.
- `covering-process.json`: positive process proof on 16,384 rows / 64 MiB payload,
  32 MiB configured page cache. Peak sampled RSS 57,020,416 B, private committed
  memory 44,797,952 B. Partial build and maintained projection both survived owned
  process termination/reopen. This was larger than configured cache, not larger
  than host RAM; OS-cache effects and CPU load were uncontrolled, so no latency
  or external capacity claim follows.
- `atomic-btree-parity.json`: six real native/SQLite/PostgreSQL functional cases
  agree using the B-tree backend; PG 18.6 fsync/synchronous_commit on, file SQLite
  WAL/FULL/autocheckpoint=1000. The native executable hash identifies the tested build.
- `storage-current.out` failed in seven old manifest tests: temporary directories
  were named only by PID and label and reused with create_dir_all. Windows reused
  an earlier PID, and those tests read old manifests. This is a fixture isolation
  defect, not evidence of a current commit-statistics regression. Library engine,
  index, WAL, readahead and manifest helpers now require fresh atomic directory
  creation. No global Temp files were removed. `storage-isolated` is the next
  source-fingerprinted check. The old failed run is retained; its first runner
  version's summary parsed only successful test groups and incorrectly showed
  zero counts despite exit 101. The runner now parses failed groups too and uses
  unknown counts when no group can be parsed; raw output remains authoritative.
- `storage-isolated.json`: 149 tests passed with exact unchanged source fingerprints,
  including all library cases and five B-tree model/drift cases. The load-driver
  helper has the same atomic-fresh-directory correction; its focused check is separate.
- `driver-temp-isolation.json`: 35 driver tests passed on unchanged sources.
- `linux-current.json`: the current library, including redb and learned layouts,
  cross-checks for x86_64-unknown-linux-gnu. This is not Linux runtime/performance proof.
- `harness/flashdb_harness/session_pacer.py`: new common bounded open-loop client;
  pending counts/bytes include the running group, overload is counted without
  delaying arrivals, adapter/verification failures and unknown outcomes cannot
  disappear in a worker thread. Six event-driven tests passed. It is separate
  from the historical unbounded inventory pacer so old experiments retain their
  actual client semantics. `compare-session-reads.py` uses this same client for
  native disabled/RAM/disk/adaptive and normal typed SQLite/PostgreSQL CTE reads.
  This first runner is functional only; it deliberately cannot declare valid
  performance evidence without the missing quiet/pairing/resource protocol.
- `session-parity.json`: all eight offered requests completed with identical result
  digests in disabled/RAM/disk/adaptive/SQLite/PostgreSQL arms. Timing deliberately
  invalid: the first client's Event.wait scheduling showed millisecond quantisation.
  `pacer-calibration.json` probes the corrected high-resolution-sleep path separately;
  do not relabel the old run as timing evidence.
- The 64-request follow-up failed at a new PG connection under observed ~90% foreign
  CPU load. Server logs distinguish ready server / delayed backend startup from query
  execution. The functional helper's bounded connection-setup timeout is now 30 s;
  query deadlines, durability and benchmark latency ceilings are unchanged. It wrote
  no positive comparison record.
- `rust-read-bench/` uses the actual SQLite C API loaded from Python's SQLite DLL,
  normal cached prepared SQL and the Rust PG client to distinguish direct API service
  from Python/JSONL/client scheduling costs. It is a single-caller service probe,
  not capacity evidence. `direct-read-verified.json` records a successful source-
  unchanged build; run-direct-read-probe.py owns provisioning and exact-result checks.
- `restore-dlltool.py`: native raw-dylib import generation required dlltool. Installs
  SHA-256-verified MSYS2 binaries/dependencies and licenses only under user-local tools;
  keeps TLS verification using Windows trust chains, records every installed file hash,
  and does not install a shell/compiler/service or change global PATH. Rust compilation
  checks are now restricted to two inherited logical CPUs at BelowNormal priority.

The full product remains incomplete. In particular these checks do not establish
net-benefit cost learning, arrival scheduling, mixed read/write/aggregate intent,
or a fair ordinary PostgreSQL/SQLite performance result.

- `stateful-current.json`: 30 old cases passed; five new cases failed in their test read helper
  because it supplied empty ordering, which the existing read contract rejects. Corrected the
  helper to order by opaque identity; no read semantics were relaxed.
- `stateful-budget-fixed.json`: 38 focused tests passed on unchanged Rust sources, including
  five server-priced whole-intent cases and three depth/allocation cases, across both backends.
  Stateful reads observe the private overlay; errors/guard misses do not publish its changes.
  Retained blocks share a 32 MiB allocation charge, and a ready batch bounds retained output
  independently of its 16 MiB encoded limit without disguising committed writes.
- Ordinary SQL semijoins now lower to composite row-value IN, retaining same-parent/null
  semantics while allowing the normal child lookup index. Eleven focused SQL/pacer tests pass.
  An initial fresh functional comparison stopped before PG because the invocation omitted its
  optional psycopg dependency; no positive record was written. Correct invocation uses
  `uv run --project harness --frozen --with "psycopg[binary]" python ...`.

- `references-current.json`: 187 tests passed on unchanged sources and included example JSON
  fixtures. Adds typed identity references, restricted deletion and reverse uniqueness over the
  final staged state on both backends. Reverse witnesses stream; current B-tree reverse entries
  commit with base rows. No schema-level reference declaration means no checks/reverse entries.
- `session-indexed-parity.json`: all eight requests in each of six arms agree after the ordinary
  composite-IN SQL correction. Fresh PG 18.6 cluster is beside the other D: datasets; fsync and
  synchronous_commit remain on. The executable SHA identifies the older tested read build; this
  is functional evidence only and timing_valid_for_performance_claim remains false.

- `release-stateful.json`: native optimized binaries built from unchanged sources/fixtures.
- `stateful-process.json` / `stateful-process-check.json`: actual JSONL whole-intent, typed
  reference and owned-process termination/reopen checks pass on both backends. Acknowledged
  server-priced orders reopen exactly; recovered parents remain protected by reverse entries.
  Three unacknowledged 1000-mutation requests per backend recover as either the original or a
  complete state; the record states which outcomes were actually observed. No physical power-loss
  or performance claim follows.
- Current full Python harness: 232 passed, one skipped. Pytest reports old unrelated global Temp
  garbage cleanup warnings; no unrelated directories were removed.

- `pagination-current.json`: the initial three new cases failed because their fixture created
  the very directory that Database::create correctly requires to be absent. Fixed isolation with
  a fresh owned parent and an absent child, without relaxing instance creation. Also made the
  invalid-cursor mutation otherwise valid so rejection actually distinguishes cursor validation.
- `pagination-identity-fixed.json`: 46 tests passed on unchanged sources/fixtures, including
  null-first compound pages, identity ties, hidden sort columns, deleted boundaries and returning
  continuations. One-row logical selectors now accept `_ref` and check all remaining predicates
  against both private inserts and committed rows.
- The focused SQL/pacer suite passes 12 tests including ordinary SQL compound keysets. A focused
  run exposed an import-order dependency hidden by the full suite; pytest now explicitly adds
  the harness root to pythonpath, making root-launched focused checks independent of collection
  order. The corrected command passes without relying on another test to edit sys.path.

- `pagination-bounded.json`: 193 tests passed on unchanged sources/fixtures. Cursor metadata
  is included in the batch encoded budget, independently of its allocation charge; omitted output
  retains outcomes and drops its cursors. Empty B-tree groups now abort rather than commit when
  neither business nor physical state changed. A fault-injection test proves a condition-only
  group does not consume the next write barrier; physical-only builds still mark the group dirty.

- `ordered-current.json`: compilation stopped at an ambiguous redb range bound type; no tests
  ran. Explicit byte-slice key typing fixes it without changing lookup semantics.
- `ordered-checked.json`: 197 focused tests passed on unchanged sources/fixtures, including
  ordered scalar extrema/prefix encoding, broad sorted pages, ordinary primary ordering with
  adaptation off, global association top-K, incremental maintenance and reopen. These are
  visited-document/correctness observations, not performance results. Legacy deep identity pages
  can still walk earlier physical keys; the paged backend seeks directly.
- `ordered-registry.json`: 15 focused tests pass, adding four wide legal layouts through reopen.
  Review found the old writer could produce metadata larger than its reader's 64 KiB bound.
  Both now enforce 128 KiB, which covers the legal four-layout field/order/cover dimensions.
  This is a durable writer/reader contract correction, not a relaxed business input bound.

- `cost-current.json`: 201 focused tests passed on unchanged sources, including three synthetic
  decision tests distinguishing host commit costs, improved existing access paths and exhausted
  write/slow-read credit. These decision tests are not storage performance evidence.
- `cost-model-bounds.json`: three model cases pass after forecasting the additive row/byte
  chunk bound plus end-of-range confirmation, avoiding systematic underfunding of variable-sized
  builds. `cost-release.json` records the corresponding source-unchanged native build.
- `cost-process.json`: real optimized JSONL lifecycle proof, under uncontrolled host load: cost
  policy calibrated an unknown commit, admitted/completed an ordered cover, maintained a source
  key change, retired unused work under write pressure, suppressed retry and reopened exactly.
  The recorded counts (416 reads to ready, 10,752 writes to retirement) are observations of this
  run, not fixed readiness thresholds or performance claims. The 256-row, ~2 MiB source had
  roughly 84 MiB of repeated cold-field updates; its final data.redb size is 6426624 bytes.
  This demonstrates page reuse in that hot-update case, not arbitrary growth or total RSS bounds.
- `run-check.py` now samples the documented Windows idle-cycle API before selecting two allowed
  logical processors for its own BelowNormal build child. It does not change other processes or
  performance executable affinity. `build-cpu-selection.json` confirms a bounded two-bit mask.
  New records additionally carry canonical CRLF-to-LF source fingerprints for clean-checkout
  comparison; the mutation guard still compares exact raw bytes.

### Ready grouping and unused constraints (2026-11-13)

`workspace-grouping-constraints.json/.out`: full native workspace, 420 passed / zero failed,
all recorded sources/fixtures unchanged. Adds opt-in observed ready-call sizes/gaps and
stage/group-end cost grouping; singleton requests never wait. Fixed16 remains default.
Both pagers preserve per-request poststate and durable-prefix/unknown-suffix semantics through
phase changes and runtime failure/reopen. Actual redb table enumeration proves undeclared
constraints create neither unique nor reverse storage; first use and initial conflict/reopen
remain correct. Raw failed `workspace-delivery*` checks retain two new fixture/borrow compile
errors; they establish no positive result. `python-delivery.out` records 237 passed, one skipped;
45 warnings concern historical global Temp cleanup, which is outside this task's ownership.
No performance or goal-completion claim follows from these checks.

### Native ready calls, full-business parity and endurance (2026-11-13)

`delivery-release.json` binds the current optimized db/session binaries to unchanged sources.
`grouping-process-check.json` / `group-process-1794554649840035100/result.json` proves the
actual CLI policy controls, identical rows and acknowledged graceful reopen. The observed bulk
wave used fewer groups; this is not a timing benefit claim.

`priced-order-equivalent.json` / `priced-order-parity-1794554990693960100/result.json`: six
full stored-price calls have identical outcomes, returned business values and final four-entity
state on native, SQLite 3.53.1 WAL/FULL/FK-on/default autocheckpoint, and native PG 18.6
fsync/synchronous_commit on. PG uses one ordinary server-side function per whole call. The first
comparison exposed a comparator error: SQL returned an existing order after a rejected duplicate,
while the executable contract returns only after a successful main/fallback. Corrected both
SQL adapters and preserve absent returning as null; four focused SQLite tests and actual PG/native
parity now pass. Failed raw runs and `observed.json` remain available. No engine semantics
were relaxed to align the baseline.

`endurance-process-check.json` / `endurance-process-1794555241867413400/result.json`: 65,536
4 KiB-payload rows (256 MiB logical live payload, eight times the explicit 32 MiB cache), delete
half, regrow to the same live count, then 4,096 alternating hot replacements. File size stayed
939,528,192 bytes throughout deletion/regrowth/churn; this is capacity/page reuse, not a space
efficiency win. Maximum sampled process RSS 59,854,848 and private 47,251,456 bytes across 90
samples. After killing the owned session after acknowledgement, all 65,536 live identities and
sampled payloads recovered exactly through primary keyset pages. OS file cache is unmeasured;
process termination is not physical power loss. Runtime and throughput under other load are not
performance evidence.

### Actual Linux runtime and cost migration (2026-11-13)

Verified user-local tools: `linux-tools-restore.json`, `linux-tools.json`,
`linux-target-restore.json`. QEMU 11.1 and Alpine 3.24.4 inputs use published checksums;
7-Zip asset digests came from its official GitHub release. Installers were extracted, not run.
No WSL, reboot, Windows feature or global tool installation occurred.

The initial RAM-backed Linux guest passed 201 selected tests and the stored-price CLI example,
then reproduced an unpriced-layout defect at the exact new migration assertion. Loading foreign
pricing cleared the cost profile but left the layout active; Work-created layouts had the same
problem when switching to Cost. The correction retires such layouts only on explicit Cost
selection, leaving valid physical data usable by Work. It does not mark the access pattern as
failed: native observations can fund a fresh representation.

`workspace-cost-migration.json`: full current native workspace 422 passed, unchanged sources.
Includes actual Work-to-Cost cleanup/reopen and ordinary point/primary-read/no-probe regressions.
`linux-cost-migration-build.json`, `linux-cross-priced-build.json`,
`linux-cost-migration-runtime.json` and `linux-runtime-1794559773604802800/result.json`: 203
selected tests, eleven static test executables, both static CLIs, Windows-created covering-data
reuse/update/reopen and actual Cost retirement/relearning on Linux. The functional rebuilding
observation was 45 reads, not a fixed admission parameter. Input executable/source hashes remain
unchanged through the run; static ELF headers have no interpreter. Guest: one TCG CPU, 1 GiB RAM,
no network, RAM-backed rootfs. This is not ext4/device persistence, power-loss or Linux performance.

The first standalone verifier used newer cached transitive packages; its failing source/lock
are retained beside the failed guest result. The successful verifier starts from the workspace
lock and then uses a locked graph. Initial direct rustc linking failed before execution; Cargo
resolved the target dependencies correctly.

The wrapper now refuses input/output record-name collisions and fingerprints explicit input
files plus its own loaded source. A negative process test proves refusal preserves input and
does not launch a child. The first no-op configuration collided with its record name after
execution; it is superseded by `native-open-loop-producer-check` with a distinct configuration.
That no-op run verifies the bounded producer/clock under current load, not DB performance.

### Phase CPU attribution and timing-control continuation

The first v2 read preflight was rejected on host conditions before any database arm. A no-op
CPU suspicion was initially framed incorrectly: full-process CPU includes substantial kernel
startup/exit work on this host. A private high-resolution-timer experiment did not establish
that pacing caused it and was removed. The successful `producer-phase-cpu-check` separately
records phase process CPU and producer thread CPU; the old standard sleep remains. The observed
thread accounting is coarse and a zero tick delta is not a claim of literally zero CPU cost.
The diagnostic now persists each case before later cases and terminates its owned child on
timeout; the earlier 30-second lifecycle timeout is retained as a failed diagnostic.

The direct probe now emits phase timestamps and CPU, and the parent preserves whole-process
CPU and all lifecycle samples while qualifying only phase-overlapping samples. The protocol
retains all scheduler controls and retries a host-ineligible control after a new sixty-second
quiet interval, rather than treating one brief idle sample as a reservation. No numerical host
threshold was relaxed. Native/SQLite phase CPU includes this process's engine/client/verification;
PG phase CPU covers its client/verification, not aggregate server CPU. No CPU-efficiency
dominance may be inferred from those unlike scopes.

## Stored-set atomic dataflow (2026-11-13)

Whole-intent review found that cancellation could not consume normalized stored children in
one program. `read_many` now binds the complete ordered private-overlay set with an explicit
1..1000-row bound. An extra row is an input error, never truncation or condition fallback.
The existing read schema validator was extracted and reused; staged reads do not publish learning.
`cancel-priced-order.json` uses the same schema and restores repeated SKU stock before deleting
all children and parent. `read-many-stateful.json` passes ten tests on both pagers, including
staged insert/replace/delete, exact bound, overflow, late miss, rollback and reopen.
`read-many-sqlite-verified` passes seven ordinary SQL fixture tests. Full native/Linux/PG checks
and a fresh source freeze follow; this closes an API gap, not the persistent delivery goal.

The quiet read pipeline rooted at session-comparison-1794563437590861000 was stopped before
any scheduler controls or database blocks; its own PG cluster was stopped and helper lock released.
Its assessment records the interruption. No performance claim comes from that wait.
`read-many-compile` exited cargo successfully but changed source during its guard and is INVALID;
`read-many-compile-final` is the unchanged successful check. The first SQLite check lacked the
pytest tool, so its spawn failure is retained and superseded by the verified explicit-uv-tool run.
A workspace-wide formatter touched unrelated historical Rust files; those formatting-only changes
were restored before the stateful check. Future formatting names only changed files with
`skip_children=true`. No user-owned ticket-92 changes were restored or staged.

`workspace-read-many.json` now passes **426 tests in 43 groups**, unchanged source/fixtures.
Windows release rebuild, three-engine lifecycle parity, static-musl build/runtime and direct
read-probe rebuild are running sequentially with the same bounded compilation policy.

`read-many-release.json` builds the current native CLIs with unchanged sources.
`cancel-order-equivalent.json` passes all eleven native/SQLite/PostgreSQL lifecycle calls and
complete normalized final-state comparison; data root cancel-order-parity-1794566164498102100.
SQL uses the same schema and normal durable settings; the PG cancellation is one server-side
function call. This is functional parity under current load, not performance evidence.

`linux-read-many-build` and `linux-read-many-cross-build` compile unchanged source successfully.
`linux-read-many-runtime.json` references linux-runtime-1794567061671228500/result.json: **207**
selected tests, static CLI stored-price/cancellation flows and Windows-layout reuse/update/reopen/
Cost repricing pass in a real Linux kernel. Examples and fixture files now join the input hashes;
the guest still uses one CPU, 1 GiB and RAM storage, with no device/performance/power-loss claim.
`direct-read-many-build.json` refreshes the optimized eight-arm probe with unchanged sources.
The earlier independent quiet observer finished with a 60-second observation; it is not a live
reservation. Both stopped/waiting process sessions were closed; only a fresh assessment may
qualify the next capacity run. No source/strategy/default tuning is justified by these checks.
