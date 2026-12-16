**English** | [简体中文](README.zh-CN.md)

<p align="center"><img src="assets/logo.svg" alt="flashdb" width="200"></p>

# flashdb

*A single-node database prototype that aims to learn physical representations and execution from whole business requests.*

The goal is a clear API that expresses a whole business intention, while the database chooses
physical representations and execution from actual access patterns. Multiple representations
may coexist. The current implementation has a bounded general read graph, typed atomic write
programs, ready-batch group commit, optional identity constraints, logical keyset pages, RAM secondary
paths and persisted ordered covering projections. An opt-in cost controller charges construction
and maintenance; an opt-in grouping controller observes ready-call patterns and native costs.

This research prototype took 1.555× SQLite and 2.045× PostgreSQL client time in a
[local single-order comparison](.scratch/2026-12-16-orders/issues.md) (median paired
ratios, WSL2, one client). The historical 3.13× steady-state speedup compares a repeated
read with Flashdb's own scan path. [Build and reuse costs](.scratch/2026-12-16-horizon/issues.md)
depend on workload and memory. See the [goal](docs/2_GOAL.md), [roadmap](docs/0_ROADMAP.md)
and [dashboard](dashboard.html).

**Not for:** production data, multi-node deployment or SQL. The implemented request subset and
remaining boundaries are explicit in [the interface contract](docs/7_INTERFACE.md).

## Build and run on Linux or Windows x86-64

From the workspace root with Python 3.11+ and native Cargo, run
`python scripts/package-native.py`. It compiles both CLIs with the lockfile in a
fresh target, unpacks the ZIP and checks order placement, cancellation, stock after
reopen and a dependent three-table query. Extract the resulting archive in
`target/native/` and follow `README.txt`. Linux GNU builds here use glibc ≥ 2.34
and libgcc_s.so.1. See [Windows GNU setup](scripts/native-source.md).

`python scripts/export-native.py` exports the current workspace source, including
tests and fixtures, independently of the Git index. [Build records and limitations](.scratch/2026-12-16-native/issues.md)
cover the local builds and closed-instance transfers. The original two-proof packager
is separate.

## Historical Windows measurements (2026-11-13)

The November source-fingerprinted native workspace check passed **426 tests** with one build job
and one test thread. A 256 MiB live-payload instance, eight times its explicit page-cache budget,
survived growth, deletion/regrowth, hot replacement and termination after acknowledgement.
Sampled private memory peaked at 47.3 MB; OS file cache was not measured. These establish the
recorded correctness/resource observations, not Linux performance or physical power-loss proof.
Rust/Cargo 1.99.1 and native PostgreSQL 18.6 were stored under
`%LOCALAPPDATA%/flashdb/tools`; no WSL or system service is needed.
[November evidence](.scratch/95-windows-calibration/issues.md),
[tooling reproduction](.scratch/94-native-platform/issues.md).

The same source also passed 207 selected tests under an actual Linux kernel, with both static
CLIs running the business example. A Windows-created learned layout opened, changed and reopened
correctly there; That version discarded foreign pricing and rebuilt locally. Current Cost keeps valid unpriced layouts serving. This
used a one-CPU, 1 GiB software-emulated guest with RAM-backed files: runtime/data compatibility
evidence, not Linux device durability or performance.

The first whole-intent read example asks for a customer's orders, all associated movements,
and the matching `(sku,loc)` inventory in one request. It supports named dependencies,
composite semijoins, projection, ordering and limits; no storage layout appears in the request.
The same fixture and request returned identical results through native Flashdb, SQLite 3.53.1
and PostgreSQL 18.6. This is a small functionality comparison, not a performance win.

