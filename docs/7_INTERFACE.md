# CONFIRMED

These first sections define the executable v0 interface. Historical design contracts retained
in the source repository are marked separately and do not add operations, retry guarantees
or service classes to this API.

## Physical backend policy (2026-11-13)

`Database::create(directory, schema)` and `flashdb-db create <instance-dir> <schema.json>`
use the transactional B-tree pager with a 32 MiB cache and page reuse. The choice rests on bounded
growth/recovery evidence, not a claimed speed win. `create-btree` remains an explicit alias;
`Database::create_with_backend(..., StorageBackend::Legacy)` and CLI `create-legacy` retain the
WAL/tile compatibility and experiment path. Existing directories keep their format. Open detects the format; a directory containing both formats is an error. The business
request has no physical backend or layout syntax. `storage_backend()` and maintenance diagnostics
identify the implementation; B-tree checkpoint is already satisfied by durable group commits and
does not report fictitious legacy WAL rotations.

`flashdb-session` additionally accepts `--ram-budget=BYTES` (0..1 GiB),
`--no-disk-adaptation` and `--no-adaptation`. These instance controls support resource selection
and independent mechanism comparisons. They do not change unique constraints or ordinary unique
planning. `inspect` includes `physical` diagnostics for B-tree projections. Read work includes
per-block elapsed nanoseconds; physical build and commit costs appear separately and must also be
charged when measuring request latency. Whole authoritative group commit time is observed, not
claimed to be the marginal cost of an optional layout.

`configure_disk_policy(DiskPolicy::Cost)` / session `--disk-policy=cost` opts into
observed-cost admission and bounded investment credit. The fixed observed-work rule remains
the default and is selectable with `--disk-policy=work` for comparison. Cost mode measures
unknown native commit cost with a changed advisory record, uses observed source/entry/commit
work to forecast construction, resets stale rent when a better ordinary path appears, and
charges construction and maintenance against bounded credit. Layouts admitted under Cost that
stay unused or measure slower can retire; failed/refused patterns back off with bounded
history. No correctness decision depends on these forecasts. Cost evidence is local to OS/architecture/build/machine identity;
foreign cost evidence is discarded while valid physical data remains usable by Work control.
Explicitly selecting Cost keeps layouts without compatible investment evidence (including
Work-built and migrated layouts) serving on the data they already wrote, under the same
accounting they had under Work control, rather than retiring them. Retiring them was a one-way
loss at a documented option: on shapes where an ordinary path answers first, observed rent
never reaches the admission bound, so the layout could not be bought back after being thrown
away. Only layouts admitted under Cost carry credit, so a layout
inherited from Work is not evicted by cost credit exhaustion; it remains bounded by the build
budget and `MAX_SPECS`. Ordinary point/primary reads alone do not trigger an unknown-cost
probe. Decoded/projected byte counters are logical work, not physical device or OS-cache
traffic. This policy has functional
lifecycle proof; full net-benefit comparisons remain pending, so it is not the default.

Cost defaults to optimistic admission once a qualifying shape repeats and a price is
available. To test deferred admission, set `FLASHDB_COST_ARM=deferred` before starting
`flashdb-session` with `--disk-policy=cost`. This process-wide experimental setting waits
for five qualifying scans of the same profile to give the RAM index time to serve it.
If the path changes, its own measured rent must fund twice the predicted construction
cost before admission. Reopening resets pending observations. Existing layouts retain
their ordinary maintenance and validity rules.

## Ready-batch grouping policy (2026-11-13)

The fixed control remains the default: at most 16 ready requests per durability group.
Session `--group-policy=ready` / `GroupPolicy::Ready` takes up to 256 currently
available requests per group without collecting timing history. It shares the byte
limit below. A larger group can increase the unacknowledged suffix after an error.
The Rust enum now has a third variant, so exhaustive matches need a Ready branch.
Session `--group-policy=adaptive` / `configure_group_policy(GroupPolicy::Adaptive)`
observes serviced call sizes/gaps and request-stage/group-end costs. It adjusts the limit
within 1..256 ready requests, still respecting the 16 MiB logical-write cap plus one bounded
8 MiB request overshoot. It never waits for future batch members; a singleton commits immediately.
Unknown costs start with the fixed control. Recent ready-batch history changes the throughput
horizon and a long idle gap resets that history. This observes serviced API calls, not an
unbackpressured network arrival stream; the JSONL transport remains a single caller.

`inspect.grouping` exposes observations and the last selected limit. Group-end time includes
no-op transaction teardown and is not a device-fsync measurement. Policy changes reset these
advisory observations. Per-request logical poststates and durable-prefix/unknown-suffix failure
semantics remain the batch contract; no result is acknowledged before its group is durable.
The full source-fingerprinted native workspace check passed 422 tests, including cross-backend
batch/failure/reopen and actual lazy-constraint-table cases (ticket 95,
`workspace-cost-migration.json`). No throughput
benefit is claimed from a changed group count alone.

## Current executable read slice (2026-11-12)

Status: implemented in `engine/src/query.rs`, separate from the historical fixed inventory
adapter. This is a read-only slice, not completion of the general read/write API below.
`examples/order-summary.json` expresses orders -> all matching movements -> associated stock
in one request. `flashdb-query <instance-dir> <request.json> [--explain]` validates the complete
request before opening storage; normal output is the named block results, with optional work
diagnostics kept on stderr. This command opens the legacy WAL-based format.
For a catalog-backed run, use the matching [place-order summary](../examples/place-order-summary.json).
The legacy fixture uses `movement_no`; the place-order catalog declares `line_no`.

```sh
flashdb-db create ./order-example examples/place-order-schema.json
flashdb-db atomic ./order-example examples/place-order-seed.json
flashdb-db atomic ./order-example examples/place-order.json
flashdb-db read-page ./order-example examples/place-order-summary.json
```

The read output includes `work[block].access_path` and `rows_examined` for each request block.

In the example schema, the `stock` block supplies both fields of `unique.sku_loc` and uses
the declared unique lookup, so it answers from the key and never reaches the learning layer.
The `movements` block joins on `order_no` alone, which leaves `line_no` unbound: it is a
structural candidate for a learned layout, and on these fixtures it reports `scan`. Admission
needs `rows_examined >= 64` in one read (RAM layer) or `>= 192` accumulated over three reads in
one long-lived process (persisted layer), and layout observations are not carried across
processes, so repeated `flashdb-db read-page` calls stay at `scan`. The read that completes the
third observation is still a `scan`; the learned layout serves the read after it. On the shipped
fixtures, which hold 2 to 4 movements, the cross-table learning surface is **zero**; the `orders`
block filters on `customer_id`, which no declared key covers, so it is the same kind of candidate.
A controlled 40-order instance does admit both in one long-lived `flashdb-session`: reads 1 to 3
scan 80 movement rows and read 4 returns `learned_covering` examining 2, while the
`--no-adaptation` arm stays at `scan` with byte-identical blocks. A later ordinary placement makes
the learned layout
return the new rows, and a repeat of the same order number fails the constraint with those
blocks unchanged.
Read the work counters per block when comparing these paths. A join maps **child** fields to
**source** fields, so in `on` the key is the child column and the value is the parent column;
`_ref` is an access shortcut only when the key itself is `_ref`. The
[catalog join test](../engine/tests/logical_model.rs) pins the stock lookup.

Each block declares `needs` and a `find` with entity, predicates, explicit projection,
ascending ordering and limit. Bindings are objects `{ "param": "name" }` or
`{ "value": <scalar> }`: strings are data, not parsed reference syntax. A predicate may instead
be a range: `{ "gte": <bound> }` with any of `gt`/`gte`/`lt`/`lte` present, where each bound is a
scalar or `{ "param": "name" }`. Present bounds are conjunctive and at least one is required.
Integers compare numerically and text by byte order -- the same order `order_by` sorts in -- so
`{"created_at":{"gte":T}}` includes a row whose value is exactly `T`, without the author having to
name an internal row identity. Booleans, nulls and containers have no range meaning. On a
catalog instance (`Database::read`, `flashdb-session`, `flashdb-db read`/`read-page`) a bound
whose type differs from its schema field is refused before any row is read. Without a schema
(`flashdb-query`) there is no field type to compare with, so a bound and a value of different
kinds are simply incomparable: the predicate is never satisfied. Neither path compares an
integer against text by their sort order, and neither can widen the result set (#1433: before
that fix the schema-less path returned every row for `created_at < "zzz"`).

