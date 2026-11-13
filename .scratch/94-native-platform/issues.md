# 2026-11-12 native continuation and whole-intent slices

## Goal and resource boundary

The current user conversation supersedes the old M3--M6 order. Deliver a useful database:
whole business intent in one clear request; logical schemas independent of learned physical
representations/execution; optional constraints pay only when declared; small-batch latency and
large-batch throughput; normal, functionally equivalent SQLite/PostgreSQL comparisons.
The current owner is the assistant in this chat. Other training has priority. No GPU, training
process, reboot, WSL or global service was touched. Builds use one job; correctness suites use
one test thread. All timings here are execution observations under foreign work, not capacity
or device-calibration evidence.

## Recovered tool lifetime

The previous turn's .tmp/windows-tools files were absent on takeover, although its saved smoke
records remained. Their disappearance's cause is unknown. Durable correction: native tools
now live under %LOCALAPPDATA%/flashdb/tools (override FLASHDB_TOOL_ROOT); scripts/windows-dev-env.ps1
selects the pinned 1.99.1-x86_64-pc-windows-gnu toolchain and bundled ld.lld. restore-rust.py
downloads the official dated manifest/components with SHA-256 verification and bounded,
resumable four-worker transfers. No external C/C++ toolchain was required. Rustfmt was added.
restore-postgres.py restores the SHA-256-pinned native PostgreSQL 18.6 test bundle and a stopped
local cluster. The archive provenance/limitations are recorded in ticket 93. Neither tool
restoration nor its smoke is a database-performance result.

## Native storage boundary

platform.rs reuses Unix positional operations, and Windows synchronous offset operations only
on cursor-independent readers or positional-only tile/manifest handles. WAL replay captures
an independent Windows file object before a background job is handed out. A duplicated file
handle alone is insufficient: seek_read changes its shared cursor. The regression preserves
the append cursor even when it is intentionally positioned beyond the bounded replay prefix.

Directory publication uses real directory flush calls on both hosts. Windows requires a
writable handle with BACKUP_SEMANTICS; the capability probe succeeded on this filesystem.
Open/flush errors propagate; no directory barrier was removed. Success is not a physical
power-loss proof. Two tests previously flushed a read-only manifest handle; Windows requires
write permission for that flush, so the tests now open it read/write.

An additional lifetime regression found ReOpenFile fails with Win32 error 1168 after a WAL
name is retired. ReplayFile now captures an independent object while the name is live and
owns it through retirement. CompactionJob carries that object. Both captured replay after
unlink and capture-job -> rotate-WAL -> build-job pass. This is why a mechanical FileExt
substitution was insufficient. Public replay_file(File) captures at invocation; callers that
will retire the name must capture ReplayFile in advance.

nvme-bench retains its Linux O_DIRECT implementation and explicitly refuses execution on
other hosts. Linux /proc/cgroup counters and quiet-window rules are not ported or silently
treated as valid Windows instruments.

## Index completeness defect

The old request path used a single positive order_no hint as a complete find result, despite
the field being non-unique. DeltaMap also collapsed different handles under the same order
number. Cross-checking one returned row proves membership, not completeness.

The repair preserves (order_no,handle) entries and latest per-handle state, including deletes,
key moves and out-of-order intervals. A bounded all-candidate lookup serves a find only when
its snapshot covers current committed state; stale and over-wide cases use the streaming
authoritative scan. Both paths use the same ordered top-100 and byte limits. The old delta
allocator byte estimates are explicitly historical; current memory footprint needs measurement.

reproduce-completeness.ps1 compiles the actual request source from
b71e54805ae8eb52de0f4dd0ec43150fb1bc5fc5 against the same current engine/index as the fixed path:
three matching rows -> before 1 / after 3; after an additional write -> before 1 / after 4.
index-completeness-before-after.out contains the observations. This isolates the request-path
defect; separate unit/integration cases cover non-unique delta/merge, deletion and stale coverage.

## Executable API slices

query.rs provides a bounded named read DAG with explicit dependencies, scalar equality,
projection, ordered limits and composite semijoins. All fields of a composite association
match the same parent row. Empty parents skip child scans. The file CLI validates shape and
bindings before opening storage. examples/order-summary.json and its data fixture are shared
by a native demo, a one-statement ordinary relational SQLite/PostgreSQL adapter, and tests.
read-parity.json reports identical results, native publication/reopen and file CLI equality.