`examples/place-order.json` adds a single parameterized multi-line business call: guarded
stock adjustment, movement records, one order, a condition-only backorder fallback and a
post-commit read graph. `flashdb-db create|atomic|read|batch` operates on a catalog-backed
instance; `flashdb-session <instance-dir>` keeps a sequential JSONL session open for embedding,
repeated workload observation and bounded ready batches. Close stdin to shut it down cleanly.
The low-level `flashdb-query` and legacy inventory adapter remain separate substrate tools.

`examples/server-priced-order-schema.json`, `server-priced-order-seed.json` and
`server-priced-order.json` extend this to stored-price reads, checked line/order totals and
new-row identity binding inside one private atomic context. Use the same create/atomic commands
with these files. Six stored-price calls, their failure branches and final state also agree with
ordinary SQLite/PG transactions; PG executes one server-side function per whole call. Missing stock rolls back every staged entity before the condition fallback;
allocation/resource errors preserve explicit write outcomes.

Ordinary `create` uses the 32 MiB-cache transactional B-tree pager with page reuse and resumable
learned covering projections. `create-btree` is an explicit alias; `create-legacy` keeps the old
WAL/tile format available, and opening an existing instance preserves its format.
Session controls `--ram-budget=BYTES`, `--no-disk-adaptation` and `--no-adaptation` separate the
mechanisms for measurement. `--disk-policy=cost|work` and
`--group-policy=adaptive|ready|fixed16` select the experimental controllers and fixed controls.
[Architecture and cost boundaries](docs/6_ARCHITECTURE.md) explain
the two backends; [ticket 95](.scratch/95-windows-calibration/issues.md) records native resource
and kill/reopen evidence.

Send `{"op":"inspect"}` to a session. The result's `adaptation.indexed_reads` counts RAM
hits, including those while a persistent layout is under construction. Check
`physical.ready`, `physical.rows_built`, `physical.covering_reads` and each read's
`work.<block>.access_path`. In a [default session](.scratch/2026-12-16-reuse/logs/counters.out)
read 5 used RAM and read 43 used a covering layout. The RAM hit count stayed at 38.

For short-lived data try `--no-disk-adaptation` on fresh instances. Across
[16 sessions](.scratch/2026-12-16-reuse/issues.md) serving 4,096 reads, the default
won five of six pairs at roughly twice the file length. One long session showed
no consistent gain. For [steady arrivals](.scratch/2026-12-16-capacity/issues.md),
submit already available requests together when the failure semantics fit.

```powershell
Set-ExecutionPolicy -Scope Process Bypass
. ./scripts/windows-dev-env.ps1
cargo --config .scratch/94-native-platform/cargo-mirror.toml build --locked --offline --release --bin flashdb-db --bin flashdb-session
$instance = Join-Path $env:TEMP ('flashdb-order-' + [guid]::NewGuid().ToString('N'))
.\target\release\flashdb-db.exe create $instance examples/server-priced-order-schema.json
.\target\release\flashdb-db.exe atomic $instance examples/server-priced-order-seed.json
.\target\release\flashdb-db.exe atomic $instance examples/server-priced-order.json
.\target\release\flashdb-db.exe atomic $instance examples/cancel-priced-order.json
'{"op":"inspect"}' | .\target\release\flashdb-session.exe $instance
```
`cancel-priced-order.json` reads the stored order lines, restores repeated-product stock and
deletes the children and order in one atomic call. `read_many.max_rows` asserts a complete set;
an oversized set is rejected without any committed changes.


```powershell
uv run --project harness --frozen python .scratch/94-native-platform/restore-rust.py
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .scratch/94-native-platform/build-demo.ps1 -Fetch
./target/debug/examples/whole_request.exe .scratch/my-new-demo
./target/debug/flashdb-query.exe .scratch/my-new-demo examples/order-summary.json --explain
```

Use a fresh demo directory: the example refuses to replace an existing instance. It checks
that results survive checkpoint/publication and reopen. Read semantics and limits are in
[the interface contract](docs/7_INTERFACE.md); [the request](examples/order-summary.json) and
[data](examples/order-summary-data.json) are shared by the three-engine comparator. The supported stored-value programs, ordered/covering representations and ready-call adaptation
are implemented; arbitrary mixed DAGs, online schema evolution, cascades and multi-writer
operation remain outside this version. Net-benefit/capacity assessment is still in progress.