Two further predicates are filters with the same rule (#1441). `{ "ne": <bound> }` is
inequality against one value: the kind check runs *before* the negation, so `{"status":{"ne":0}}`
on a text field selects **no rows**, not all of them -- inverting an equality that answered
"no for a crossed kind" would otherwise turn a filter into no filter. `{ "in": [<bound>, ...] }`
is a disjunction over one field's values: any member may satisfy, at least one member is
required, and a member from another kind is false for that row without disturbing its
siblings. It is deliberately not a cross-field `or`: a branch of such a clause that could not
be evaluated would be silently dropped on the schema-less path, and the author could not tell
"the other branch did not match" from "the other branch never ran". Both forms are filters
only -- neither keys a lookup, a learned pattern or a layout identity -- and on a catalog
instance a mistyped member is refused before any row is read. The two paths still
differ in *wording* -- "you asked wrongly" versus "no such row" -- and `flashdb-query` cannot
distinguish those two situations. A range is a filter and nothing else: it cannot select `_ref`, cannot
key a unique or learned lookup, and does not enter a layout identity. A join declares its
source block and a child-field -> source-field mapping. All mapped fields must match the same
source row; this is an EXISTS/semijoin, not independent IN filters or a row-multiplying join.
Source fields must be projected and its block must be an explicit dependency. The dependency's
ordered/limited result is the join input; parent limits are part of the requested semantics.
Each block's rows are ordered by that block's own `order_by`, independently of its dependency:
a child keyed by `order_no` groups both movements of `O1` together even when the parent listed
`O2` first. An author who needs "parent order, then this block's order" must not assume the
blocks are interleaved -- nothing does that (`engine/tests/order_summary_example.rs`).

The graph is validated before query reads: unknown request keys, unbound parameters, missing dependencies,
cycles and unsupported shapes are errors. There are 1..32 blocks, 1..1000 returned rows per block,
a 64 KiB request/source-document cap, 4 MiB total encoded block-results cap and a shared
32 MiB conservative allocation charge for retained/top-K results. Mutation staging also has
a 32 MiB charge. These are logical allocation budgets, not allocator/RSS ceilings. The JSON
nesting limit matches the actual stored-document reader before acknowledging writes. Compared/sorted
values are null, bool, integer or text; float and compound comparisons are explicitly unsupported
in this slice. Sorting is ascending with null first, then bool/integer/text type order and row
handle as the final tie-break. Missing projected fields become null; null/missing join keys do
not associate rows. A read changes no business rows or logical revision; `Database::read` may
build or reclaim disposable physical projections after producing its logical result. A borrowed single-writer engine state
is stable for its execution; no multi-writer isolation claim follows.

Keyset pagination uses optional `find.after: {"param":"cursor"}` (or `{value: ...}`).
A null cursor starts at the beginning. A block with further matching rows emits
`continuations[block] = {"values":[...],"reference":42}`: one value for each requested order
field, followed by the stable identity tie-break. Bind that object as the next cursor without
projecting the sort columns into application rows. No physical addresses are exposed. A removed
boundary row does not invalidate its position. Pages observe current committed state per call;
this is not a historical snapshot across calls, and concurrent/intervening changes can alter
which rows follow the position. Malformed or incorrectly typed cursors fail before writes.
Atomic returning reads preserve their `continuations`; omitted batch output drops rows and
cursors together. Cursor metadata has its own 4 MiB encoded bound and shares the batch 16 MiB
encoded / 32 MiB allocation budget. `flashdb-db read-page` returns the full read response;
ordinary `read` retains its block-only output. The JSONL `read` command includes metadata.
A block-only output has nowhere to put a continuation, so `flashdb-db read` refuses the truncated
case instead of printing a page as if it were whole: if any block has further matching rows it writes
nothing to stdout, exits non-zero, and names the cut-off block and its returned row count on stderr
together with the `read-page` alternative. The message does not state how many rows remain, because
`rows_matched` stops at limit+1. Use `read-page` whenever a block can exceed its limit.

**Rows versus the published limits (measured 2026-11-22).** The published caps are steps and bytes,
not rows, and the bridge between them is not a formula:

- A `find` block's `limit` is required and 1..1000. 1001 is refused before any row is read
  (`find requires projection, ordering and limit in 1..1000`), so a block cannot ask for more.
- An atomic program is capped at 1000 mutations and 64 KiB of encoded input. In the one shape
  measured (one parent `adjust` plus N line `adjust`, no predicates) the byte cap bound first and the
  mutation cap was never reached: N=550 encoded 58,879 B and committed; N=580 encoded 62,089 B and was
  refused with `atomic program exceeds 64 KiB`. No other shape was measured. A fatter step spends more
  of the same 64 KiB, so ~550 describes this fixture and is not a budget formula or a guarantee.
Three failure modes follow. They are separate questions and must not be merged: whether a truncated
result says so at all, whether a split write leaves a real intermediate revision, and whether two
reads can be combined into something that never existed. Each has its own reproduction below.

- **Read truncation (layer 1 of 3).** A block matching more rows than its `limit` returns `limit`
  rows and reports `continuations[block]` and `work[block].rows_matched` in the page form. The
  block-only form refuses that case as described above, so since 2026-11-22 a truncated read is
  reported rather than returned as if it were whole. Before that change the same command printed the
  page silently -- a complete 1000-row result and 1000 rows taken from 1200 both produced exactly
  27,898 bytes, so nothing in the form carried the truncation.
  `rows_matched` is a stop-at-K+1 counter, not a match total -- at `limit` 100, 500 and 1000 over 1200
  matching rows it read 101, 501 and 1001.

- **Write split (layer 2 of 3): each program really is committed.** An order larger than the program
  cap must be written as several programs, and one batch file may carry 1..1024 of them. Each program
  commits as its own revision: a two-program file of two 500-step programs returned one durability
  group with `requests[].main.csn` 12 and 13. The intermediate state is not a private drafting state
  that only the writer can see -- it is really committed, any reader observes it, and it can violate a
  business invariant such as "order total equals the sum of its lines". A failing program does not
  stop the next either: first `condition_failed`, second `committed` at csn 14. The middle read shows
  `order 150` with lines `[50, 150]`.

- **Cross-request stitching (layer 3 of 3): a combination no revision ever held.** A single request
  observes one committed state, but two requests take no shared snapshot, so a caller who reads the
  parent from one and the lines from another can hold a pair that no committed revision ever
  contained. Measured on a split of one intent ("raise this order by 50", sent as a line program then
  an order program): the parent from the later request with the lines from the earlier one gave
  `(200, [50, 100])`, which appears in no observed revision, while every one-request read returned a
  state that did exist. Neither receipt names the revision it observed, so the caller cannot tell a
  stitched pair from a real one. Nothing in a receipt says two programs were one intent either.

Unfiltered identity ordering uses ordinary primary access even with learning disabled: the
B-tree seeks past the cursor and stops after K+1 live rows. The legacy pager streams and may
walk earlier keys before the cursor; its returned document work still stops at K+1. Repeated
broad ordering and association ordering can learn a persisted sorted covering projection. The
bounded global frontier preserves ordering across all associated keys, not one independent
limit per parent.

The catalog-backed executor uses declared candidate keys when all their fields are bound;
nullable unique keys queried with null use the complete scan instead. This ordinary planning
is independent of adaptive policy. It does not expose physical layout in a request.
Existing inventory movement finds separately use their derived index only when its coverage
matches current committed state and its bounded candidate set is complete. Non-unique order
numbers retain all handles; stale/over-wide candidates use the authoritative streaming scan.

The SQL example comparator `harness/flashdb_harness/read_request_sql.py` targets the shared
fixture catalog and compiles the whole request to one statement over ordinary relational tables
and indexes. It is functionality evidence, not a capacity benchmark or a general SQL compiler.

## Current executable logical writes (2026-11-12)

`model::Database` owns one directory lease, an Engine and its persisted version-1 catalog.
`flashdb-db create|read|atomic|batch <directory> <input.json>` is the native file-based shell;
`flashdb-db prepare <program.json>` expands a parameterized program for inspection.
`examples/place-order-schema.json`, `place-order-seed.json` and `place-order.json` form the
representative executable slice. Schema fields are text, signed-64-bit integer, bool, JSON or identity reference,
with explicit nullability. Only declared unique constraints create unique-index work; null
keys are not unique-index entries. Schema installation requires empty declared entities;
online schema evolution remains unimplemented. A reference is declared as
`{"type":"reference","target":"Order"}`; optional `nullable:true` permits absence and
`reverse_unique:true` restricts each target to one source. Non-null values are positive opaque
row identities belonging to the target entity. Missing targets and surviving incoming references
restrict deletion at the atomic request's final state; reverse_unique allows at most one non-null
source per target. Swaps, reparenting, and parent/child deletion within one request are valid
when the final state satisfies these rules. New references create reverse entries in the same
storage transaction as source rows; undeclared fields create no reference checks or entries,
and the B-tree reverse table is created lazily. The unique table is also lazy: a catalog without
unique keys creates neither constraint table. Empty declared keys remain queryable before their
first entry. Cascade actions are not implemented.

An atomic request stages insert/replace/delete/integer-adjust mutations over row references
or exact one-row logical selectors. Selectors use a declared complete candidate key when
available and otherwise scan; ambiguous matches are errors. Repeated changes see the projected
state of this same block. All affected entities commit as one WAL block; condition misses
discard the whole projection. `on_condition_miss` is a separate atomic fallback, validated
before executing the main path. Constraint failures and errors never invoke that fallback.
The order example records both fulfilled and backordered orders in the same entity/identity.

AtomicProgram supplies business parameters once. `Database::execute_input` executes ordinary
requests or programs, and `execute_inputs` handles ready mixtures with the same durability groups.
`read_one` binds a projected stored/staged row, `insert` can bind its new opaque identity, and
`set` assigns a request-local variable. Expressions use `{param}`, `{item}` (a current-loop JSON
pointer), `{value}`, `{var, path?}`, positive/negate, innermost zero-based ordinal, or two-operand
checked signed-integer `add`/`multiply`. `adjust` accepts a bound row identity; logical one-row
selectors remain available. Missing one-row reads are expected condition misses; ambiguous reads,
unbound expressions, type/overflow/resource errors and final-net constraint failures never take
the condition fallback. All intermediate writes remain private; fallback gets the original state
and fresh variables. `examples/server-priced-order.json` reads prices, computes line/order totals
and decrements stock, including repeated products, in one intent.

The placement program creates an order and its lines. Sending the same order number with
different lines is still a new placement attempt. In the [existing-order regression](../engine/tests/logical_model.rs)
the conflict leaves stock unchanged and does not invoke the condition fallback. Appending a
line to an existing order requires a separate program.

`read_many` binds an array of stored/staged rows: `entity`, optional equality `where`,
`select`, ascending `order_by`, `max_rows` and `bind`. `max_rows` is a complete-set assertion
from 1..1000, not a paging limit: an extra matching row aborts the whole intent with an input
error and never invokes the condition fallback. Zero matches bind an empty array. The ordinary
typed read validation, 4 MiB encoded result and 32 MiB read working limits apply; bound arrays
also count against the variable budget. Reads use the same private overlay, without publishing
uncommitted learned data. Feed the array into `for_each` to mutate the complete selected set.
`examples/cancel-priced-order.json` cancels by order number, reads stored lines, restores stock
(including repeated SKUs) and deletes children and parent atomically. Its 499-line bound leaves
room for two mutations per line plus the parent deletion under the 1000-mutation limit.

Limits are four loop levels, 1000 mutations, 10,000 execution visits, 64 variables with an 8 MiB
conservative allocation charge, 64 KiB input and 8 MiB expanded storage operations. The static
`prepare` inspection command retains the original parameter-only compiler and rejects programs
requiring stored data or variable state. It is not an execution substitute for stateful programs.
Arbitrary mixed read/write DAGs and aggregate query operators remain unimplemented.

Optional `returning` is validated before mutation and observes that request's poststate.
Writes that committed remain explicitly committed even if the return query exceeds its
4 MiB encoded-block-results limit: `read_error` reports the separate read failure, with
`requires_reopen` for storage faults. This avoids inviting unsafe retries of a committed write.
No client request-result journal or exact-response replay guarantee is implemented.

**Recovering after a missing write response.** A timeout, broken pipe or lost response leaves the
write outcome **unknown**, not rejected. Reopen and use ordinary business reads to check the full
intent: for a priced order, read the order, its associated lines and any fallback record in one
consistent read if possible. Do not use a truncated read, a stock total, or the mere presence of
an order number as a receipt. Interpret what you find as follows:

- **Effect confirmed:** if stable, attributable business records confirm the complete effect of
  this intent, do not resend it. These records do not reconstruct the original response.
- **Key conflict:** if the key is known to belong to a different intent, do not replay against
  that key. Use a new key only if the caller authorizes a **new business intent**; doing so is
  not a retry and can create another order. If the records might have changed since the attempt,
  a content mismatch on its own does not prove a conflict with a different intent.
- **No effect confirmed:** resend the original intent only if it is entirely without effects
  (including the fallback) and the caller knows the original cannot still execute and that its
  effects could not have been erased, superseded or missed. An empty cold read alone does not
  establish those conditions. For example, cancellation can remove a previously committed order.
- **Still unknown:** if the available reads cannot attribute the effects, stop for reconciliation.
  Do not automatically resend an unkeyed write (for example, a bare stock decrement).

A unique key protects the final state of a branch that reaches its constraint check. It does
not deduplicate the whole request across branches. In a guarded order program, a repeated or
otherwise conflicting submission may hit a stock guard before the order key is checked; a
fallback that writes to a separate rejection entity can then commit a rejection under the
occupied order number if the two branches do not share a uniqueness constraint. Such a row does
not establish that the existing order was rejected. When a response is available, inspect both
`main` and `on_condition_miss`: `main: condition_failed` alone does not tell you whether the
fallback committed, failed a constraint, or did not run. This recovery guidance is **not an
exactly-once guarantee**.

Ready batches contain 1..1024 independent atomic requests in a 4 MiB envelope. All are
prevalidated. A singleton flushes immediately; ready requests share groups of at most 16
requests or at least 16 MiB WAL (at most one 8 MiB block of overshoot), with no wait-to-fill
timer. Each returning query observes its own intermediate poststate. Results acknowledge only
after group sync. A runtime failure reports the durable prefix and the first unacknowledged
request, then requires reopen; a complete unacknowledged suffix may still recover.
Batch returned data is capped at 16 MiB encoded and a 32 MiB conservative allocation charge;
omitted excess return data has a separate read_error
and never disguises the per-request write outcome. Request metadata is bounded separately.
These are deterministic baseline grouping rules, not a learned scheduling claim.

The catalog-backed Database checks the retained-WAL trigger before standalone writes and each
ready durability group. At the default 64 MiB trigger it checkpoints the serving memtable and
rotates the fully published WAL; host policy can choose 64 KiB..1 GiB. A group can overshoot by
its bounded 16 MiB-plus-one-block work: this bounds accumulated ingest, not exact RSS. Maintenance
never runs inside an unsynced group. Failure precedes the next group's business writes, preserves
previous acknowledgements and requires reopen, with that phase stated in the error. Publication
chooses an unused filename and leaves unreferenced crash leftovers untouched. Maintenance counters
are exposed by `maintenance_stats`/session inspect. This is foreground maintenance; its latency
is part of the next call. Automatic compaction, orphan collection and recovery-time bounds remain
unfinished. Raw Engine callers still drive maintenance themselves.

`flashdb-session <directory> [--no-adaptation]` retains the catalog and directory lease across
sequential JSONL calls. Commands are `read`/`atomic` with a `request`, `batch` with `requests`,
or `inspect`/`checkpoint`. Each response is `{ok:true,result:...}` or `{ok:false,error:...}`.
Invalid input can be corrected in the same session; a storage/recovery error reports the
known outcome and closes the process. An oversized frame closes the framing stream rather
than interpreting its remainder as another request. This is a local embedding shell, not a
network database server or concurrent-client protocol.

### Initial general workload-driven representation

`adaptive.rs` observes equality/semijoin field combinations across reads without caller
index declarations. Three selective full scans (at least 64 rows, below 25% matching) admit
a collector in the fourth existing scan. A complete successful read publishes a non-unique
composite-key -> handles representation for subsequent reads. All components of a join key
come from the same parent row. Null equality keys are included; null semijoin keys do not
associate. A complete empty lookup is valid. Projections, ordering and limits still use the
same authoritative-row executor, so representation choice does not alter results.

Successful typed mutations incrementally remove/add changed keys after authoritative commit;
unrelated rows do no entry rewrite. Coverage advances only for this committed state. A failed
guard/constraint changes neither representation nor coverage. A grouped barrier failure makes
the Database unusable; reopen discards all disposable representations and recovers base state.

There are at most four representations and 32 observed field patterns, with a default 8 MiB
allocation charge (key bytes + conservative 160 bytes/entry). This is an index accounting
budget, not a hard process RSS or global file-cache limit. Admission beyond the collection
budget rejects the whole build; write growth beyond budget evicts the whole representation.
Least-recently-used eviction permits later shapes to replace old ones. Broad queries do not
admit a representation; candidate sets above 65,536 handles fall back to scan. Configuration
and diagnostic stats belong to the host/instance API, never business request hints.

The RAM index uses observed work for admission and rebuilds after open. The Rust
method `adaptation_stats()` reports collection, maintenance, hits, builds, rejections
and evictions. In the session, send `{"op":"inspect"}` and read the result's
`adaptation` object. These counters can be nonzero on the default B-tree backend.

For each read, check `work.<block>.access_path`. After primary and unique access,
a usable persistent layout takes precedence over a RAM pattern. During construction,
a RAM index can already serve the request as `learned_secondary`. Later
`learned_covering` hits do not reset earlier RAM counters. For persistent layouts,
inspect `physical.ready`, `physical.rows_built` and `physical.covering_reads`.
Ready layouts can survive reopen. In a fresh default session on the 5,000-order
fixture below, read 5 hit RAM and read 43 hit a covering layout with
`adaptation.indexed_reads` still at 38. These counts depend on the query,
budget, prior state and policy.

For a short-lived database, compare `--no-disk-adaptation` on a fresh copy.
For repeated sessions include reopen, construction, maintenance and file size
in the comparison. A reduction in examined rows alone does not establish a
client latency or throughput improvement.

### Measured: repeated identical read, steady state

Workload: 5,000 `Order` rows, 100 customers, one `where customer_id=C7`, `limit 100`, 50 rows
returned per read, the same request repeated 200 times on a fresh copy of the same seeded
instance. Arms differ only by a flag: A runs `--no-adaptation`, B is the default. Five rounds:

| instrument | A unlearned | B learned | ratio |
|---|---|---|---|
| client wall clock p50 (pooled n=795/790) | 3,563.6 us | 1,137.3 us | 3.13x faster |
| engine `work.q.elapsed_ns` p50 | 2,731.6 us | 85.8 us | 31.84x |
| `rows_examined` | 5000 | 50 | 100x fewer |
| `decoded_bytes` | 333,390 | 1,938 | 172x fewer |

Per-round client ratio 3.12 3.16 3.03 3.12 3.33 (median 3.12x); every round agrees in direction.
Reproduce with `bench/learned-covering/measure_steady.py`, whose header states the commands.

Four limits belong with those numbers, and dropping any of them makes the reading wrong:

- **The engine timer cannot see the learning cost.** The persisted layout is built incrementally,
  and every read during the build pays a durable commit (`rows_built += 128`, `build_ns` ~250 us,
  `build_commit_ns` 1.6-2.5 ms). Those timers sit outside the block window that produces
  `work.<block>.elapsed_ns` (`query.rs:359` opens it, `query.rs:564` closes it; `observe_physical`
  runs afterwards, at `model.rs:1144`). On this workload the build phase is read 1-42; a window
  that ends inside it measures the cost and not the benefit. The client wall clock is the only
  instrument that spans both, so any return-on-investment statement has to use it.
- **Payback is not a threshold.** The read at which cumulative client time of B overtakes A was
  2, 2, 61, 60 and 2 in the five rounds archived in `bench/learned-covering/run.out`, the run whose
  numbers the rest of this section quotes, and 45, 62, 45, 2 and 2 in an earlier run of the same
  script on this host, whose transcript is not in this repository. A third set, 15, 52, 13, 2 and 2,
  was reported by an independent run of the script on another machine; no artifact of it exists
  here, so it is second-hand and cannot be re-checked. Across all fifteen arm-rounds the crossing
  point spans 2 to 62: the range, not any single reading, is the claim. The
  spread is dominated by first-touch page-in on read 1, which both arms pay and which varies by
  more than the entire steady-state gap. Below roughly some tens of identical reads the build
  commits can outweigh the saving; the exact crossing is not a property of the design.
- **One process, one writer, no concurrency.** The numbers come from a single session reading one
  directory. No concurrent reader, no second writer, no mixed read/write stream. A 40-update
  interleaved run reached the same projection at 743 us p50 with `rows_examined` still 50, so the
  projection stays correct while rows change. A cleanly reopened directory served it again (first
  five reads 3,321 us, then 1,109 us for reads 11-50), and so did a directory whose writer was
  killed without closing the session: 100 reads, every one `learned_covering` with
  `rows_examined` 50, p50 882 us. Reopen therefore keeps the projection and the speed, not only
  the answers. Neither run measured a concurrent workload or a power loss.
- **The admission rule does not mean "selective".** `matched` accumulates `rows_returned`, not
  rows matched before the `limit`, so a filter that matches every row still
  passes `matched*4 < rows` when the `limit` is small: `status=open` over 5,000 rows with
  `limit 100` learned a projection after 50 scans and went from `rows_examined` 5000 to 101. Two
  variations of the original shape (a narrower `select` list, and `limit 20`) reused the same ready
  projection instead of building again. The following work-count probe tests a fifth identity;
  neither experiment measures a changing row set under sustained load or a second concurrent process.

Arm A is `--no-adaptation`, which disables the RAM layer and the persisted layer together
(`model.rs:1150-1152`). Read it as "no learning at all", not as "only disk learning off".

The SQL functional comparator creates normal typed relational tables and only declared
constraints. Independent savepoints share durable transactions for ready batches; checks and
stock updates preserve the same staged business semantics. Functional parity is recorded in
ticket 94; there is no capacity conclusion from these small fixtures.

### Measured: a fifth read can displace a covering path under default Work

An ordinary `flashdb-session` with no flags or hints started with all four Work layout slots
ready on a default B-tree instance. The synthetic order and stock-movement fixture used
`examples/place-order-schema.json` with 512 rows per entity and four warmed lists (SKU, location,
movement delta and customer), each matching eight rows. Clones of the same closed instance
received 44 status-list reads apiece:

| Repeated status read | True matches | Evictions / rows cleaned / built | First reopened SKU list |
|---|---:|---:|---|
| `fulfilled`, `limit 8` | 504 | 1 / 512 / 512 | scan, 512 `rows_examined` |
| `fulfilled`, `limit 512` | 504 | 0 / 0 / 0 | covering, 8 `rows_examined` |
| `rejected`, `limit 512` | 8 | 1 / 512 / 512 | scan, 512 `rows_examined` |

The broad small page displaced the dormant SKU path, just as the truly selective predicate did.
All arms still showed four ready layouts. The SKU list returned the same ordered eight rows;
the other three lists retained covering paths. The first two small status pages had identical
ordered rows and continuations across scan and covering. No read changed the business revision.

This establishes a **per-query work regression**, not a net slowdown. From request 15 the new
small page itself examined 9 instead of 512 rows. Across the 44 pressure reads and four original
lists on reopen, the broad small arm examined 7,974 rows versus 22,560 for the broad full arm.
These arms returned different amounts of data; the totals exclude layout maintenance, and no timing
was measured. The result is limited to a saturated registry with the original lists idle during
pressure, not an argument for disabling small-page learning.

## Measured candidate: cancel keeps the order number (2026-11-25)

Status: measured candidate programs, **not** the published example. `examples/cancel-priced-order.json`
still cancels by deleting the order and its lines and restoring stock, exactly as described above. This
section records a second, explicitly reversible lifecycle measured on the ordinary `flashdb-db` entry;
nothing here is installed, and no engine, default, guard/fallback order or example changed.

The placement program is unchanged. The cancellation program runs on a catalog that carries
`Order.status`: it selects an order with `order_no` **and** `status=fulfilled`, reads its stored
`Line` rows (`max_rows` 499, the structural bound the placement program already has under the
1000-mutation limit), restores stock for each stored line through `for_each`, then replaces the same
order row in place.

### The contract this pair establishes

`order_no` is the **lifecycle identity of one order**. Once recorded, the number remains assigned to
that record throughout its lifecycle; cancellation does not release it.

- Only a `status=fulfilled` order is cancellable. Cancellation keeps the same `Order` row, the same
  `_ref`, and the whole line set; it sets `status=cancelled` and retains `total` as the original order total. The successful transition restores stock **item by item**, including a SKU that appears on several lines.
- Cancelling an already-cancelled order, cancelling a `rejected` order, or naming an absent order
  answers `condition_failed` and writes nothing.
- `fulfilled`, `cancelled` and `rejected` all occupy the same `Order.order_no` key. An otherwise
  valid placement using an occupied number, whether byte-identical or different, writes nothing
  and fails that constraint. The `constraint_violation` is in `main` when placement reaches the
  key check; if a stock guard misses first, it is in `on_condition_miss`, with
  `main: condition_failed`. Neither branch resurrects the order or replays the original response.
- Buying again means a **new** number. Only a successful new-number placement can debit stock;
  it leaves the cancelled order's rows and `status` alone.
- A failure partway through cancellation publishes nothing: a staged restore followed by an integer
  overflow on a later line returns `integer adjustment overflow` and leaves the order, per-line rows and
  stock equal to the pre-cancel state with `revision` unchanged. The whole intent is one commit point.

### Boundaries and non-guarantees (measured, not inferred)

- **This is not a cross-deletion transaction and not an exactly-once guarantee.** The retained order
  is what occupies its key; deleting the record is outside this contract. It is not a request
  journal, a durable receipt, or a concurrency guarantee.
- **The guard is a program convention, not a schema invariant.** An ordinary external write can insert
  a `status=fulfilled` order row plus a line without taking any stock; cancellation will then restore
  stock that was never decremented (measured: A 5 → 10). To preserve the contract, route the
  lifecycle writes through these programs and do not delete the records or rewrite their lines.
- **Cancellation keeps rows, so unfiltered readers see both.** One entity then holds `cancelled` and
  `fulfilled` orders; a `find` without a `status` filter returns both. Adopting this lifecycle is a
  reader-adaptation item, not a defect.
- **A lost cancellation response is genuinely ambiguous.** After a commit whose response is lost, an
  identical re-sent cancellation answers `condition_failed`. That describes only the new attempt.
  Reopen and reconcile the order status and retained lines as described above; a current stock
  value is not a receipt for the failed or lost attempt.
- **Adoption requires the paired schema, not only the program.** The published
  `examples/server-priced-order-schema.json` has no `Order.status`; running this cancellation on an
  instance created from it fails with `flashdb-db: unknown selector field` and writes nothing, while the
  published cancellation still succeeds on that instance. The candidate and the published example are
  therefore **not interchangeable**, and replacing one alone is a silent breakage.
- A zero-line order is cancellable and moves no stock. Both the B-tree default and `create-legacy`
  behave the same, and the result survives a clean close and reopen.

### Evidence

Every number quoted in this section was measured on pre-existing release binaries; none of it was
timed.


## Historical design contracts

The remaining sections preserve earlier design decisions and open questions. Their status labels
refer to that research design, not present implementation. In particular the old request tree,
per-block partial commit, tile-version concurrency, no-payload-WAL and service-class proposals
are not the current API contract. The executable sections above supersede them.

The four interfaces that cannot be changed cheaply after implementation. Everything else in this repository is deferrable; these are not.

The contracts are written as the design of record. Each carries an explicit **Status** line marking what is settled and what is still proposed.

## Contract 1 — Logical model

Status: settled except where marked proposed.

### Schema

Tables are created and updated through a JSON schema description. No DDL text, no parsing.

### The request tree

A request is a **named set of blocks**, not an ordered list. Names are identities and the syntax has no positional order, so "parallel blocks run in any order" is structural rather than a convention. Ordering exists only where it is declared:

```
request:  { <name>: <block>, ... }             // an object: no positional order
block:    { needs: [<name>, ...],              // declared dependencies: the only ordering
            <shape>: { ... },                  // exactly one shape per block
            else: <block> | [<block>, ...] }   // runs only on an expected condition miss
```

- **Declared order is honoured.** `needs` is sequence (`&&`), `else` is conditional fallback (`if`/`else`), not exception handling; execution order is derived from the graph rather than from position. A read with no match or a write whose explicit probe/`when` is false takes `else`. A unique constraint violation, malformed input, validation error or internal failure is an exception and does **not** take `else`. To branch on an anticipated business condition, express it as an explicit supported probe/`when` before the write; a subsequent publish-time constraint violation remains an exception. Timing contention from concurrent optimistic validation may be retried with a fresh snapshot, subject to a bounded retry policy; it is distinct from business constraint failure.
- **Undeclared is parallel.** Blocks with no `needs` path between them may run concurrently in any order. Reading a key another block writes without declaring the edge yields whichever state results — the author's "consequences are yours".
- **Same-key writes with no declared edge are rejected at the front-end**, not guessed: the engine refuses what it cannot order. Decidable for key-addressed shapes, and it is the mechanical check the API reports.
- **A block is a transaction**: every write in it applies atomically or none does, and it may span tables. A read block returns rows or empty; a write block returns `ok` or `failed`.
- **Constraint checking is deferred, and its unit is the request** (confirmed by the author 2026-10-06). Within a block, several operations may each violate a uniqueness constraint alone and satisfy it together (delete the old owner and add the new one); that is legal, because uniqueness is evaluated on the **request's combined projected post-state** — the state each block's deferred check contributes to — never per operation. Across the blocks of one request the check follows the declared relations: a `needs` edge means the later block sees the earlier block's effect, and blocks with no declared edge that collide on the same unique prefix are rejected at the front-end exactly like same-key writes with no declared edge. A block's failure propagates only along declared edges (`dependency_failed`); blocks not connected to it by a declared edge are unaffected.
- **A commit group is not a validation unit.** A deferred-barrier group may carry the blocks of several independent requests; each request is validated against the published state plus the effects of the earlier accepted requests in that group, in input order; a request that fails the check is dropped alone, receiving the failure, while the rest of the group commits. The group's durability rule is unchanged: one barrier, a durable prefix, no atomicity across requests.
- **QBE, actually.** Shared variable names across blocks (`$find.sku`) are QBE's join trick — the same mechanism Query-by-Example used to join example forms — and a write is an *example of the row as it should exist*, not a command. Writes collapse to two shapes: `put` (match + row; upsert, with `when` narrowing it to present-only or absent-only) and `del`. Six shapes: `get` · `scan` · `agg` · `join` · `put` · `del`.

Example — "place an order: find the stock row (by sku, else by an alternate sku), decrement it and write the movement and the order line atomically, else write a backorder":

```json
{ "id": "ord-8812",
  "class": { "durability": "batched", "retry_horizon_s": 300 },
  "blocks": {
    "find": { "get":   { "table": "stock", "where": { "sku": "$sku", "loc": "$loc" } },
              "else":  { "get":   { "table": "product", "where": { "alt_sku": "$sku" } } } },
    "book":  { "needs": ["find"],
               "put": [ { "table": "stock", "where": { "sku": "$find.sku", "loc": "$loc" },
                          "row":  { "on_hand": "$find.on_hand - $qty" },
                          "when": { "on_hand": { "ge": "$qty" } } },
                        { "table": "stock_movement", "row": { "sku": "$find.sku", "loc": "$loc",
                                                               "delta": "-$qty" } },
                        { "table": "order_line", "row": { "order_id": "$order_id",
                                                           "sku": "$find.sku", "qty": "$qty" } } ],
               "else": [ { "table": "backorder", "row": { "sku": "$find.sku", "qty": "$qty" } } ] } } }
```

`$find.on_hand` addresses the *applied* result of `find`, including its `else`. The `when` guard belongs to the whole `book` block: if it is false, all three writes roll back and `else` runs.

### Outcome and failure detail

Every block reports `{ name, status }` with `status` ∈ `ok | empty | failed | skipped`, and a failed block carries a **structured, exhaustive reason** — no prose:

```json
{ "block": "book", "status": "failed", "reason": "when_false",
  "op": 0, "table": "stock",
  "where": { "sku": "A1", "loc": "L1" },
  "when":  { "on_hand": { "ge": "$qty" } },
  "bound": { "on_hand": 0, "$qty": 3, "$find.sku": "A1" } }
```

`reason` distinguishes `when_false` (expected, eligible for `else`), `not_found` on an explicit expected probe (eligible for `else`), `unique_violation` and other business constraint failures (terminal exception), `contention` (timing-dependent optimistic validation mismatch, eligible for bounded retry), and `validation | dependency_failed | shed | key_overlap | internal` (not implicit `else` triggers). Include `op`, `table`, `where`/`key`, the condition as written, and `bound` values. A client can distinguish retry from business failure without parsing prose. The exhaustive wire taxonomy remains to be frozen with L-02.

### Open — remaining after this redesign

**Closed here:** L-01, L-05, L-06, L-11, L-12, L-13, L-14, L-18, L-20.
**Still open:** L-04 (`E` as a normalizer, not a list), L-07 (row cap, aggregate-to-write, generated-key round-trip), L-08 (schema canonicity), L-16 (wire-form canonicalization), and the expression grammar (`$name.field`, arithmetic, `where` operators) needs one page of exact rules. **L-02 is resolved (2026-09-29):** historical reads do not exist — reads always see the latest committed state, so compaction may drop every superseded version; dedup-replay responses are not a guarantee (see Idempotency).

### Blocks

Every block carries **two orthogonal annotations**, frozen into the format now because the normalizer's soundness and the scheduler's predication strategy both depend on them (`review-02` F15 — the earlier three-value table was ill-typed: it presented a third exclusive value while saying "additionally", leaving read-set validation and speculation eligibility undecidable).

| Field | Values | Meaning |
|---|---|---|
| `effect` | `read` \| `write` | `read` is safe to predicate and to speculate; `write` is never predicated and never speculated, regardless of the other field |
| `applicability` | `conditional` \| `harmless-if-not-applicable` | `harmless-if-not-applicable` means the block is a no-op when its predicate is false, so the scheduler may run it unconditionally without predicting anything |

**Snapshot rule.** A predicate guarding a `write` is evaluated against the committing transaction's own snapshot, never against a later one. A `write` is never executed speculatively under any combination of these fields (I9).

**The annotation is server-derived, never trusted from the client (`review-05` SS-20).** `harmless-if-not-applicable` is what licenses unconditional execution, so a client-supplied value would let a buggy or hostile caller mark a non-idempotent write harmless and have it applied twice — "a double-apply, i.e. data corruption", by this document's own words. The closed shape set constrains *shape*, not safety. The server must derive the annotation from the canonical block shape and reject a client declaration that disagrees.

### Closed set of block shapes

Only these are permitted. Anything else is rejected at the front-end, which keeps the engine's job finite, recovery simple, and makes "is this expressible in one request" a mechanical check the API can report to the user. **Corrected (`review-04` L-07):** the previous list was labelled "write shapes" while three of its nine members are reads, and it omitted shapes the inventory workload needs.

| Effect | Shapes |
|---|---|
| `read` | `read-by-key` · `read-by-predicate` · `aggregate` · `join` |
| `write` | `insert` · `update-by-key` · `conditional-update-by-key` · `upsert` · `delete-by-key` · `counter-add` · `multi-row-batch` |
| **missing and required** | `update-by-predicate` and `delete-by-predicate` (without them, "expire reservations older than 30 minutes" forces the client to enumerate keys, which it cannot at 10 TB); aggregate-to-write ("day close: compute days-of-cover per SKU and write it back"); expression-valued updates (`price = price * 1.1`, `stock = min(stock, cap)`); and a generated-key round-trip so a later block can reference a row this request inserted |

`multi-row-batch` remains ambiguous: it does not say whether its rows are inserts, updates, upserts or deletes, and it overlaps the single-row shapes.

### Canonicity

Single source of truth: **the same intent must not be expressible two ways.** This applies to schema design and to requests alike, including which fields are requested.

- **Corrected (`review-04` L-04):** this is achievable only as an idempotent normal form over a **declared, decidable equivalence relation `E`**, never as "one intent one way" — intent is in the user's head and is not a property of a request. `E` must be published, with the normalizer a section of the quotient: `normalize ∘ normalize = normalize`, and `x E y ⇒ normalize(x) = normalize(y)`. It must also terminate and be confluent, or two `E`-equal requests normalize differently depending on rewrite order — the exact failure the mechanism exists to prevent (`review-04` L-10).
- **Known equivalence classes in the current grammar that `E` must collapse:** block order within a stage (blocks are declared mutually isolated); `ifEmpty: []` versus an absent `ifEmpty`; two sequential stages of independent reads versus one stage; the join spelling versus the shared-key-field spelling; and singleton `in` versus `==`.
- **Intended scope:** no nested queries, joins only implied by shared key fields, no optional or redundant parts, no defaults that change meaning, no `*` field lists, one predicate normal form. Each of these is undecidable until `E` and the predicate language (L-03) exist.
- Where grammar cannot reach, a **server-side authoritative normalizer** covers it (I12). Clients may normalize as a convenience; the server's canonical form is the pattern key.
- The pattern key is **`{grammar_version, normalizer_version, schema_version, service_class, canonical_form}`**. **Extended (`review-04` L-11):** the previous `(normalizer_version, canonical_form)` was not a stable identity. A schema change (column rename, type change, clustering key) leaves the same canonical form denoting a different pattern; `durability` (`durable`/`batched`/`lossy`) and `max_staleness` materially change latency and semantics, so aggregating them into one latency histogram makes the training signal multimodal; and the grammar and effect-annotation semantics were unversioned. These are cheap fields now and expensive to retrofit — this project's own argument for freezing interfaces.
- **Normalizer-version lifecycle is unspecified.** A bump converts silent invalidation into loud invalidation, but the accumulated trace is still unusable until relearned: there is no old→new canonical mapping, no bump policy, and during a rolling deploy two servers can emit two versions.
- **The acceptance grammar is versioned separately from the learning key** (`review-02` F16). A `normalizer_version` bump must invalidate only learned patterns; it must never change which request forms the server accepts. Accepted forms are guaranteed backward-compatible for at least one major version, and a rejected request returns a machine-applicable `explain_rejection` carrying the canonical form the server wanted.
- If program-level fallback is ever added (open question), the normalizer becomes **dependency-aware**. **Corrected (`review-04` L-09):** "is a read" is not a sufficient soundness condition — hoisting a read out of a conditional changes which snapshot it observes, so a read that sees the effect of a conditional write must not be hoisted either. The condition is *data dependency*: a block may be factored out only if it observes no effect, transitively, of any conditionally executed block. **Block-boundary rewrites are forbidden outright** (merging two `insert` blocks into one `multi-row-batch`, or folding two `counter-add` blocks into `+2`): the boundary is simultaneously the per-block atomicity unit (I6) and the `(request_id, block_id)` idempotency unit, so merging changes both the outcome document and the client's continuation logic. Canonical block boundaries and per-block idempotency are in unresolved tension.

### Leanness is machine-checked

Users are required to state their requirement precisely, with a clear boundary — no overspill fields. The engine does the dirty work (field duplication, partitioning, physical arrangement) and the user is always given the cleanest possible query surface.

**Withdrawn (`review-04` L-17):** the claim that canonicity is what makes the advisor computable is false. The advisor's rules are statistical and value-dependent — entropy, mutual information, association rules — and those come from the trace, not from canonicity. Canonicity supplies a *stable aggregation key* and nothing more. See `5_PRODUCT.md` for the per-rule input list, including the rules the engine cannot compute at all.

Two rules that a naive design gets wrong:

- **Canonicalize before learning.** If the same intent written five ways is five patterns, the learning signal shatters.
- **The rewriter is a second writer.** Derived layouts and internal rewrites must produce canonical forms too; the canonical form must be a fixed point under internal rewriting, or internal churn registers as new user patterns.

### Outcome document

A request returns an outcome **per block**, not a single ok/error, because atomicity is per block (Invariant I6). See Contract 2.

## Contract 2 — Transaction model

Status: settled.

### Guarantees

- **Per-block atomicity.** A block either fully applies or does not.
- **Per-request commit record.** One commit record covers the request's blocks in **one fsync**, so per-block atomicity costs one flush, not N.
- **No interactive transactions.** No begin/end, no multi-round-trip sessions.
- **No locks.** See read-set validation below.
- **Immediate effect.** A committed block takes effect immediately and is visible to subsequent requests.

### Read-set validation

A timing-dependent read-set version mismatch at commit is a candidate for bounded retry on a fresh snapshot. A uniqueness/constraint violation is a business error and must not be retried merely because it shares a legacy `conflict` label. The v0 key/CSN validation design is in `8_DETAIL.md`; the tile-version scheme below is historical design context.

This is cheap in the right currency: tiles are immutable, so a tile version is a plausible validation granule. **But the previous claim that "phantom protection comes for free" is false (`review-05` SS-05), for two reasons.**

1. **Tile-set changes are invisible to per-tile versions.** A reader enumerates the tiles for key range `[1,100]` from root `R1` and reads `T1`. A writer inserts key 50 and splits `T1` into `T1a[1,49]` and `T1b[50,100]`, then flips the root. `T1` was not *mutated*, it was *replaced*, so its version is unchanged and validation **passes** — and the phantom is missed. The same hole lets a reader return rows from an obsolete snapshot after a merge. Validation must therefore be against a **root generation / snapshot epoch**, re-enumerating range membership at commit, or against the routing structure.
2. **False conflicts scale with rows per tile.** One granule per tile means any write to any row invalidates every concurrent reader of any *other* row in the same tile. At an ~8 MB tile that is ~10⁵ rows per granule. Under the Zipfian skew this design mandates, hot tiles are rewritten continuously, so "the only failure mode is retry" becomes a retry storm; a bounded retry/backoff policy and an admission rule are required.

Open questions this leaves: whether pure read-only requests validate at all (they have no commit), and what the guaranteed isolation level is per service class.

Consequences:

- **Deadlock is impossible by construction.** Validation happens only at commit and never holds anything; there is no hold-and-wait. A lock manager, deadlock detector and lock timeouts are not needed.
- **Only timing-dependent contention is retryable by default.** Invalid input, uniqueness and other business constraints fail directly; expected predicate misses may take `else`.
- Validation at commit plus read-set coverage gives serializability for the single-round-trip model, stronger than snapshot isolation with first-committer-wins alone — **only when `max_staleness = 0`** (`review-04` L-19). A request that reads a snapshot N seconds old and then validates against *current* tile versions can commit on stale reads, which is not serializable. The isolation guarantee must therefore be stated per service-class value, and `max_staleness` belongs in the pattern key.

### Partial application and prefix commit

If a request dies mid-program, the durable commit record holds a **prefix** of its blocks. The database reports exactly which blocks applied.

**Open — this conflicts with the motivating workload (`review-02` F4), and needs an author decision.** The inventory correctness oracle requires `decrement stock iff insert lines` to hold atomically, which per-block atomicity does not provide: a crash or mid-request failure can leave the decrement applied and the lines missing. Two options: **(a)** make request-level atomicity the default and per-block the opt-in — nearly free, because one commit record already covers the whole request, so only the *publication* of a partial prefix costs extra; **(b)** keep per-block atomicity and define a documented client-side compensation contract, with a reference client included in the correctness oracle. Option (a) is recommended because the motivating example needs it and it inverts the default at no cost.

**The database never resumes a request.** It commits a prefix and reports it; the *client* continues via per-block idempotency keys. This is the rule that keeps the engine out of the durable-workflow business and out of needing a progress log — and a progress log would quietly reintroduce the payload WAL that Contract 3 removes.

### Idempotency

**Resolved (author, 2026-09-29): idempotency is business uniqueness enforced by the engine, not transport-level request ids.** The engine acks a block only after its WAL record is durable; the ack is one-way and needs no reply. A client that retries an ambiguous request must write at least one engine-enforced unique field whose value is minted once when the intent is created and reused verbatim on retry (for example an order number); the retry then hits `unique_violation` and the whole block rolls back atomically, so no side effect duplicates. Blocks without such a field may re-execute on retry — that is the client's contract, not an engine defect. Blocks that mix keyed and unkeyed writes get whole-block rollback from the keyed write's uniqueness. The engine keeps no durable request-id dedup; any in-memory dedup is an internal detail that dies with the current WAL segment and is never a guarantee. `retry_horizon_s` is not used for retention.

### Conflict policy

Do not conflate business conflicts with timing contention. A unique/index constraint collision is a terminal business error (no automatic retry or `else`). Only a read-set validation mismatch attributable to concurrent publication may be retried on a new snapshot, with bounded attempts/backoff; it must not silently become an `else` branch. Coalescing is allowed only where a declared mergeable operation preserves semantics (see `5_PRODUCT.md`).

### What this model gives up

**Cross-request invariants cannot be enforced.** "The sum of ledger entries is zero" spanning two requests is not expressible as an invariant. **Corrected (`review-04` L-18):** the previous remedy — "both must be placed in one request" — is wrong, because a request is not all-or-nothing (I6) and a prefix can commit one block without the other. The correct rule is **both must be placed in one block**, and no shape can currently express a multi-entity atomic action in a single block. So either such a shape is added, or cross-block business atomicity is declared unenforceable and the client compensates. This is the one place the model will bite a real user and it must be stated in the API documentation, not discovered.

### Service classes

Each request carries an explicit class — never an implicit engine guess, or the engine becomes something that silently drops data.

| Field | Values |
|---|---|
| `durability` | `durable` (fsync before ack) · `batched` (ack after the group's fsync; **default**) · `lossy` (ack immediately, bounded loss window) |
| `max_staleness` | reader may read a snapshot up to N seconds old. A derived layout is served only when its coverage metadata proves it contains every row matching the predicate **and** its version matches the base snapshot. `max_staleness` governs how stale the base snapshot may be, never how stale a derived copy may be relative to that base (`review-02` F5). |
| `shedable` | may be dropped under overload, with a priority class |
| `deadline` | **added (`review-05` SS-19):** `2_GOAL.md` prices "requests that exceed a completion deadline" and `9_IMPLEMENTATION.md` requires a workload with a hard deadline, but no request field carried one — a priced term with no interface cannot be computed, and deadline-aware batching has no input. Either this field exists or the deadline term and the batching rule are removed. |
| `recomputable` | never fsync; rebuild or drop on loss. Applies to engine-owned tables (trace, statistics) and to read-only derived tiles. **A `recomputable` tile must never be reachable from a durable root unless its contents are proven rebuildable before first read** — otherwise a crash can leave a durable root pointing at a tile that was never made durable, which is wrongness, not slowness (`review-02` F5). |

`recomputable` is a substantial win, not a footnote: the trace store, statistics and every derived layout stop paying fsync entirely, freeing a large share of the IO budget for foreground work.

## Contract 3 — Durability and failure

Status: design settled in outline; several assumptions must be validated by fault injection before they can be relied on.

### No payload WAL

The conventional WAL exists to turn scattered in-place page writes into a sequential append, to give a cheap durability point, and **to make a small update durable without rewriting a large object**. **Corrected (`review-05` SS-04, SS-25):** the arguments previously given here were wrong on both counts.

- "The data path is already sequential" is false. A preallocated file overwritten in place produces *reused holes*, which are random writes in steady state. The sound argument for no payload WAL is **immutability plus the root flip**, not sequentiality.
- "A payload WAL buys nothing" is false for the motivating workload. **There is no update path specified here, and an immutable ~8 MB tile means a one-row stock decrement rewrites the whole tile.** At 5,000 stock operations per second concentrated on one hot SKU, that is tens of GB/s of write traffic before any derived copy — which would consume the entire shared budget and saturate the device. A payload WAL exists precisely to avoid this.

A mutation granularity must therefore be chosen — per-tile delta/overlay tiles with their own read-merge and durability rules, or a smaller mutable granule — together with a **write-amplification budget in bytes per load window** (the window the objective aggregates over — 1 s in the reported slice-39 runs) that the objective charges. Until then this contract's durability design has no viable write path for the workload it was written for. Tracked in `04-storage-soundness`.

Atomicity comes from immutability instead of from a log:

```
commit = write new immutable tile(s) → fsync → atomically flip the root
```

Until the flip, the previous root remains valid and complete. There is no replay, and no intermediate state is ever observable.

The WAL degenerates into a ~64-byte **commit record**, which can be folded into the root itself.

### Physical layout of the root

- **Commit ordering — corrected (`review-05` SS-01).** The previous text claimed "a single `fdatasync` flushes data and root together", while the commit recipe below says `write tile(s) → fsync → flip root`. Those are different protocols and the single-barrier version is **unsound**: `fdatasync` is a *completion* barrier, not an *ordering* barrier, so on a crash the root page can be durable while a tile it references is not. Recovery would then dereference a half-written tile.

Three viable protocols; one must be chosen and stated once:

| Protocol | Cost | Note |
|---|---|---|
| Two barriers: tiles → `fdatasync` → root → `fdatasync` | 2 flushes per commit group | simplest to reason about |
| One barrier + **self-validating commit**: per-tile content checksums recorded in the commit record, and recovery falls back to the previous root if any referenced tile fails validation | 1 flush, plus a checksum on every tile read at recovery | needs the checksum schema (missing entirely — see `04-storage-soundness`) |
| Root in a separate file with its own barrier | 2 flushes, independent ordering | separates reorg traffic from the commit barrier |

Until this is chosen, **the crash-atomicity claim in Contract 3 is unsound** and Contract 2's "one fsync" cannot be counted. A single shared file and a single fd also mean one `fdatasync` flushes *all* dirty pages, including background reorg staging, so foreground commit latency is coupled to reorg — the coupling the quiet-window policy is supposed to avoid (`SS-11`).
- Root stored as **A/B pages with a checksum and a sequence number**; a torn write is detected by checksum and the highest valid sequence wins. (The same trick as LMDB's meta pages.)

### Recovery

1. Read both root pages, discard any that fail checksum, take the highest valid sequence.
2. Discard every tile not reachable from that root (orphan GC).

There is no log replay. **Orphan GC is the real replacement for replay and is where the bugs will be.**

### Orphan GC

- Epoch- or root-version-stamp the free list.
- Never free a tile that any live root might reference.
- GC must be crash-safe and resumable: an interrupted GC leaves garbage, never loss.

### What this design costs

1. **No commit may be published before its data is durable.** With a payload WAL one can fsync a cheap sequential log and write data pages lazily; here the commit fsync must cover the tile writes. Group commit amortizes this under load, and at very low load the per-commit cost is higher. This is the price of the design and it is paid in exactly the regime where latency matters least.
2. **Retention.** Rollback is O(1) only while the previous version is still on disk, so a canary window implies a retention window, which costs space. Canary window × space is a real budget line.
3. **Assumptions must be verified.** `fsync` semantics are weaker than expected on some filesystems and some devices lie about volatile caches. The durability assumptions must be written down explicitly and backed by a fault-injection harness (simulated device losing unflushed writes, crash injection at every write point) before any of this is trusted.

### Explicitly deferred

Crash-atomicity hardening is acceptable as a later milestone, but the *interface* — one commit point, one root, immutable tiles — is frozen now. Robustness, memory safety and never crashing are not deferrable.

## Contract 4 — Layout contract

Status: settled.

### The unit of layout

**One tile.** There is no global layout state (Invariant I3). Different rows of the same table legitimately have different layouts, and the mix drifts independently across the database. A mixed state is a normal, fully supported state — which is what makes gray release free.

### Tile properties

- **Immutable.** A tile is never mutated in place.
- **Self-describing.** The header names the layout, the column group, the clustering key and the encoding, so any reader can consume any tile without external metadata.
- **Relocatable — with a caveat (`review-05` SS-06, SS-09).** Tile *payloads* are position-independent, but "the tile is self-contained" is not yet true: a parent tile storing child addresses cannot be relocated without rewriting every referrer, and a durable tile-id→file-offset map is itself global state. Nor is a reorg a `memcpy` — `glossary.md` defines it as *rewriting tiles into a different arrangement* (read → regroup → re-encode → rebuild directory → write); only pure *relocation* is a copy. What relocatability costs is unpriced: stable addresses, raw child pointers, page-cache readahead state (relocating a hot tile re-faults its pages), and cross-tile references wider than 32 bits at 10 TB.
- **Versioned.** A per-tile version field is reserved now, for read-set validation (Contract 2) and for version-checked layout authority (`5_PRODUCT.md`). **Ambiguity to resolve (`review-05` SS-16):** for an *immutable* tile, "version" can only mean content identity (a hash), which lives outside the tile — otherwise the version is mutated in place, contradicting immutability and re-introducing the in-place ordering problem of SS-01. If it lives outside, validation is a question about the root mapping, not the tile, and the tile is no longer fully self-describing. One of the two must give.

### Directory and offsets

Indirection is **per tile, not per row**: one directory per tile, storing tile-relative offsets.

- Tiles are kept under 4 GiB by construction, so tile-relative **32-bit offsets** suffice.
- Values above a learned, per-column threshold overflow to a compact blob area; smaller values are stored inline with a length prefix. The threshold is learned from the observed value-length distribution rather than fixed.
- This single decision buys three things at once: reorg becomes `memcpy`, fan-out can be issued as independent reads because the child addresses are in the parent tile, and tiles stay relocatable.

### Space is a latency budget

Less data means fewer cache misses, so space is minimized deliberately — but conditioned on mutability, because over-compressing a mutable region means rewriting a whole tile per update. Space costs have two components and both are charged: cache/bandwidth, and write amplification.

### Required physical properties

A compiled program **declares the physical properties it requires** — sorted by X, these columns adjacent, clustered by K, tile size N. The storage engine satisfies each requirement in one of two ways:

| Option | Cost | Benefit |
|---|---|---|
| change the layout permanently | reorg now, plus invalidation of compiled plans | every future use benefits |
| pay per execution | sort, buffer, re-read, every time | no reorg, no invalidation |

That single fork **is** the layout-versus-runtime trade, expressed as one decision point and priced in angriness. It also keeps attribution clean: the program does not alter storage, it demands properties, and the solver decides which side pays.

### Reorg

```
write new tile → fsync → atomically flip root → GC old tile
```

Properties: crash-safe (old or new root, both valid), idempotent, resumable, and transaction-local when tile boundaries align with transaction boundaries (a design goal, not an accident).

**Non-obvious cost:** a compiled program encodes a *physical* plan, so a reorg invalidates compiled programs. Mitigations: separate the logical program from a late-bound physical access plan so that a reorg invalidates only the cheap part, and count "invalidate N compiled plans" in the reorg cost, or the optimizer will trade a layout win for a compile storm.

### Derived layouts

A derived layout is a second arrangement of base data, built by the engine for an observed pattern. One inventory example, each a testable hypothesis:

| Derived layout | Pattern it serves | Effect |
|---|---|---|
| order lines co-clustered by order id | "show order N" | fan-out of ~20 dependent reads → 1 |
| stock clustered by (warehouse, item) | stock lookup and decrement | point read within one tile |
| product attribute group | catalog listing | column-group pruning |
| history as cold compressed tiles | replenishment analytics | cheaper scans, no hot-path cost |

- **v1: all derived layouts are read-only** (open question in `6_ARCHITECTURE.md`). A read-only derived layout is a pure accelerator with a fallback to the base copy, so the worst case of any bug, lag or crash is slowness, never wrongness (Invariant I2).
- Read-only derived layouts are what make continuous drift safe: layout never has to be *correct*, only *useful*.
- Promotion of one derived layout to authoritative is a per-layout decision taken by the objective function — never a global switch. The eventual mechanism is **version-checked authority**: serve from the derived copy when its version matches the base, fall back otherwise; a lagging copy then costs latency, not correctness. Aggregates (e.g. a running stock total) are the exception, since they cannot be version-checked cheaply; those carry a dependency version and rely on the caller's `max_staleness`.

### Read path

The executor must be **layout-polymorphic**: it dispatches on the tile header, not on a table-level descriptor. This is the real engineering bill for drift, and it is affordable precisely because tiles are self-describing.

Two warnings:

- **Do not over-specialize.** Specialization is a spectrum and scans pay for the worst layout in the table. The objective must carry a scan-cost term, or specialization for point access quietly destroys scan throughput.
- **Churn.** Layouts must have hysteresis and a payback-before-reorg rule, or tiles flip forever and the reorg cost is never amortized.

## Reserved interfaces (frozen now)

Freezing these costs nothing today and is a rewrite later:

1. Self-describing tile header.
2. Per-tile version field.
3. Per-block effect annotation, plus `harmless-if-not-applicable`.
4. One commit point per request.
5. `pattern_key = (normalizer_version, canonical_form)`.
6. Explicit per-request service class (`durability`, `max_staleness`, `shedable`, `recomputable`).

## Local measurement receipts (moved 2026-12-01)

The executable sections above cite local measurement work. Those citations name files under
`.scratch/`, which is research workspace rather than shipped behaviour, so they are kept here,
tagged with the line numbers they held before this move, instead of shipping as part of the public
interface. Nothing was deleted: each block below is the exact original text, and the surrounding
sentences in the sections above still say what was measured and what it does not prove.

```
before l.40   (physical backend policy)
away (`.scratch/750/REPORT.md`). Only layouts admitted under Cost carry credit, so a layout

before l.100,l.102   (current executable read slice)
(`.scratch/3191/supervisor-session.json`). A later ordinary placement makes the learned layout
blocks unchanged (`.scratch/3191/supervisor-write-after-learn.json`).

before l.199   (read truncation, layer 1 of 3)
  `python .scratch/1768/verify_1779.py after` and `python .scratch/1768/probe_cells.py after`.

before l.208   (write split, layer 2 of 3)
  `python .scratch/1768/probe_stitch.py` (its middle read shows `order 150` with lines `[50, 150]`).

before l.218   (cross-request stitching, layer 3 of 3)
  Reproduce: `python .scratch/1768/probe_stitch.py` (the stitched pairs and their
  `existed as a revision?` column).

before l.501   (a fifth read can displace a covering path under default Work)
pressure, not an argument for disabling small-page learning. See `.scratch/3045/RESULT.md` for
exact reproduction, `probe.py` and `evidence.json` in the same directory.

before l.511,l.512   (measured candidate: cancel keeps the order number)
The programs are `.scratch/3020/order.json` (placement, unchanged) and `.scratch/3032/cancel.json`
(cancellation), running on the `.scratch/3020/schema.json` catalog. The cancellation program selects an

before l.562   (measured candidate: evidence)
`.scratch/3032/RESULT.md` is the account; `retain.out` (rc 0) and `delete.out` (rc 1 with three business
failures) are the paired receipts against the published delete-and-release behaviour, and
`boundaries2.out`, `lost-cancel.out` and `schema-boundary.out` hold the boundary probes. All of it uses
pre-existing release binaries; the numbers quoted here are cold-read values from those files.
```