model.rs adds a persisted typed logical schema and a catalog-backed Database owning the
single-writer lease. Schemas initially install only over empty declared entities. No online
schema evolution or general foreign-key support is claimed. Atomic blocks stage cross-entity
row changes; repeated edits see projected state. A guard miss publishes none of the block.
Only declared unique constraints create U-key work, including net-effect uniqueness for a
whole block. Nullable unique keys follow distinct-null semantics. A fresh invocation has no
client idempotency/result-journal guarantee; no original result refs are invented on replay.

program.rs expresses parameter references, item JSON pointers, ordinal, integer negation and
an explicit positive-value check. A bounded for_each expands the whole program before storage
mutation, with a separate expansion-work budget (mutation count alone would not bound empty
nested loops). Values such as quantities/order numbers occur once in params. The order example
atomically adjusts every line, appends movements and records the order. A condition-only fallback
records the SAME logical Order entity with backorder status, avoiding duplicated order identity
across Order/Backorder tables. Errors/unique violations do not take this fallback.

flashdb-db offers create/read/atomic plus a developer prepare command. A schema-aware read can
project stable logical _ref; physical placement is not part of the request. Raw Engine remains
a substrate API with caller-owned single-writer discipline; the catalog-backed API owns its lease.

atomic-parity.json compares native, normal relational SQLite and native PostgreSQL for seed,
success, stock-guard fallback, repeated stock keys and true uniqueness failure. Every status
and full logical state agreed. Backend-local surrogate refs are not compared as business data.
The SQL adapter stages the same atomic block before DML; it uses ordinary indexes, transactions,
row locks and updates, including key retirement for an atomic key swap. This is functionality
evidence, not a benchmark. PostgreSQL readback: 18.6, fsync=on, synchronous_commit=on; the owned
test database is dropped and the project cluster stopped afterward.

## Verification checkpoints (not a claim that the product is complete)

- workspace-current.out / workspace-summary.json: 350 native tests passed at the first full
  checkpoint (before the additional retired-WAL and model/program work). Single build/test job.
- focused-retirement-corrected.out: 140 library + 8 compaction + 21 index + 3 read tests passed.
- logical-program.out: seven schema/atomic/program integration tests passed, including optional
  uniqueness, all-or-none multi-line guards, projected repeated edits, lease, reopen and expansion.
- harness-current.out: 225 passed, one real-Linux process probe skipped on Windows.
- sqlite-parity-tests-cwd.out: four read comparator tests passed. read-parity.json and
  atomic-parity.json are real native/SQLite/PostgreSQL result comparisons.

The initial full run's index-driver correctness helper had a two-second polling limit and
timed out under native flush/load; it is now an explicit 30-second correctness wait. This does
not change any benchmark SLO. Subsequent driver tests passed.

One PostgreSQL comparison wrapper waited for inherited pipe EOF after pg_ctl had exited;
server logs and an independent connection showed a ready server with no comparison query.
The reusable native_postgres helper now uses file-backed control output and waits for pg_ctl
itself, with bounded waits and owned cleanup. The interrupted attempt was not counted as
successful comparison. PowerShell stderr forwarding can also make a successful uv invocation
look like a shell error; JSON comparison artifacts were written only after all assertions.
Run wrappers should explicitly preserve the native exit code.

## Later executable checkpoint: batches, returns and general read paths

Typed reads now reuse declared composite candidate keys without requiring index hints in
business requests. A nullable unique key queried with null uses the authoritative scan.
The deterministic test visits two Stock rows instead of 100 with identical results; this is
ordinary planning and is explicitly not attributed to learning.

AtomicProgram now shares business parameters with an optional returning read DAG. Returning is
validated before mutation and observes its own poststate. A return-size failure reports the
already-committed write separately, instead of inviting a retry as if nothing committed.
Ready batches preserve intermediate poststates, have no wait-to-fill timer, group at most 16
ready requests (or >=16 MiB WAL, one block of overshoot), and report only synced durable prefixes
on runtime failure. A failed group sync is injected deterministically and requires reopen;
a complete unacknowledged frame may recover. Returned batch data is capped at 16 MiB.