## Historical substrate smoke

From a clean clone, with Rust 1.98.1. The build lines pin the crate source to the aliyun mirror and pass `--offline`, which is the hermetic form the repository's own runners use — no network, no dependence on host cargo config:

```sh
cargo --config 'source.crates-io.replace-with="aliyun"' \
      --config 'source.aliyun.registry="sparse+https://mirrors.aliyun.com/crates.io-index/"' \
      build --workspace --offline
./target/debug/flashdb-scale seed /tmp/flashdb-demo.db 20000 500 256
./target/debug/flashdb-scale verify /tmp/flashdb-demo.db 20000
./target/debug/flashdb-scale checkpoint /tmp/flashdb-demo.db
./target/debug/flashdb-scale tileinfo /tmp/flashdb-demo.db
```

The last four lines print, on the measured box (abridged: `...` marks omitted fields):

```
phase=seed ok=true docs=20000 csn=40 ... write_amplification=1.207 docs_s_cumulative=29385
phase=verify ok=true csn=40 docs_a=10000 docs_b=10000 probes=40 gets=40 scans=6
phase=checkpoint ok=true csn_before=40 published=true csn=40 tiles=1 serving_memtable_entries=0
phase=tileinfo tile=tile-40.tile bytes=7033309 cutoff=40 entries=40000 page_size=4096 bloom_len=50024 dir_len=72468 fences=99 ...
```

That is a WAL-backed seed, a read-back verification, a memtable→tile publish through the durable manifest, and the tile's own format report. Every number above is the command's output, not a measurement of anything else. `seed` refuses a directory that already has a WAL, so remove `/tmp/flashdb-demo.db` before re-running.

What the cargo line cannot rebuild: the crates themselves. `--offline` never fetches, so the cache must already hold them; on a cache that has never fetched them, drop `--offline` and the same pinned form resolves its dependencies from the mirror (verified with an empty `CARGO_HOME`: the workspace builds). It also builds neither the Python harness environment (`cd harness && uv run --with pytest pytest`, which needs `uv`), nor the discarded measurement instances and pre-seeded snapshots, nor the device calibration (needs `fio` and an idle NVMe).

## Legacy substrate and experiment tools

Every item names the code path or the test that pins it.

