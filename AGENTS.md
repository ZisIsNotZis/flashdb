# flashdb — what this project is

flashdb is a single-node database **research project**. Its thesis: physical layout — page size,
merge/compaction thresholds, whether a derived index is worth building, how rows and columns are
co-located — should not be declared by the user up front. The user describes only the **logical
schema** (the longer-horizon vision goes further: one business request = one database request, with
no schema or access-pattern declaration at all), and the runtime **learns the storage architecture
online from real access patterns and data distribution**. A further design layer — an
agent/advisor that proactively tells the operator what is hot and what the engine cannot fix by
itself — is part of the design (`docs/5_PRODUCT.md`); it has no code yet. The product-level
ambition is to win, end to end on the same machine against the same frozen trace at equal
durability, against reasonably configured sqlite and postgres.

## Core scope

- **Schema-only interface**: no DDL, no promise of physical layout; every intermediate layout state
  is servable, so a layout is a materialized view over logical data, maintained incrementally, never
  a migration project.
- **One business request = one database request**: the unit of pattern learning and of cost
  attribution (atomicity is per block, not per request — `docs/6_ARCHITECTURE.md` I5/I6).
- **Storage architecture learned at run time**, including derived/redundant layout (secondary
  indexes, per-region tuning).
- **Business-facing performance**, judged by sustained throughput under a latency ceiling.
- **Comparison against reasonable alternatives**, which the repo operationalises as three internal
  arms — `flashdb-declared`, `flashdb-learned`, `flashdb-static-derived` (a layout derived offline
  from the trace) — plus external sqlite and postgres baselines at equal durability.
- Non-goals: multi-node operation and replication, SQL or a text query language, interactive
  multi-round transactions, general-engine parity.

## Design philosophy and invariants

Thirteen invariants (I1–I13) are listed in `docs/6_ARCHITECTURE.md`; the load-bearing one is
**I2: a bad layout may be slow, never wrong** — correctness may never depend on a layout being
current, and every derived structure is an accelerator whose absence degrades speed only. Two more
shape everything else: no learning or optimization runs on a request's critical path (I4 — analysis
is off-path and scheduled into quiet windows), and every promotion is funded, proven and rollback-able
(I11). Measurement discipline is part of the design: every number carries its conditions
(revision, corpus hash, memory cap, durability setting, device floor); a timing reading taken under
foreign load is invalid, not approximate; and a gap is attributed to *not learned enough*, *defect*,
or *architecture* before anything is tuned (`docs/9_IMPLEMENTATION.md` §Gap attribution). The
readings that compare against sqlite and postgres require a quiet box — loadavg under 2 for one
minute — and a lost or contended arm is refused rather than reported.

## Actual status — the summary, not the definition

What exists is a working single-node engine (WAL, tiles, manifest, group commit, a per-region
learned-layout surface and one derived index) plus a measurement harness, evaluated at pilot grade
on one frozen 30,000-document inventory trace. The implementation is **narrower than the design**:
the request adapter accepts exactly one fixed block graph (`cust → take`), the learner searches six
candidates per region on three axes, the advisor layer is design only, there is no automatic
background maintenance, no persisted layout policy, and no power-loss correctness proof.

The measured record, honestly read:

- **Learned vs declared**: +41.3% to +50.7% achieved throughput (median +47.6%), pilot grade.
- **Learned vs `static-derived`** — the baseline the project's own kill criterion
  (`docs/1_PROBLEM.md` §The claim, demoted) names: a **tie** (learned 106–107 rps vs static-derived
  105–107 rps against declared 71–75 rps, `.scratch/79-final-eval/`). Whether the kill criterion is
  triggered on that data has not been adjudicated.
- **External (M1)**: the comparison against sqlite and postgres was **lost** — but by the
  *declared control arm*, which had no learner wired; the product arm's external comparison has
  never been run.
- Pre-registered T1 is **NOT-MEASURABLE** under the double-ceiling mechanism (it reads SUPPORTED
  only in the lag-only aggregate of `.scratch/STATUS.md` §2); T4 (write-spike recovery) is
  **not** supported.

Full numbers, commands and evidence pointers live in `README.md` / `README.zh-CN.md` and
`docs/9_IMPLEMENTATION.md`; do not restate them from memory.

## Where things are

- **Project state, milestones, decisions in force** → `README.md` (status header) and
  `docs/0_ROADMAP.md`.
- **Claim → evidence mapping, open items** → `docs/9_IMPLEMENTATION.md`.
- **A measured ticket** → `.scratch/<nn>-<slug>/`: `issues.md` (what was measured, and what was
  not), `run.sh` (how to reproduce it), `logs/` and run records. Ticket 79 is the final pilot-grade
  evaluation; 82 the external M1 scoreboard; 84 the index-defect mechanism; 89 the paired-200
  instrument waiting on a quiet window. `.scratch/STATUS.md` and `.scratch/active-work.md` carry a
  supersession banner: they are a measurement record the roadmap cites, not current state.
  Files whose first line is `# INVALID - do not cite:` (`.scratch/83-index-probe/runs/*`) were
  taken under foreign load and are not evidence.
- **Code**: `engine/` (Rust — request path `engine/src/request.rs`, derived index
  `engine/src/index.rs`, driver `engine/src/bin/flashdb-load.rs`), `harness/` (Python),
  `scripts/` (measurement runs and scorers).
- **Docs map**: `docs/1_PROBLEM.md` why the work is worth doing and what prior art covers →
  `docs/2_GOAL.md` the bar and scope → `docs/5_PRODUCT.md` the learner and the advisor design →
  `docs/6_ARCHITECTURE.md` invariants and component map → `docs/7_INTERFACE.md` contracts →
  `docs/8_DETAIL.md` engine internals → `docs/9_IMPLEMENTATION.md` evidence → `docs/0_ROADMAP.md`
  milestones. Lower level number = closer to *why*.

## Working here

Do not claim work as done that the records say is open; every measured statement should cite its
ticket directory and revision. Do not delete or "fix" files marked INVALID — they document the cost
of ignoring the quiet-window rule. Do not edit code, tests or `.scratch` data as part of a
documentation task, and keep new facts at their owning level rather than inventing new files.