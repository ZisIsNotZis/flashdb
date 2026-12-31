**English** | [简体中文](README.zh-CN.md)

<p align="center"><img src="assets/logo.svg" alt="flashdb" width="200"></p>

# flashdb

**项目状态 · 未完成（2026-11-26）**。公开代码和 README 有单机业务请求与从工作负载学习布局的原型；单机效益对照未达标，真实发布来源链仍待验。 独立重建两个平台的交付并核对完整业务事务与布局收益边界。

*A single-node, log-structured document store whose per-region physical layout is learned from the workload rather than declared by the user.*

**Declaring a layout before the data exists is a guess paid for over the life of the instance: page size, merge threshold and whether a secondary index is worth building are all choices an engine normally fixes up front, and a wrong one is invisible until it is expensive. flashdb observes the trace and re-chooses those per region of the keyspace at run time, so the layout can follow the data.**

**The research goal is wider than this engine.** The project studies single-node databases where the user declares nothing physical — not table structure, not access patterns; the longer-horizon vision is that one business request arrives as one database request and the runtime discovers the whole storage architecture online, from real access patterns and data distribution: page size, merge/compaction thresholds, derived indexes, row/column co-location. A further design layer — an agent/advisor that proactively tells the operator what is hot and what the engine cannot fix by itself — is part of the design (`docs/5_PRODUCT.md`) and has no code yet. The product-level ambition is to beat reasonably configured sqlite and postgres end to end, on the same machine, on the same frozen trace, at equal durability.