- **Storage substrate:** versioned `P`/`U`/`R` keys ordered by commit sequence number (`engine/src/keys.rs`), a CRC-framed WAL whose torn tail is cut and whose CRC-bad frame fails closed (`engine/src/wal.rs`), and per-block atomic commit.
- **Durability:** one `fdatasync` per commit group on a background worker bounded by `MAX_PENDING_BARRIERS = 64` (`engine/src/engine.rs:44`; `engine/tests/group_commit.rs`, `engine/tests/batch_commit.rs`). Uniqueness is checked per request at publish, not at validate time (`engine/tests/request_commit.rs`, `engine/tests/constraints.rs`).
- **Tiles:** the `FDBTILE3` file format — page-sized, CRC-checked data blocks (4 KiB–64 KiB per tile, 4 KiB default), a CRC-protected fence directory kept on disk, a sparse in-RAM index holding one reference per *directory block*, an optional bloom section, superblock and trailer (`engine/src/tile.rs`; `engine/tests/tile_format.rs`, `engine/tests/tile_layout.rs`, `engine/tests/tile_read.rs`).
- **Manifest:** an A/B root that chains continuation pages, so `MAX_TILES = 4096` active tiles fit; a torn page falls back to the older valid one and a malformed chain fails closed (`engine/src/manifest.rs`; `engine/tests/manifest_engine.rs`, `engine/tests/partitioned_publish_cap.rs`).
- **Maintenance calls:** `maybe_checkpoint(max_wal_bytes)` publishes the memtable, `rotate_wal(max_wal_bytes)` retires a fully published WAL onto a fresh segment named in the manifest, `maybe_compact_shape` merges bounded runs under one of three shapes with a per-region `merge_min_tiles` trigger, and `compact()` collapses the whole active list into one tile on request (`engine/src/engine.rs`, `engine/src/wal.rs`; `engine/tests/multi_tile.rs`, `engine/tests/region_compaction.rs`, `engine/tests/merge_threshold.rs`).
- **Legacy specialized secondary path:** `order_no → handles` for `P|StockMovement`, with a durable base and RAM delta built from the merged view. Inventory finds use complete bounded candidate sets only at current coverage; stale/over-wide sets scan. The older single-handle hint remains for legacy callers (`index.rs`, `request.rs`; `order_no_index.rs`). General catalog reads separately learn bounded paths in `adaptive.rs`.
- **Learner surface:** per-region `page_size`, per-region `merge_min_tiles` and the `index_order_no` flag, injected as a JSON policy file and re-read per window (`engine/src/engine.rs` — `LayoutPolicy`; `harness/flashdb_harness/layout_learner.py`). The policy is not persisted: it affects only new tiles and future merges, and a reader honours each tile's stored page size.
- **Workload harness:** a deterministic inventory generator (SplitMix64, integer Zipf) with byte-frozen JSONL fixtures (`harness/flashdb_harness/generator.py`; `harness/tests/fixtures/`), and an open-loop pacer that issues requests at a declared rate and reports per-request service latency and schedule lag (`engine/src/bin/flashdb-load.rs`).

## Implementation boundaries

Each absence is a limit with a consequence, not a missing feature nobody needs yet.

- **No power-loss proof.** A complete CRC-bad frame fails closed instead of truncating, which does not distinguish an externally truncated acknowledged write from an incomplete unacknowledged tail; the external run's record carries only the declared setting (`flashdb --group-requests 64`), with no observed durability field (`.scratch/82-controlled-m1/runs/b1/rung-200/run-flashdb-declared.json`; `docs/9_IMPLEMENTATION.md` row `PLAN-powerloss-durability`).
- **No bounded recovery or RAM claim.** Open streams every active tile and verifies it against the retained WAL, so open time is linear in the data, and the peak during that verification is bounded by the retained WAL suffix rather than by a target (`engine/src/engine.rs` — `open_impl`; its comment records an 88 MB open-time peak on a 118 MB instance).
- **Background maintenance remains unfinished.** The catalog-backed Database performs foreground checkpoint/WAL rotation before the next write group at a default 64 MiB retained-WAL trigger, with bounded overshoot. This is not an RSS cap or a latency guarantee. Automatic compaction/orphan cleanup remain absent; raw Engine callers still own all maintenance thresholds.
- **The full mixed request graph is unfinished.** `query.rs`, `model.rs` and `program.rs` execute general dependent reads and typed multi-line atomic programs with optional returning reads. Stored-value/identity binding, checked integer accumulation and optional final-state references are implemented. General mixed DAGs, aggregate operators, online schema evolution, reference cascades and a client outcome journal remain absent. The older four join workloads have not been rerun through this API.
- **No multi-node operation, no second writer.** One process, one directory, one writer.
- **No persisted layout policy.** Reopening an instance with different flags serves existing tiles correctly only because each tile carries its own page size; region mode and the policy table are not durable (`docs/9_IMPLEMENTATION.md` row `PLAN-encoding-not-persisted`).

## Architecture