General `adaptive.rs` observations admit complete non-unique scalar/composite key paths after
three selective scans. Collection piggybacks on the fourth existing scan; keys are maintained
after successful commits. The default charge budget is 8 MiB, four representations/32 observed
patterns, with complete rejection/eviction, cold reopen and scan fallback. Charges are a
conservative index allocation model, not an RSS/file-cache limit. Work counters include failed
collection attempts; this is a simple admission rule, not a calibrated cost learner. Focused
cases cover repeated values, composite associations, nulls, writes, failed guards, checkpoint,
reopen, over-budget growth, broad scans and drift across access shapes.

The new `flashdb-session` sequential JSONL shell retains the instance/lease between requests.
The actual process smoke (session-smoke.json) matches scan and learned results at 200 vs 10
examined rows, exercises 40 ready requests/three groups and intermediate returns, continues
after invalid input, prevents another catalog owner, and survives kill after acknowledgement.
This is process-failure evidence, not physical power-loss evidence.

The expanded atomic comparator also checks returned graphs and a 20-request batch against
native PostgreSQL and SQLite. Its latest setup uses file-backed SQLite WAL/FULL with the
default 1000-page autocheckpoint and PostgreSQL fsync/synchronous_commit on. Its SQL staging
adapter remains a functional oracle, not a performance driver. Artifacts include executable
hashes. Do not rank backend speed using this adapter's Python execution cost.

One expanded full checkpoint exposed a correctness test tied to the production driver's short
end-of-run drain timeout: its delta finished but its merge missed that time budget under native
foreign load. Adoption tests now explicitly allow 30 seconds; the production drain/SLO budget
is unchanged. Another attempted build overlapped a native CLI comparison and Windows refused
replacement of the running executable. The comparison passed; the build was retried only after
the owned consumer exited. Serialize native consumers and builds. These failures remain in
their logs, not counted as green checkpoints.

The final full check records every relevant source file's SHA-256, including new untracked
files, before execution and verifies unchanged bytes afterward. Its summary is valid only with
that marker. The earlier expanded run completed, but code/collection-accounting changes during
that run require the fresh source-bound checkpoint rather than relabeling its green result.

## Sustained-ingest correction and native calibration continuation

Review found that bounded inputs/results did not bound accumulated serving versions: many
valid large rewritten blocks could still accumulate gigabytes in a batch. The catalog-backed
Database now checks retained WAL before standalone writes and ready groups, checkpointing and
rotating at a default 64 MiB trigger (host configurable 64 KiB..1 GiB). Maintenance runs only
at safe group boundaries, so an error is explicitly before that next group's business writes.
Previously acknowledged requests remain authoritative. A group may overshoot by its bounded
16 MiB-plus-one-block work; this is not a precise RSS limit or a background latency guarantee.
Publication chooses unused filenames and preserves crash leftovers. Directory paths are
canonicalized at open/create. Full-graph preflight validation is reused instead of repeating
shape/type validation in each already-validated mutation block.

Focused-maintenance.out passed the unchanged-source guard and covers automatic maintenance,
WAL retirement, reopen/unique-state preservation, orphan-name avoidance and a deterministic
manifest-publication obstruction that preserves prior acknowledgements and prevents the new
request. The source-bound full suite from before this correction intentionally failed its
source guard: its tests passed, but model/session/tests changed during it. It is archived as
workspace-before-maintenance.out, not counted as the latest green result.

The pre-maintenance Rust workspace/all-targets Linux compile check passed from native Windows.
Only pinned Linux std was added; no VM, WSL, Linux linker/runtime or service was installed.
Cargo omits target rustflags from Windows host build scripts during cross-checks, so the local
host-rustc-wrapper supplies the same self-contained native linker flags only to host compile
invocations. Latest maintenance code needs its compile-only refresh. No Linux execution or
performance claim follows. Native builds remain one job and low priority.