It is a research prototype whose central claim is under test, not a database to adopt: the comparison it is judged by, on one machine against sqlite and postgres, was lost (see [Status of the thesis](#status-of-the-thesis)).

**Not for:** production data, multi-node deployment, SQL, or any workload other than the committed inventory trace — the request adapter accepts exactly one block graph, `cust → take` (see [What is absent](#what-is-absent)).

## Try it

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

## What it can do now

Every item names the code path or the test that pins it.

- **Storage substrate:** versioned `P`/`U`/`R` keys ordered by commit sequence number (`engine/src/keys.rs`), a CRC-framed WAL whose torn tail is cut and whose CRC-bad frame fails closed (`engine/src/wal.rs`), and per-block atomic commit.
- **Durability:** one `fdatasync` per commit group on a background worker bounded by `MAX_PENDING_BARRIERS = 64` (`engine/src/engine.rs:44`; `engine/tests/group_commit.rs`, `engine/tests/batch_commit.rs`). Uniqueness is checked per request at publish, not at validate time (`engine/tests/request_commit.rs`, `engine/tests/constraints.rs`).
- **Tiles:** the `FDBTILE3` file format — page-sized, CRC-checked data blocks (4 KiB–64 KiB per tile, 4 KiB default), a CRC-protected fence directory kept on disk, a sparse in-RAM index holding one reference per *directory block*, an optional bloom section, superblock and trailer (`engine/src/tile.rs`; `engine/tests/tile_format.rs`, `engine/tests/tile_layout.rs`, `engine/tests/tile_read.rs`).
- **Manifest:** an A/B root that chains continuation pages, so `MAX_TILES = 4096` active tiles fit; a torn page falls back to the older valid one and a malformed chain fails closed (`engine/src/manifest.rs`; `engine/tests/manifest_engine.rs`, `engine/tests/partitioned_publish_cap.rs`).
- **Maintenance calls:** `maybe_checkpoint(max_wal_bytes)` publishes the memtable, `rotate_wal(max_wal_bytes)` retires a fully published WAL onto a fresh segment named in the manifest, `maybe_compact_shape` merges bounded runs under one of three shapes with a per-region `merge_min_tiles` trigger, and `compact()` collapses the whole active list into one tile on request (`engine/src/engine.rs`, `engine/src/wal.rs`; `engine/tests/multi_tile.rs`, `engine/tests/region_compaction.rs`, `engine/tests/merge_threshold.rs`).
- **Learned axis:** a derived `order_no → handle` secondary access path for `P|StockMovement`, built off the request path from the merged memtable+tile view, consulted only as a hint with every hit cross-checked and every miss falling back to the full scan, rebuilt at every open whenever the policy asks for it (`engine/src/index.rs`, `engine/src/bin/flashdb-load.rs`; `engine/tests/order_no_index.rs`).
- **Learner surface:** per-region `page_size`, per-region `merge_min_tiles` and the `index_order_no` flag, injected as a JSON policy file and re-read per window (`engine/src/engine.rs` — `LayoutPolicy`; `harness/flashdb_harness/layout_learner.py`). The policy is not persisted: it affects only new tiles and future merges, and a reader honours each tile's stored page size.
- **Workload harness:** a deterministic inventory generator (SplitMix64, integer Zipf) with byte-frozen JSONL fixtures (`harness/flashdb_harness/generator.py`; `harness/tests/fixtures/`), and an open-loop pacer that issues requests at a declared rate and reports per-request service latency and schedule lag (`engine/src/bin/flashdb-load.rs`).

## What is absent

Each absence is a limit with a consequence, not a missing feature nobody needs yet.

- **No power-loss proof.** A complete CRC-bad frame fails closed instead of truncating, which does not distinguish an externally truncated acknowledged write from an incomplete unacknowledged tail; the external run's record carries only the declared setting (`flashdb --group-requests 64`), with no observed durability field (`.scratch/82-controlled-m1/runs/b1/rung-200/run-flashdb-declared.json`; `docs/9_IMPLEMENTATION.md` row `PLAN-powerloss-durability`).
- **No bounded recovery or RAM claim.** Open streams every active tile and verifies it against the retained WAL, so open time is linear in the data, and the peak during that verification is bounded by the retained WAL suffix rather than by a target (`engine/src/engine.rs` — `open_impl`; its comment records an 88 MB open-time peak on a 118 MB instance).
- **No automatic background maintenance.** `Engine` spawns one thread, the `fdatasync` worker, and the driver may add a read-ahead warner (`engine/src/readahead.rs`); neither checkpoints, rotates or compacts. Those are calls the opening process makes on its own thresholds (`flashdb-load --checkpoint-bytes --rotate-bytes --compact-bytes`), and a process that never calls them keeps one growing WAL and no tiles.
- **No general request API.** `engine/src/request.rs` pins `params` to `sku/loc/qty/email/order_no` and rejects any block graph other than `cust → take`, so a request is one fixed inventory order, not a query language; three of the four join shapes in the workload study have no execution path (`docs/9_IMPLEMENTATION.md` row `PLAN-request-surface`).
- **No multi-node operation, no second writer.** One process, one directory, one writer.
- **No persisted layout policy.** Reopening an instance with different flags serves existing tiles correctly only because each tile carries its own page size; region mode and the policy table are not durable (`docs/9_IMPLEMENTATION.md` row `PLAN-encoding-not-persisted`).
- **No advisor layer.** The agent/advisor that would tell an operator what is hot and what the engine cannot fix is design only (`docs/5_PRODUCT.md`); there is no code for it.

## Architecture

One process owns one directory. It recovers from its own WAL, reads an A/B manifest that names the live
segment and the active tiles, and serves requests through a request adapter that pins exactly one block
graph (`cust → take` over `sku/loc/qty/email/order_no`). Writes land in a memtable and are made durable
by a background `fdatasync` worker per commit group; a checkpoint publishes the memtable as a tile in the
`FDBTILE3` format and chains it into the manifest; rotation retires a fully published WAL onto a fresh
segment. Nothing is maintained in the background except that barrier — checkpoint, rotate and merge are
calls the driver makes on its own byte thresholds. The learned axis sits beside the request path: a policy
file (per-region `page_size`, `merge_min_tiles`, `index_order_no`) is re-read per window by the driver and
reaches the engine as `LayoutPolicy`, and the derived `order_no → handle` index is built off the request
path from the merged memtable+tile view, consulted only as a hint, and rebuilt at every open.

```
engine/               Rust crate: the engine and the three binaries that drive it
  src/lib.rs          crate root; Engine, the request path, per-block commit
  src/request.rs      the one block graph the adapter accepts (cust → take)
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
bench/                nvme-bench and 0a-redo.sh — the device calibration the numbers are conditioned on
docs/                 the numbered doc base: one question per level, in reading order
.scratch/             the measurement record — one directory per ticket, with its issues.md and run.sh
inbox/, mail/         this node's mailbox and the messages it answered
```

The Python side never links against the engine: `harness/` writes a byte-frozen JSONL trace and a policy
file, `flashdb-load` accepts the trace open-loop at a declared rate and writes one JSON record per window
(rate, service and lag percentiles, bytes, index decisions), and `scripts/` plus the harness's scorers turn
those records into the tables this README quotes. Every number in this file is traceable to one of those
records by path; `docs/6_ARCHITECTURE.md` owns the invariants and the component map, `docs/7_INTERFACE.md`
the contracts, `docs/8_DETAIL.md` the internals.

## Status of the thesis

The repository's own criterion prices the claim against **two** controls — `flashdb-declared` and `flashdb-static-derived`, a layout derived offline from the trace and never adapted (`docs/9_IMPLEMENTATION.md` §Baselines; the kill criterion is `docs/1_PROBLEM.md` §The claim, demoted). Measured, only the first control is beaten comfortably; against the second the learned arm is a tie.

- **Learned vs declared, internal, pilot grade** (3 seeds plus one repeat, 12.25x data:memory instance, revision `482e3a1`): the learned arm reaches +41.3% to +50.7% achieved throughput (median +47.6%) against a ~4.0% noise band — but the same four runs carry the `static-derived` control, and against it the gain is ≈0: achieved throughput learned 106-107 rps vs static-derived 105-107 rps vs declared 71-75 rps (`.scratch/79-final-eval/{42,42r,43,44}.json`). Whether the kill criterion is triggered on that data has not been adjudicated. Adversarial reorganisation stays at a 0.933x median ratio and the win reorganisation at 0.767x; a write spike costs ~8-9% capacity and neither arm recovers. Not the pre-registered 10-seed matrix. Record: `.scratch/STATUS.md` §2.
- **The acceptance, external, lost** (`docs/2_GOAL.md` §0): at 200 rps `flashdb-declared` sustained 3 of 5 paired blocks while sqlite sustained 5 of 5 and **postgres 18.6 (Ubuntu 18.6-3build2)** 5 of 5 — a highest-sustained-level ratio of 0.5x. **That flashdb arm is the declared control**: its policy requests no derived index (`regions:{}`) and no learned arm was wired (report §8), so the loss is the control's, not the indexed product arm's, and the product arm's external comparison has never been run. The postgres version is the one the arm read back from its own running server (`.scratch/82-controlled-m1/runs/b1/rung-200/run-postgres.json`, `postgres_settings.server_version`); any later comparison states the version it measured, because this box's postgres changes and a claim inherited from another version is not a measurement. The low-load non-inferiority gate passed with a deficit of 1.001 and the initial-policy gate passed; the 3x superiority gate is withdrawn as structurally unpassable for any pair at one offered level. Record: `.scratch/82-controlled-m1/report.md` §5 and `report.json`, at revision `51c69f3`.
- **That 3 of 5 is rule-invariant, not a provisional reading.** Re-read under the decided lag-only rule (`sustained_primary`, `docs/2_GOAL.md` §1), **0 of 45** saved block rows and **0 of 47** saved arm-runs change verdict, because no M1 window file was ever scored with a service ceiling (`"service_ceiling_us": null` in all 45) — recompute with `.scratch/87-m1-decided-rule/run.sh`. The loss therefore stands under either rule; a service ceiling switched on counterfactually flips 38 of 45 rows and cannot rank the arms, since the device's own fsync p99 (9,821 us) is inside the ceiling.

The loss is the declared control's, and it separates into two facts. The declared policy requests no derived index, so its movement scans are full scans by design; and a probe with the index requested found the builder read tiles only, so it held 0 entries on that workload, whose movements were still in the memtable — every scan request paid a 5.6 MB full scan even in the indexed configuration (`docs/9_IMPLEMENTATION.md` row `T-83`; `.scratch/83-index-probe/issues.md`). The index is built from the merged view at `8640a80`, bound by `engine/tests/order_no_index.rs`, and the defect is now **measured as work per request** rather than argued (`.scratch/84-index-defect-mechanism/issues.md`): on a rebuilt append-heavy instance of the M1 record's shape (156 tiles, 2,785 movements in the serving memtable, 188 scan requests) the index holds **2,785 entries for 2,785 rows** where the pre-fix build held **0**; **0 of 188** scan requests enter the merged scan (188 index consultations, 188 cross-checked point probes, the same 188 answers); and tile bytes per scan request fall from **616,428** to **0** while the rows are memtable-resident or **4,218** once they are tile-resident — at the record's 0.047 scan mix, **42,240 → 13,466** read bytes per request against the predicted 43,298 → 13,460 (`docs/6_ARCHITECTURE.md` §7 fix #1; the *after* figure hits to 0.05%, the *before* figure sits 2.4% low because the rebuilt tiles' block fill is 3,951 B against the record's 4,096 B). `engine/tests/index_defect_mechanism.rs` binds that and fails on pre-fix code with `left: 0, right: 2785`.

The 200 rps comparison is **unmeasured.** It is the one part of the claim that needs a quiet box; the window is granted on a trigger (`uptime` reading loadavg under 2 for one minute, no other agent writing in the tree) and no complete pair has run, so this repository claims **no throughput number** for the fix: what stands is the work-per-request measurement above and the internal learner result below. It must not be re-run under foreign load — the twelve `.scratch/83-index-probe/runs/` probe files carry an `# INVALID - do not cite:` first line for exactly that reason, and a contended pair measures the load as much as the engine. Its instrument is `.scratch/89-m3b-paired-200/`: two arms on the same frozen trace, the chain that regenerates the trace and the instance from committed specs, a gate that refuses an arm whose start loadavg is above the trigger, and a digest-verified restore per arm. Two attempts stand: on 2026-10-21 the gate polled 191 times over 16 minutes without a single reading under 2.0 (min 4.92); on 2026-10-27 it held for one minute (0.87 at 15:30), the first pair ran inside it (0.88 / 1.63), then the box carried 2.15-6.75 and the remaining nine blocks were refused and marked invalid, and an evening re-run found loadavg 13-18 and never opened. A borrowed machine of the same storage class is still the fallback; a laptop is not a substitute, because the 5.6 MB scan is a property of this device. The clause-by-clause state sits in `docs/0_ROADMAP.md` §M3 status (WP-2).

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

`scripts/check-docs.py` decides the four structural properties in one command: level filenames, the
source-tier zoning inside each file, every `docs/` reference resolving, and no line of the doc base
lost in a move.

Reference target: one NVMe and data:RAM ≥20:1 in a cgroup-limited experiment (for example 200 GB / 8 GB).

## Roadmap

**Implemented** — the engine and everything the thesis is currently judged on:

- Log-structured substrate with a torn-tail-tolerant WAL, A/B manifest, `FDBTILE3` tiles and per-block
  atomic commit; group commit with one `fdatasync` per group.
- The learned axis: a per-region policy surface (page size, merge threshold, derived-index flag) reloaded
  per window, and a durable-base + RAM-delta `order_no` index built from the merged memtable+tile view.
- The internal learner result at pilot grade: T2 (reorganisation cost) and T3 supported; T4
  (write-spike recovery) **not** supported; T1 reads SUPPORTED only in the lag-only aggregate of
  `.scratch/STATUS.md` §2 — the pre-registered double-ceiling mechanism judged it
  **NOT-MEASURABLE** (all 96 win/adversarial rung-arm rows `sustained=false`,
  `docs/9_IMPLEMENTATION.md` row `PLAN-ceiling-reconciliation`).
- The external baseline scoreboard measured and lost, the gap attributed to a defect by ticket, and the
  fix measured as work per request rather than argued.
- The workload harness (deterministic generator with byte-frozen fixtures, open-loop pacer, KPI
  instruments, scoring), the level-filed doc base, and `scripts/check-docs.py` as its standing check.

**Planned** — in dependency order, from `docs/0_ROADMAP.md`:

- **M5 — the fair three-arm re-run.** The one part of the claim that needs a quiet box: 200 rps against
  sqlite and postgres on the same frozen trace, with every efficiency instrument wired. Held, not idle:
  the instrument, the regeneration chain and a loadavg gate that refuses an arm above the trigger are
  written (`.scratch/89-m3b-paired-200/`), the postgres leg runs at the M1 version (18.6) from the
  user-space extraction that survived the container's disappearance, reports the version it measured,
  and no throughput number may be claimed before a pair lands.
- **M6 — the pre-registered 10-seed verdict and publication.** T1-T4 at 10 independent seeds on the
  ≥10x instance with the thresholds exactly as pre-registered, reviewed independently and published
  whatever it says.
- Box-free work completed under load: the per-group timer now carries the **barrier queue wait**, so
the ~0.5 s stall splits with no residual; it is a FIFO of slow device `fdatasync`s amplified by one
barrier per request, and WAL preallocation was tested and **rejected** as its cause. The postgres leg
now runs on the surviving 18.6 cluster. The next code lever is the barrier count (grouping), which
must apply the same group cap to every arm or it breaks equal durability.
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