One process owns one directory. It recovers from its own WAL, reads an A/B manifest that names the live
segment and the active tiles. The catalog-backed API serves typed programs and dependent reads;
the older inventory benchmark retains its fixed adapter. Writes land in a memtable and are made durable
by a background `fdatasync` worker per commit group; a checkpoint publishes the memtable as a tile in the
`FDBTILE3` format and chains it into the manifest; rotation retires a fully published WAL onto a fresh
segment. Nothing is maintained in the background except that barrier — checkpoint, rotate and merge are
calls the driver makes on its own byte thresholds. The learned axis sits beside the request path: a policy
file (per-region `page_size`, `merge_min_tiles`, `index_order_no`) is re-read per window by the driver and
reaches the engine as `LayoutPolicy`, and the derived `order_no → handle` index is built off the request
path from the merged memtable+tile view, consulted only as a hint, and rebuilt at every open.

```
engine/               Rust crate: engine, logical API and native binaries
  src/lib.rs          crate root; Engine, the request path, per-block commit
  src/request.rs      the one block graph the adapter accepts (cust → take)
  src/query.rs        bounded general read DAG and common result executor
  src/model.rs        persisted typed catalog, atomic mutations, batches and WAL maintenance
  src/program.rs      shared parameters and bounded whole-intent expansion
  src/adaptive.rs     observed-work admission and maintained disposable secondary paths
  src/keys.rs         versioned P/U/R keys ordered by commit sequence number
  src/wal.rs          CRC-framed write-ahead log, torn-tail cut, fail-closed on a bad frame
  src/memtable.rs     serving memtable and the merged memtable+tile view
  src/tile.rs         FDBTILE3: pages, fence directory, sparse index, bloom, superblock, trailer
  src/manifest.rs     A/B root manifest chaining continuation pages (MAX_TILES = 4096)
  src/index.rs        derived order_no → handle, durable base + RAM delta
  src/readahead.rs    startup scan warm and the read-ahead warner
  src/bin/            flashdb-scale (seed/verify/checkpoint/tileinfo), flashdb-load, flashdb-replay
  tests/              the integration tests that pin each claim above
harness/              Python: deterministic inventory generator, open-loop pacer, KPI instruments, scoring
scripts/              the M1/M5 runs and their scorers, plus check-docs.py
bench/                nvme-bench, 0a-redo.sh and learned-covering/ — the device calibration the
                      numbers are conditioned on, and the timing script the learned-arm figures use
docs/                 the numbered doc base: one question per level, in reading order
.scratch/             the measurement record — one directory per ticket; most carry an issues.md
inbox/, mail/         this node's mailbox and the messages it answered
```

The Python side never links against the engine: `harness/` writes a byte-frozen JSONL trace and a policy
file, `flashdb-load` accepts the trace open-loop at a declared rate and writes one JSON record per window
(rate, service and lag percentiles, bytes, index decisions), and `scripts/` plus the harness's scorers turn
those records into the tables this README quotes. Every number in this file is traceable to one of those
records by path; `docs/6_ARCHITECTURE.md` owns the invariants and the component map, `docs/7_INTERFACE.md`
the contracts, `docs/8_DETAIL.md` the internals.

## Status of the thesis

The thesis is that a learned layout beats a declared one. Two different questions are measured, and only the first is favourable.