Ticket 95's small host_probe.py uses verified native cached/unbuffered reads at 4 KiB/64 KiB,
checks actual returned bytes and reported sector alignment, and models grouped append+flush
separately. The API-only mode wrote a 1 MiB owned file, verified data and deliberately emitted
no timing values. The bounded worker now waits up to eight hours for sixty continuous seconds
of CPU <=10%, >=8 GiB available RAM, and <=1 MiB/s aggregate disk traffic before its small
64 MiB probe. It is below-normal priority, changes no system settings and touches no training
process/GPU. worker-launch.json and status.json identify the owned processes and live state.
Actual observed busy-host values, not the training end-time estimate, keep it waiting.

The host probe is not a database scoreboard or a physical device floor. Its read flag/alignment
contract follows Microsoft's File Buffering and GetFileInformationByHandleEx documentation;
unavailable counters/alignment errors are failures, never cached fallbacks or zero costs.
It records OS/Python/psutil/source identity and invalidates timing if the post-probe host
observation is no longer quiet. A successful result still does not establish Linux costs or
far-above-system-cache behavior. The current D: free-space reading (~368 GB) and shared 32 GiB
host do not justify filling the disk to force a ten-times-RAM, multi-arm experiment.

The latest source-bound native full workspace passed 376 tests, 0 failures, with 66 relevant
files unchanged; workspace-verified-summary.json binds log/source hashes. The later Python
whole-suite run hit the old pacer unit test's <50 ms dispatch assertion at ~990 ms under this
busy host (224 passed, one failed, one Linux skip). Its replacement tests causality with events:
the first commit is held while the dispatcher must progress through the rest. It retains
completion, service-cost and batch-bound assertions; the actual benchmark SLO/scoring code is
unchanged. Keep the failed harness-final.out; corrected/full follow-up gets a separate log.

The ordinary-default audit then found the legacy low-level SQLite arm and m1-baseline-run.sh
still defaulted to wal_autocheckpoint=0 despite the goal's normal-setup requirement. Prospective
defaults are now 1000 pages in both entry points. Explicit 0 remains supported for named
historical reproductions; the old records and their conditions are not edited. The default
durability read-back test now requires 1000; the deferred-checkpoint test already specifies 0
explicitly. Current functional file-backed SQLite comparisons also observe WAL/FULL/1000.

The last executable-chain repetition hit pg_ctl's 40-second outer timeout during shutdown.
Server logs show the owned server received fast shutdown, completed its checkpoint in 13 ms
and shut down normally; postmaster.pid was absent. The control-process deadline covered launch
and exit scheduling as well as the server wait, so this was not a request-latency/SLO result.
The helper now permits a bounded 120-second server wait inside a 180-second process budget.
Both read and write comparators use that one file-backed, exclusively owned lifecycle helper.
The failed executables-verified.out remains; the corrected all-phase run is separate.

## Next useful work

The checkpoint is complete: 376 native Rust tests, 225 Python tests plus one platform skip,
latest Linux library compile-only, and all native executable phases passed. functional-verified.json
binds the six atomic cases/20-request batch, persistent 40-request session/acknowledged kill-reopen,
and three-engine read graph to their artifacts. The owned PostgreSQL cluster stopped afterward.
This remains a functional prototype checkpoint, not completion of the product goal.

Next implementation owner is the assistant in this project chat. Prioritize a bounded spill/
streaming-merge builder and general disk/covering paths: the old specialized disk index's
base-plus-delta sort grows with all indexed data and cannot simply be renamed into the general
solution. Then verify maintenance/reopen/coverage and net cost against fixed/simple-rule controls.
Also finish the competent whole-intent performance driver with equal admission/outstanding-work
rules, foreground-to-background maintenance/recovery bounds, and arrival-aware scheduling.
Existing typed programs/read/return graphs are a representative slice, not the full mixed graph.
The bounded host probe is the only remaining active background process from this checkpoint.
Calibration/capacity runs require measured suitable host conditions; neither the
training end-time estimate nor passing Python tests supplies those conditions. Linux deployment
performance and physical power-loss guarantees remain unverified.

Reproduce with the persistent tool environment, run-checks.ps1 and build-demo.ps1. Run
`uv run --project harness --frozen --with 'psycopg[binary]' python .scratch/94-native-platform/check-executables.py`
for the complete executable chain in one environment; reproduce-completeness.ps1 is the
historical request-adapter counterfactual. Demo database directories
are disposable ignored state; JSON fixtures, comparison records and exact commands are retained.