- **Learned vs declared, internal, pilot grade** (3 seeds plus one repeat, 12.25x data:memory instance, revision `482e3a1`): the learned arm reaches +41.3% to +50.7% achieved throughput (median +47.6%) against a ~4.0% noise band; adversarial reorganisation stays at a 0.933x median ratio and the win reorganisation at 0.767x; a write spike costs ~8-9% capacity and neither arm recovers. Not the pre-registered 10-seed matrix. Record: `.scratch/STATUS.md` §2.
- **The acceptance, external, lost** (`docs/2_GOAL.md` §0): at 200 rps `flashdb-declared` sustained 3 of 5 paired blocks while sqlite sustained 5 of 5 and **postgres 18.6 (Ubuntu 18.6-3build2)** 5 of 5 — a highest-sustained-level ratio of 0.5x. The postgres version is the one the arm read back from its own running server (`.scratch/82-controlled-m1/runs/b1/rung-200/run-postgres.json`, `postgres_settings.server_version`); any later comparison states the version it measured, because this box's postgres changes and a claim inherited from another version is not a measurement. The low-load non-inferiority gate passed with a deficit of 1.001 and the initial-policy gate passed; the 3x superiority gate is withdrawn as structurally unpassable for any pair at one offered level. Record: `.scratch/82-controlled-m1/report.md` §5 and `report.json`, at revision `51c69f3`.
- **That 3 of 5 is rule-invariant, not a provisional reading.** Re-read under the decided lag-only rule (`sustained_primary`, `docs/2_GOAL.md` §1), **0 of 45** saved block rows and **0 of 47** saved arm-runs change verdict, because no M1 window file was ever scored with a service ceiling (`"service_ceiling_us": null` in all 45) — recompute with `.scratch/87-m1-decided-rule/run.sh`. The loss therefore stands under either rule; a service ceiling switched on counterfactually flips 38 of 45 rows and cannot rank the arms, since the device's own fsync p99 (9,821 us) is inside the ceiling.

The loss is attributed to a defect rather than to the thesis: the derived `order_no` index was built from tiles only, so on that workload, whose movements were still in the memtable, it held 0 entries and every scan request paid a 5.6 MB full scan (`docs/9_IMPLEMENTATION.md` row `T-83`; `.scratch/83-index-probe/issues.md`). The index is built from the merged view at `8640a80`, bound by `engine/tests/order_no_index.rs`, and the defect is now **measured as work per request** rather than argued (`.scratch/84-index-defect-mechanism/issues.md`): on a rebuilt append-heavy instance of the M1 record's shape (156 tiles, 2,785 movements in the serving memtable, 188 scan requests) the index holds **2,785 entries for 2,785 rows** where the pre-fix build held **0**; **0 of 188** scan requests enter the merged scan (188 index consultations, 188 cross-checked point probes, the same 188 answers); and tile bytes per scan request fall from **616,428** to **0** while the rows are memtable-resident or **4,218** once they are tile-resident — at the record's 0.047 scan mix, **42,240 → 13,466** read bytes per request against the predicted 43,298 → 13,460 (`docs/6_ARCHITECTURE.md` §7 fix #1; the *after* figure hits to 0.05%, the *before* figure sits 2.4% low because the rebuilt tiles' block fill is 3,951 B against the record's 4,096 B). `engine/tests/index_defect_mechanism.rs` binds that and fails on pre-fix code with `left: 0, right: 2785`.

The 200 rps comparison is **unmeasured.** It is the one part of the claim that needs a quiet box; the window is granted on a trigger (`uptime` reading loadavg under 2 for one minute, no other agent writing in the tree) and no paired block has run yet, so this repository claims **no throughput number** for the fix: what stands is the work-per-request measurement above and the internal learner result below. It must not be re-run under foreign load — the twelve `.scratch/83-index-probe/runs/` probe files carry an `# INVALID - do not cite:` first line for exactly that reason, and a contended pair measures the load as much as the engine. Its instrument is `.scratch/89-m3b-paired-200/`: two arms on the same frozen trace, the chain that regenerates the trace and the instance from committed specs, a gate that refuses an arm whose start loadavg is above the trigger, and a digest-verified restore per arm. The gate polled 191 times over 16 minutes on 2026-10-21 without a single reading under 2.0 (min 4.92), so the block is queued and nothing here is timed. A borrowed machine of the same storage class is still the fallback; a laptop is not a substitute, because the 5.6 MB scan is a property of this device. The clause-by-clause state sits in `docs/0_ROADMAP.md` §M3 status (WP-2).

## Develop

Rust 1.98.1, edition 2021; Python 3.12 for the harness. The two `--config` flags pin the crate source to the
aliyun mirror and `--offline` forbids a fetch, which is the hermetic form the repository's own runners use.
The suite measured at revision `24c94f2`: **339 passed, 0 failed, 0 ignored, 27 test binaries, no compiler
warnings**; the harness, measured separately, 210 passed. `--offline` needs a warm cache (an empty
`CARGO_HOME` fails at resolution with `no matching package named serde`), and without the two `--config`
flags cargo resolves against crates.io instead of the mirror.

```sh
cargo --config 'source.crates-io.replace-with="aliyun"' \
      --config 'source.aliyun.registry="sparse+https://mirrors.aliyun.com/crates.io-index/"' \
      build --workspace --offline
cargo --config 'source.crates-io.replace-with="aliyun"' \
      --config 'source.aliyun.registry="sparse+https://mirrors.aliyun.com/crates.io-index/"' \
      test --workspace --offline

cd harness && env -u VIRTUAL_ENV uv run --with pytest pytest -q     # 210 passed
python3 scripts/check-docs.py                     # level names, source tiers, every docs/ reference
```

There is no separate lint or format configuration: the bar is the suite above, compiling without warnings,
and `scripts/check-docs.py` exiting 0. The measurement scripts (`scripts/m1-*.sh`, `scripts/scale-run.sh`,
`scripts/m1-ladder-run.sh`) are not part of that bar — they need the frozen traces, a memory-capped
cgroup, an idle NVMe, and for the postgres arm a container started by
`.scratch/90-m5-postgres-env/postgres-server.sh`; each is documented with its evidence in
`docs/9_IMPLEMENTATION.md`. Every measurement record states the loadavg it started at, and a timing claim
taken under foreign load is invalid rather than approximate — the twelve files marked
`# INVALID - do not cite:` in `.scratch/83-index-probe/runs/` are the measured cost of ignoring that rule.

### Reproducing the learned-covering timing

From a clean clone with Rust and Python 3, no flags, no patched source and no prepared instance — the
script seeds its own instance from `examples/place-order-schema.json` and works in a temp directory:

```sh
cargo build --release --bins
python bench/learned-covering/measure_steady.py
```

On Windows `cargo build --release --bins` works the same way, `python` is the launcher, and the script
finds `target/release` itself; `--bin-dir` overrides it if the binaries live elsewhere. It takes about
two minutes, prints per-round and pooled percentiles for both arms plus the read at which the learned
arm's cumulative client time overtakes the unlearned one, and writes `steady.json` into its scratch
directory. `--rounds`, `--reads`, `--rows` and `--work` change the run; the defaults are the ones the
numbers in [the interface contract](docs/7_INTERFACE.md) came from. Nothing in `engine/` is rebuilt or
relinked differently from any other `cargo build`.

`python bench/learned-covering/probe_scope.py` answers the adjacent questions on the same instance:
whether the learned projection is reused by another literal of the same shape and by a narrower
`select` or `limit`, whether it survives reopen and interleaved updates, and what a non-selective
filter does; `python bench/learned-covering/probe_crash.py` does the same after killing the session
process instead of closing it. `python bench/learned-covering/probe_reject.py` isolates the last and prints
a read path plus the `physical.*` counters every ten reads. Its output is where the scope notes in
[the interface contract](docs/7_INTERFACE.md) come from. Neither script changes a default or touches
`engine/`.

## Documentation

The docs are filed by level: the lower the number, the closer the file sits to *why* rather than *how*,
and each file owns one level only. Read them in this order.

| File | Purpose |
|---|---|
| `docs/1_PROBLEM.md` | Why the work is worth doing: the thesis, and what prior art already covers. |
| `docs/2_GOAL.md` | The bar: the external comparison, the KPI ladder, the internal objective, scope in and out of v0. |
| `docs/5_PRODUCT.md` | The learner: what it controls, how a promotion is funded and proven, and the forks still open. |
| `docs/6_ARCHITECTURE.md` | Invariants, the component map, and the measured external gap attributed to a phase. |
| `docs/7_INTERFACE.md` | The four contracts: logical model, transaction model, durability and failure, layout. |
| `docs/8_DETAIL.md` | The engine inside: keyspace, commit, tiles, compaction, manifest, recovery. |
| `docs/9_IMPLEMENTATION.md` | Workloads and harness, build order, claim→producer evidence, and the open-item inventory. |
| `docs/0_ROADMAP.md` | Milestones, gates, work packages with owners and acceptance, and the decisions in force. |
| `docs/0_STAGING.md` | Information between its arrival and its home; nothing stays here once it has one. |
| `docs/glossary.md` | Terms, each naming the level file that owns its meaning. |

`scripts/check-docs.py` decides three standing properties in one command: level filenames, the
source-tier zoning inside each file, and every `docs/` reference resolving. Its fourth check — no line
of the doc base lost in a move — is the 2026 doc migration's own acceptance, run once with
`--only preserved` against the pre-migration commit; a plain run skips it
(`scripts/check-docs.py:226`, `todo = [args.only] if args.only else [c for c in checks if c != "preserved"]`).

Reference target: one NVMe and data:RAM ≥20:1 in a cgroup-limited experiment (for example 200 GB / 8 GB).

## Roadmap

**Implemented** — the engine and everything the thesis is currently judged on:

- Log-structured substrate with a torn-tail-tolerant WAL, A/B manifest, `FDBTILE3` tiles and per-block
  atomic commit; group commit with one `fdatasync` per group.
- The learned axis: a per-region policy surface (page size, merge threshold, derived-index flag) reloaded
  per window, and a durable-base + RAM-delta `order_no` index built from the merged memtable+tile view.
- The internal learner result at pilot grade: T1 (throughput) and T3 (drift recovery) supported, T2
  (reorganisation cost) supported, T4 (write-spike recovery) **not** supported.
- The external baseline scoreboard measured and lost, the gap attributed to a defect by ticket, and the
  fix measured as work per request rather than argued.
- The workload harness (deterministic generator with byte-frozen fixtures, open-loop pacer, KPI
  instruments, scoring), the level-filed doc base, and `scripts/check-docs.py` as its standing check.

**Planned** — in dependency order, from `docs/0_ROADMAP.md`:

- **M5 — the fair three-arm re-run.** The one part of the claim that needs a quiet box: 200 rps against
  sqlite and postgres on the same frozen trace, with every efficiency instrument wired. Held, not idle:
  the instrument, the regeneration chain and a loadavg gate that refuses an arm above the trigger are
  written (`.scratch/89-m3b-paired-200/`), the postgres leg now runs from a checked container that
  reports the version it measured, and no throughput number may be claimed before a pair lands.
- **M6 — the pre-registered 10-seed verdict and publication.** T1-T4 at 10 independent seeds on the
  ≥10x instance with the thresholds exactly as pre-registered, reviewed independently and published
  whatever it says.
- Box-free work that can run under load in the meantime: the per-group phase timer that the ~573 ms
  barrier group has no substitute for, and the verdict on WAL preallocation (code half built and
  unit-tested, timing unmeasured).
- Explicitly **not** planned: general L2 co-location, multi-node operation, and a query language wider
  than the one committed block graph — each is a decision in `docs/0_ROADMAP.md`, not a backlog item.

Where this is going: the interesting result is not that a learned layout can be built, it is whether it
can be shown to win on hardware someone else can also buy. The repository is arranged so that a negative
answer is publishable — the loss is already recorded, attributed and partly cured — and so that the
remaining number, once the box is quiet, is read from a record rather than asserted.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md): scope, the checks that must pass, and what a pull request is
expected to carry. Report a problem at <https://github.com/ZisIsNotZis/flashdb/issues>.

## Licence

GNU Affero General Public License v3 — see [LICENSE.md](LICENSE.md).
