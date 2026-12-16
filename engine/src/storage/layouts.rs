//! Disposable learned physical projections, stored in the same transaction as
//! authoritative rows. Bounded incremental builds never serve partial coverage.
use super::cost::{DiskPolicy, Evidence, Investment, Model};
use crate::adaptive::{query_keys, Pattern};
use crate::query::{CandidateRows, Find, ReadWork};
use redb::{ReadableTable, TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::time::Instant;

pub(super) const META: TableDefinition<&str, &[u8]> = TableDefinition::new("flashdb.layouts.v1");
const DATA: TableDefinition<&[u8], &[u8]> = TableDefinition::new("flashdb.covering.v1");
// #356: how many learned projections may hold a slot at once. #1047b showed
// that at four, the fifth and sixth tenants of one child table never obtain a
// layout at all (`needs_tick` requires `specs.len() < MAX_SPECS`) and the
// shortfall is silent: no eviction, no refusal, no retry hold. This stays the
// default; `FLASHDB_MAX_SPECS` raises it for the admission measurement, and
// `FLASHDB_LAYOUT_ADMISSION=shared` (below) is the other candidate answer.
const DEFAULT_MAX_SPECS: usize = 4;
// A registry is loaded from disk and was written by a process whose slot
// budget we cannot observe, so the reader accepts up to this many and the
// writer reports its own limit in the stats. Beyond sixteen live projections
// over one child table the registry itself approaches `REGISTRY_BYTES`.
const MAX_SPECS_LIMIT: usize = 16;
const STEP_ROWS: usize = 128;
const STEP_BYTES: usize = 256 * 1024;
const DEFAULT_BUDGET: u64 = 64 * 1024 * 1024;
// Four legal layouts can each repeat 8 equality, 64 ordering and 128 covered
// field names of up to 128 bytes. The reader and writer share this bound.
const REGISTRY_BYTES: usize = 128 * 1024;
fn error(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}
/// #356: `FLASHDB_MAX_SPECS` raises the slot budget for measurement. An
/// unparsable or out-of-range value falls back to the shipped default rather
/// than to zero: a typo must not silently disable the layer.
fn max_specs_from_env() -> usize {
    match std::env::var("FLASHDB_MAX_SPECS") {
        Ok(raw) => match raw.trim().parse::<usize>() {
            Ok(n) => clamp_max_specs(n),
            Err(_) => DEFAULT_MAX_SPECS,
        },
        Err(_) => DEFAULT_MAX_SPECS,
    }
}

/// #1254: the accepted range for `FLASHDB_MAX_SPECS`. Out of range falls back
/// to the shipped default rather than to zero or to the limit: a typo must not
/// silently disable the layer, and it must not silently widen it either.
fn clamp_max_specs(requested: usize) -> usize {
    if (1..=MAX_SPECS_LIMIT).contains(&requested) {
        requested
    } else {
        DEFAULT_MAX_SPECS
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Spec {
    id: u64,
    entity: String,
    /// #1047: entity of the block this layout was learned against as a join
    /// source. Empty without a join, and always empty under
    /// `LayoutIdentity::Join`, so registries written before this change load
    /// as old-identity layouts instead of silently changing meaning.
    #[serde(default)]
    parent: String,
    /// #1281: canonical parent predicate values. Empty in every registry
    /// written with the switch off, so old registries load as old-identity
    /// layouts instead of silently regrouping.
    #[serde(default)]
    parent_pred: String,
    fields: Vec<String>,
    #[serde(default)]
    order: Vec<String>,
    cover: Vec<String>,
    cursor: Option<u64>,
    ready: bool,
    retired: bool,
    bytes: u64,
    #[serde(default)]
    last_use: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cost: Option<Investment>,
}
impl Spec {
    fn entry(&self, handle: u64, row: &Map<String, Value>) -> io::Result<(Vec<u8>, Vec<u8>)> {
        let values: Vec<_> = self
            .fields
            .iter()
            .map(|f| row.get(f).unwrap_or(&Value::Null))
            .collect();
        let mut key = self.id.to_be_bytes().to_vec();
        key.extend_from_slice(&Sha256::digest(serde_json::to_vec(&values).map_err(error)?));
        super::ordered::append_values(
            &mut key,
            self.order.iter().map(|field| {
                if field == "_ref" {
                    Value::from(handle)
                } else {
                    row.get(field).cloned().unwrap_or(Value::Null)
                }
            }),
        )?;
        key.extend_from_slice(&handle.to_be_bytes());
        let projection: Map<_, _> = self
            .cover
            .iter()
            .map(|f| (f.clone(), row.get(f).cloned().unwrap_or(Value::Null)))
            .collect();
        Ok((key, serde_json::to_vec(&projection).map_err(error)?))
    }
}
#[derive(Default)]
struct Observation {
    scans: u64,
    rows: u64,
    matched: u64,
    cover: BTreeSet<String>,
    last: u64,
    cost: Evidence,
}
impl Observation {
    fn eligible(&self, policy: DiskPolicy, model: &Model) -> bool {
        match policy {
            DiskPolicy::Work => {
                self.scans >= 3 && self.rows >= 192 && self.matched.saturating_mul(4) < self.rows
            }
            DiskPolicy::Cost => self.cost.eligible(model),
        }
    }
}

/// #1047: what identifies a learned physical layout.
///
/// `Join` is #1033's identity: the child entity, the predicate/join column
/// names and the ordering. Two requests that differ only in which table they
/// join against are one identity under it, which is why the layout layer could
/// not be said to learn anything about the parent.
///
/// `Pair` adds the entity of the joined block. It is **not** the default: #1047b
/// measured six tenants sharing four slots, and with the parent in the identity
/// a fifth and sixth tenant never obtain a covering layout at all while the
/// first four rebuild the same child projection once per parent (24000 rows
/// built instead of 6000, 4 specs instead of 1, direct work 262200 rows examined
/// instead of 88533). The identity can express the parent; admission cannot pay
/// for it until #356 enlarges the slot budget, so `Join` stays the default and
/// the new identity is opt-in through `FLASHDB_LAYOUT_IDENTITY=pair`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum LayoutIdentity {
    Pair,
    #[default]
    Join,
}
impl LayoutIdentity {
    pub(super) fn from_env() -> Self {
        match std::env::var("FLASHDB_LAYOUT_IDENTITY").as_deref() {
            Ok("pair") => Self::Pair,
            _ => Self::Join,
        }
    }
    fn names_parent(self) -> bool {
        self == Self::Pair
    }
}

/// #356: how a slot is granted once an observation is eligible.
///
/// `Slotted` is the shipped rule: one identity, one slot, and the identity
/// under `LayoutIdentity::Pair` names the parent, so six tenants of one child
/// table want six slots.
///
/// `Shared` keeps the parent in the observation -- demand per parent is what
/// makes a starving tenant visible -- but lets one projection answer every
/// parent with the same child shape. The projection is built by scanning the
/// whole child entity, so its entries already contain every tenant's rows;
/// making the parent part of the *physical* identity bought a second copy of
/// the same bytes, which is what #1047b measured as 24000 rows built instead
/// of 6000. If a parent needs a column the projection does not yet carry, the
/// cover is widened and the projection rebuilds once -- one rebuild, not one
/// copy per tenant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Admission {
    #[default]
    Slotted,
    Shared,
}
impl Admission {
    pub(super) fn from_env() -> Self {
        match std::env::var("FLASHDB_LAYOUT_ADMISSION").as_deref() {
            Ok("shared") => Self::Shared,
            _ => Self::Slotted,
        }
    }
    fn shares_parent(self) -> bool {
        self == Self::Shared
    }
}

/// #1924 arm B: rows one `tick()` may advance a projection by.
///
/// The shipped `STEP_ROWS` is 128, so a 12,000-row entity needs ~94 ticks and
/// a tick is one request: four waiting projections take ~376 requests before
/// the last is ready. This reads the same bound from `FLASHDB_BUILD_STEP` so
/// the throughput arm changes that one number and nothing else. The retired-
/// layout reclaim above still uses the constant, so cleanup cost does not
/// move with it.
fn build_step_rows_from_env() -> usize {
    match std::env::var("FLASHDB_BUILD_STEP").as_deref() {
        Ok("512") => 512,
        _ => STEP_ROWS,
    }
}

/// #1281: whether the parent block's predicate *values* join the layout
/// identity.
///
/// `Off` is the shipped default: `DiskPattern::parent_pred` is empty for every
/// pattern, so every identity is exactly what it was before this flag existed.
///
/// `Blank` exists only to be a control. It runs the whole new code path -- the
/// extra field is present and matched -- but renders the value empty, so it
/// must be indistinguishable from `Off` in every reading. If `On` differs from
/// `Off` while `Blank` matches `Off`, the difference is the value and not the
/// mere presence of another dimension. That is the separation the parent asked
/// for, and without it "the value helped" is not supported by the reading.
///
/// The switch is read once per process, like `LayoutIdentity` and `Admission`,
/// so a single reading cannot mix two identities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ParentValues {
    #[default]
    Off,
    Blank,
    On,
}
impl ParentValues {
    fn from_env() -> Self {
        match std::env::var("FLASHDB_PARENT_PRED_VALUES").as_deref() {
            Ok("1") => Self::On,
            Ok("blank") => Self::Blank,
            _ => Self::Off,
        }
    }
    /// Whether the value dimension is part of the identity at all.
    fn named(self) -> bool {
        self != Self::Off
    }
    /// Whether the *value* is rendered into it. `Blank` names the dimension
    /// but never fills it.
    fn rendered(self) -> bool {
        self == Self::On
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct DiskPattern {
    entity: String,
    /// Entity of the block named by `join.from`; empty without a join and
    /// always empty under `LayoutIdentity::Join`.
    parent: String,
    /// #1281: the *values* the parent block filters on, canonicalised. Empty
    /// unless `FLASHDB_PARENT_PRED_VALUES` is on. Under the default this field
    /// never differs from empty, so every identity below is unchanged.
    parent_pred: String,
    fields: Vec<String>,
    order: Vec<String>,
}
impl From<&Spec> for DiskPattern {
    fn from(spec: &Spec) -> Self {
        Self {
            entity: spec.entity.clone(),
            parent: spec.parent.clone(),
            parent_pred: spec.parent_pred.clone(),
            fields: spec.fields.clone(),
            order: spec.order.clone(),
        }
    }
}
struct Rejection {
    failures: u8,
    retry_at: u64,
    last: u64,
}
impl DiskPattern {
    /// `blocks` maps a block name to the entity it reads. It is what makes the
    /// join source resolvable: `Find.join.from` names a block, not a table.
    fn from_find(
        find: &Find,
        blocks: &BTreeMap<String, String>,
        identity: LayoutIdentity,
        parent_find: Option<&Find>,
        params: &BTreeMap<String, Value>,
        parent_values: ParentValues,
    ) -> Option<Self> {
        let fields = if find.predicates.is_empty() && find.join.is_none() {
            Vec::new()
        } else {
            Pattern::from_find(find)?.fields
        };
        let parent = match &find.join {
            Some(join) if identity.names_parent() => {
                blocks.get(&join.from).cloned().unwrap_or_default()
            }
            _ => String::new(),
        };
        let parent_pred = match parent_find
            .filter(|_| parent_values.named() && !parent.is_empty())
        {
            Some(source) if parent_values.rendered() => parent_predicates(source, params)?,
            // `Blank`: the dimension is present and empty. Nothing is read, so
            // an unresolvable predicate cannot refuse the pattern here either.
            Some(_) => String::new(),
            None => String::new(),
        };
        Some(Self {
            entity: find.entity.clone(),
            parent,
            parent_pred,
            fields,
            order: find.order_by.clone(),
        })
    }
}

/// #1281: a canonical, order-independent rendering of the parent block's
/// predicate *values*.
///
/// `Pattern::from_find` (`adaptive.rs:22-27`) collects `predicates.keys()`, so
/// two parents filtering `segment` on `main` and on `alt` produce one identity.
/// This is what makes them two, while the shipped default (empty string) keeps
/// them one.
///
/// Only equality predicates are renderable: a `Binding::Param` is resolved
/// through the request's own `params`, exactly as the read path resolves it. A
/// value that does not resolve is not guessed at -- the pattern is refused, so
/// an unresolvable parent predicate can never key a layout by an accident.
/// A filter predicate (range, inequality, disjunction) is not renderable either,
/// and for the same reason: it has no single value, so `resolve` refuses it and
/// the pattern is refused with it (#1441).
/// That keeps the new syntax out of layout identity (the default switch is off
/// anyway, so nothing below is reachable in the shipped configuration).
fn parent_predicates(source: &Find, params: &BTreeMap<String, Value>) -> Option<String> {
    let mut parts = Vec::with_capacity(source.predicates.len());
    for (field, binding) in &source.predicates {
        let value = binding.resolve(params).ok()?;
        parts.push(format!(
            "{field}={}",
            serde_json::to_string(value).unwrap_or_default()
        ));
    }
    // `BTreeMap` iterates in key order, so this string is stable across runs
    // and across the writer/reader boundary.
    Some(parts.join("&"))
}

#[derive(Default, Clone, Serialize)]
pub struct PhysicalStats {
    pub enabled: bool,
    pub budget_bytes: u64,
    pub charged_bytes: u64,
    pub ready: usize,
    pub building: usize,
    pub retiring: usize,
    pub rows_built: u64,
    pub rows_maintained: u64,
    /// #1858: rows any read examined, whichever access path served it and
    /// whether or not learning was enabled. Recorded from `observe_with`,
    /// which every completed read reaches, so an OFF arm and an ON arm report
    /// the same quantity. Observational: nothing reads it back.
    pub rows_examined: u64,
    pub entries_changed: u64,
    pub covering_reads: u64,
    pub secondary_reads: u64,
    pub ordered_reads: u64,
    pub policy: DiskPolicy,
    pub cost_probes: u64,
    pub cost_admissions: u64,
    pub cost_evictions: u64,
    pub budget_refusals: u64,
    pub retry_holds: u64,
    pub observed_commit_ns: Option<u64>,
    pub estimated_entry_ns: Option<u64>,
    pub cost_samples: u64,
    /// #978: rent is a signal, not a gate, so it is reported. Lifetime total
    /// collected, not what happens to be still held: admission drops the
    /// observation, and a signal is worthless if it zeroes at that moment.
    pub cost_rent_ns: u64,
    /// Sum of the remaining bounded credit of the priced layouts. This is the
    /// eviction edge; it still decides which layout retires.
    pub cost_credit_ns: u64,
    pub cleanup_ns: u64,
    pub build_ns: u64,
    pub build_step_rows: usize,
    /// Durability barriers for standalone physical-build transactions.
    pub build_commit_ns: u64,
    /// Whole authoritative group commits, not attributed marginal layout cost.
    pub authoritative_commit_ns: u64,
    pub maintenance_ns: u64,
    pub cleanup_rows: u64,
    pub evictions: u64,
    /// #356: the slot budget this process ran with, so a reading carries the
    /// budget rather than relying on how the probe was invoked.
    pub max_specs: usize,
}
pub(super) struct Layouts {
    specs: Vec<Spec>,
    next: u64,
    enabled: bool,
    budget: u64,
    observations: BTreeMap<DiskPattern, Observation>,
    clock: u64,
    stats: PhysicalStats,
    policy: DiskPolicy,
    model: Model,
    rejections: BTreeMap<DiskPattern, Rejection>,
    pending_builds: BTreeSet<u64>,
    /// #1047: which fields make up a layout identity. Read once, so a reading
    /// cannot mix two identities inside the same session.
    identity: LayoutIdentity,
    /// #978: lifetime rent actually collected. Held here rather than read off
    /// `observations`, because admission removes the observation and a demoted
    /// signal must not go to zero at the moment it first decides something.
    rent_ns: u64,
    /// #356: how a slot is granted. Read once for the same reason as
    /// `identity` -- a reading must not mix two admission rules.
    admission: Admission,
    /// #356: the live slot budget. `DEFAULT_MAX_SPECS` unless
    /// `FLASHDB_MAX_SPECS` says otherwise.
    max_specs: usize,
    /// #1281: whether a parent block's predicate values key the identity.
    /// `Off` unless `FLASHDB_PARENT_PRED_VALUES` is `1` (on) or `blank`
    /// (control).
    parent_values: ParentValues,
    /// #1858: whether a learned layout may *serve* a read. Observation and
    /// building are gated by `enabled`, never by this, so the arm that turns
    /// this off pays every build cost and reaps no reuse. That is the only
    /// way to tell "the build cost outweighed the reuse" from "reuse never
    /// happened" with counters instead of an argument.
    use_learned: bool,
    /// #1924 arm B: how many rows one `tick()` may advance a projection by.
    /// `STEP_ROWS` (128) unless `FLASHDB_BUILD_STEP` says otherwise. The
    /// retired-layout reclaim above deliberately keeps the constant, so
    /// cleanup cost does not move with this.
    build_step_rows: usize,
}
impl Default for Layouts {
    fn default() -> Self {
        Self {
            specs: Vec::new(),
            next: 1,
            enabled: true,
            budget: DEFAULT_BUDGET,
            observations: BTreeMap::new(),
            clock: 0,
            stats: PhysicalStats::default(),
            policy: DiskPolicy::Work,
            model: Model::default(),
            rejections: BTreeMap::new(),
            pending_builds: BTreeSet::new(),
            identity: LayoutIdentity::from_env(),
            rent_ns: 0,
            admission: Admission::from_env(),
            max_specs: max_specs_from_env(),
            parent_values: ParentValues::from_env(),
            use_learned: true,
            build_step_rows: build_step_rows_from_env(),
        }
    }
}
impl Layouts {
    pub fn record_commit(&mut self, elapsed: std::time::Duration, physical: bool) {
        let ns = elapsed.as_nanos().min(u64::MAX as u128) as u64;
        let total = if physical {
            &mut self.stats.build_commit_ns
        } else {
            &mut self.stats.authoritative_commit_ns
        };
        *total = total.saturating_add(ns);
        if self.policy == DiskPolicy::Cost {
            self.model.commit(ns);
        }
        let pending = std::mem::take(&mut self.pending_builds);
        let share = ns / (pending.len().max(1) as u64);
        let mut rejected = Vec::new();
        for spec in &mut self.specs {
            if pending.contains(&spec.id) {
                if let Some(cost) = spec
                    .cost
                    .as_mut()
                    .filter(|_| self.policy == DiskPolicy::Cost)
                {
                    cost.build(share);
                    if cost.credit_ns == 0 && !spec.retired {
                        spec.retired = true;
                        spec.ready = false;
                        rejected.push(DiskPattern::from(&*spec));
                    }
                }
            }
        }
        for pattern in rejected {
            self.reject(pattern);
            self.stats.cost_evictions += 1;
        }
    }
    pub fn load(table: &impl ReadableTable<&'static str, &'static [u8]>) -> io::Result<Self> {
        Self::load_with(table, max_specs_from_env())
    }

    /// #356: `load` with an explicit slot budget. The budget is a parameter
    /// rather than read from the environment so a test can exercise a wider
    /// registry without mutating process-global state that other tests share.
    fn load_with(
        table: &impl ReadableTable<&'static str, &'static [u8]>,
        max_specs: usize,
    ) -> io::Result<Self> {
        let mut result = Self::default();
        result.max_specs = max_specs;
        if let Some(record) = table.get("state").map_err(error)? {
            if record.value().len() > REGISTRY_BYTES {
                return Err(error("layout metadata exceeds 128 KiB"));
            }
            let (next, mut specs): (u64, Vec<Spec>) =
                serde_json::from_slice(record.value()).map_err(error)?;
            // Ruling #1254: the shipped default is unchanged. A registry
            // written by a process with a wider `FLASHDB_MAX_SPECS` can only
            // be read back by a process configured at least that wide;
            // otherwise this is the pre-#356 hard error rather than a silent
            // partial load. `MAX_SPECS_LIMIT` still bounds what the variable
            // may ask for.
            if specs.len() > result.max_specs || next == 0 {
                return Err(error("invalid layout registry"));
            }
            let mut ids = BTreeSet::new();
            for spec in &specs {
                if spec.id == 0
                    || spec.id >= next
                    || !ids.insert(spec.id)
                    || spec.entity.len() > 128
                    || (spec.fields.is_empty() && spec.order.is_empty())
                    || spec.fields.len() > 8
                    || spec.cover.len() > 128
                    || spec.order.len() > 64
                    || spec.fields.iter().chain(&spec.cover).any(|f| f.len() > 128)
                    || !spec.fields.iter().all(|f| spec.cover.contains(f))
                    || !spec
                        .order
                        .iter()
                        .all(|f| f == "_ref" || spec.cover.contains(f))
                {
                    return Err(error("invalid physical projection"));
                }
            }
            for spec in &mut specs {
                if spec.cost.as_ref().is_some_and(|cost| !cost.compatible()) {
                    spec.cost = None;
                }
            }
            result.next = next;
            result.clock = specs.iter().map(|s| s.last_use).max().unwrap_or(0);
            // Ruling #1254: no retirement-on-load. The check above already
            // rejects a registry wider than the live budget, so a loop that
            // retired the excess could never run -- it would be dead code
            // behind a condition the guard has just falsified. A registry is
            // only readable by a process configured at least as wide as the
            // one that wrote it; anything else is the pre-#356 hard error.
            result.specs = specs;
        }
        Ok(result)
    }
    pub fn save(&self, txn: &WriteTransaction) -> io::Result<()> {
        crate::budget::encoded_size(
            &(self.next, &self.specs),
            REGISTRY_BYTES,
            "layout metadata exceeds 128 KiB",
        )
        .map_err(error)?;
        let bytes = serde_json::to_vec(&(self.next, &self.specs)).map_err(error)?;
        txn.open_table(META)
            .map_err(error)?
            .insert("state", bytes.as_slice())
            .map_err(error)?;
        Ok(())
    }
    pub fn configure(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.observations.clear();
    }
    /// #1858: turn *serving* off without turning observation or building off.
    /// The layouts already learned keep being maintained, so this arm pays the
    /// same build work as one that serves.
    pub fn configure_learning_use(&mut self, use_learned: bool) {
        self.use_learned = use_learned;
    }
    pub fn configure_policy(&mut self, policy: DiskPolicy) {
        // Layouts learned under a fixed rule (or before this instance had a
        // priced investment) carry no cost account. Retiring them here threw
        // away paid work at a documented entry point: on this shape the RAM
        // layer answers first, so admission cannot buy them back. They now
        // keep serving under the same accounting they already had -- no cost
        // account, exactly as under the Work policy -- while every layout
        // admitted *under* cost is still priced, maintained and evicted by
        // credit. Their build was already bounded by `budget` and `MAX_SPECS`.
        self.policy = policy;
        self.observations.clear();
    }
    fn reject(&mut self, pattern: DiskPattern) {
        if self.rejections.len() >= 32 && !self.rejections.contains_key(&pattern) {
            let victim = self
                .rejections
                .iter()
                .min_by_key(|(_, rejection)| rejection.last)
                .map(|(pattern, _)| pattern.clone())
                .unwrap();
            self.rejections.remove(&victim);
        }
        let failures = self
            .rejections
            .get(&pattern)
            .map_or(1, |rejection| rejection.failures.saturating_add(1));
        let delay = 32u64 << failures.saturating_sub(1).min(7);
        self.rejections.insert(
            pattern.clone(),
            Rejection {
                failures,
                retry_at: self.clock.saturating_add(delay),
                last: self.clock,
            },
        );
        self.observations.remove(&pattern);
    }
    pub fn maintains(&self, entity: &str) -> bool {
        self.specs.iter().any(|s| !s.retired && s.entity == entity)
    }
    pub fn has_specs(&self) -> bool {
        !self.specs.is_empty()
    }
    pub fn stats(&self) -> PhysicalStats {
        let mut stats = self.stats.clone();
        stats.enabled = self.enabled;
        stats.budget_bytes = self.budget;
        stats.policy = self.policy;
        stats.max_specs = self.max_specs;
        stats.build_step_rows = self.build_step_rows;
        stats.observed_commit_ns = (self.model.samples > 0).then_some(self.model.commit_ns);
        stats.estimated_entry_ns = (self.model.entry_ns > 0).then_some(self.model.entry_ns);
        stats.cost_samples = self.model.samples;
        if self.policy == DiskPolicy::Cost {
            // #978: report the signal. Rent is what `base` used to gate on and
            // credit is what still evicts, so both stay visible after the gate
            // stopped deciding admission.
            stats.cost_rent_ns = self.rent_ns;
            stats.cost_credit_ns = self
                .specs
                .iter()
                .filter_map(|spec| spec.cost.as_ref())
                .fold(0u64, |total, cost| total.saturating_add(cost.credit_ns));
        }
        for spec in &self.specs {
            stats.charged_bytes += spec.bytes;
            if spec.retired {
                stats.retiring += 1;
            } else if spec.ready {
                stats.ready += 1;
            } else {
                stats.building += 1;
            }
        }
        stats
    }
    /// `parents` maps a block name to the entity it reads, so a join's `from`
    /// resolves to a table. Without it the parent is unknowable here: `Find`
    /// names a block, not an entity.
    /// #1281: `finds` and `params` are what let a child block reach its
    /// source parent's predicate *values*. With `FLASHDB_PARENT_PRED_VALUES`
    /// off (the default) they are not read, so the shipped path is unchanged.
    pub fn observe_with(
        &mut self,
        find: &Find,
        parents: &BTreeMap<String, String>,
        finds: &BTreeMap<String, Find>,
        params: &BTreeMap<String, Value>,
        work: &ReadWork,
    ) {
        // #1858: examined rows are a property of the workload, not of the
        // layer, so this is recorded before the `enabled` gate. A learning-off
        // arm must be able to report the same quantity as a learning-on arm,
        // or the two arms cannot be compared at all.
        self.stats.rows_examined = self
            .stats
            .rows_examined
            .saturating_add(work.rows_examined);
        if !self.enabled {
            return;
        }
        let source = find.join.as_ref().and_then(|join| finds.get(&join.from));
        let Some(pattern) = DiskPattern::from_find(
            find,
            parents,
            self.identity,
            source,
            params,
            self.parent_values,
        ) else {
            return;
        };
        self.clock = self.clock.saturating_add(1);
        let shares = self.admission.shares_parent();
        if let Some(position) = self.specs.iter().position(|s| {
            !s.retired
                && s.entity == pattern.entity
                && (shares || s.parent == pattern.parent)
                && (shares || s.parent_pred == pattern.parent_pred)
                && s.fields == pattern.fields
                && s.order == pattern.order
        }) {
            // #356: one child-shaped projection can answer every tenant of
            // that child, because the build scans the whole child entity. If
            // this tenant needs a column the projection does not carry yet,
            // widen the cover and rebuild once. Serving a narrower projection
            // instead would answer the query while reporting a covering path,
            // which is the failure the per-read path table exists to catch.
            if shares {
                let missing: Vec<String> = needed(find)
                    .into_iter()
                    .filter(|field| !self.specs[position].cover.contains(field))
                    .collect();
                if !missing.is_empty() {
                    let spec = &mut self.specs[position];
                    spec.cover.extend(missing);
                    spec.cover.sort();
                    spec.cover.dedup();
                    spec.cursor = None;
                    spec.ready = false;
                }
            }
            let spec = &mut self.specs[position];
            spec.last_use = self.clock;
            let used = work.access_path == "learned_covering"
                || work.access_path == "learned_disk_secondary";
            if let Some(cost) = spec
                .cost
                .as_mut()
                .filter(|_| self.policy == DiskPolicy::Cost)
            {
                if (!spec.ready || used) && cost.read(find, work, spec.ready) {
                    spec.retired = true;
                    spec.ready = false;
                    let pattern = DiskPattern::from(&*spec);
                    self.stats.cost_evictions += 1;
                    self.reject(pattern);
                }
            }
            return;
        }
        if self
            .rejections
            .get(&pattern)
            .is_some_and(|rejection| self.clock < rejection.retry_at)
        {
            self.stats.retry_holds += 1;
            return;
        }
        if self.observations.len() >= 32 && !self.observations.contains_key(&pattern) {
            let victim = self
                .observations
                .iter()
                .min_by_key(|(_, o)| o.last)
                .map(|(p, _)| p.clone())
                .unwrap();
            self.observations.remove(&victim);
        }
        let observation = self.observations.entry(pattern).or_default();
        observation.scans += 1;
        observation.rows += work.rows_examined;
        observation.matched += work.rows_returned as u64;
        observation.last = self.clock;
        let before = observation.cost.rent_ns();
        let changed = self.policy == DiskPolicy::Cost && observation.cost.observe(find, work);
        if changed && self.policy == DiskPolicy::Cost {
            observation.cover.clear();
        }
        observation.cover.extend(needed(find));
        // #978: `Evidence::rent_ns` is a lifetime total, so the difference
        // across this read is what this read paid. Taking it here, into a
        // Layouts-level total, is what keeps the signal non-zero after
        // admission drops the observation.
        let paid = observation.cost.rent_ns().saturating_sub(before);
        if self.policy == DiskPolicy::Cost {
            self.rent_ns = self.rent_ns.saturating_add(paid);
        }
    }
    pub fn needs_tick(&self) -> bool {
        self.specs.iter().any(|s| !s.ready || s.retired)
            || (self.enabled
                && (self.specs.len() < self.max_specs
                    || self
                        .specs
                        .iter()
                        .any(|s| self.clock.saturating_sub(s.last_use) >= 32))
                && self
                    .observations
                    .values()
                    .any(|o| o.eligible(self.policy, &self.model)))
            || (self.enabled
                && self.policy == DiskPolicy::Cost
                && self.model.samples == 0
                && self
                    .observations
                    .values()
                    .any(|observation| observation.cost.potential()))
    }
    pub fn candidates(
        &mut self,
        table: &impl ReadableTable<&'static [u8], &'static [u8]>,
        find: &Find,
        params: &BTreeMap<String, Value>,
        blocks: &BTreeMap<String, Vec<Value>>,
        parents: &BTreeMap<String, String>,
        finds: &BTreeMap<String, Find>,
    ) -> io::Result<Option<CandidateRows>> {
        if !self.enabled || !self.use_learned {
            return Ok(None);
        }
        // #1281: serving must use the same identity the observation used, or a
        // layout learned for one parent's value range would answer another's.
        let source = find.join.as_ref().and_then(|join| finds.get(&join.from));
        let Some(pattern) = DiskPattern::from_find(
            find,
            parents,
            self.identity,
            source,
            params,
            self.parent_values,
        ) else {
            return Ok(None);
        };
        let shares = self.admission.shares_parent();
        let Some(spec) = self
            .specs
            .iter()
            .filter(|s| {
                s.ready
                    && !s.retired
                    && s.entity == pattern.entity
                    && (shares || s.parent == pattern.parent)
                    && (shares || s.parent_pred == pattern.parent_pred)
                    && s.fields == pattern.fields
                    && (s.order.is_empty() || s.order == pattern.order)
            })
            .max_by_key(|s| !s.order.is_empty())
        else {
            return Ok(None);
        };
        let covering = needed(find).iter().all(|field| spec.cover.contains(field));
        if !spec.order.is_empty() {
            let result = super::ordered::lookup(
                table,
                spec.id,
                &spec.fields,
                covering,
                find,
                params,
                blocks,
            )?;
            if result.is_some() {
                self.stats.ordered_reads += 1;
                if covering {
                    self.stats.covering_reads += 1;
                } else {
                    self.stats.secondary_reads += 1;
                }
            }
            return Ok(result);
        }
        let mut handles = BTreeSet::new();
        let mut documents = BTreeMap::new();
        let mut charge = 0usize;
        for values in query_keys(find, params, blocks, &spec.fields)? {
            let mut prefix = spec.id.to_be_bytes().to_vec();
            prefix.extend_from_slice(&Sha256::digest(serde_json::to_vec(&values).map_err(error)?));
            let mut start = prefix.clone();
            start.extend_from_slice(&0u64.to_be_bytes());
            let mut end = prefix;
            end.extend_from_slice(&u64::MAX.to_be_bytes());
            for item in table
                .range(start.as_slice()..=end.as_slice())
                .map_err(error)?
            {
                let (key, value) = item.map_err(error)?;
                let key = key.value();
                if key.len() != 48 {
                    return Err(error("invalid learned projection key"));
                }
                let handle = u64::from_be_bytes(key[40..].try_into().unwrap());
                if handles.insert(handle) {
                    charge =
                        charge.saturating_add(128 + if covering { value.value().len() } else { 0 });
                    if handles.len() > 65_536 || charge > 8 * 1024 * 1024 {
                        return Ok(None);
                    }
                    if covering {
                        documents.insert(handle, value.value().to_vec());
                    }
                }
            }
        }
        if covering {
            self.stats.covering_reads += 1;
        } else {
            self.stats.secondary_reads += 1;
        }
        Ok(Some(CandidateRows {
            handles: handles.into_iter().collect(),
            documents,
            access_path: if covering {
                "learned_covering"
            } else {
                "learned_disk_secondary"
            },
        }))
    }

    /// Called inside the authoritative transaction before changing a source row.
    /// Builds and ready projections are both maintained, including handles past
    /// and before the build cursor. Publication at end-of-scan is therefore safe.
    pub fn changed(
        &mut self,
        txn: &WriteTransaction,
        entity: &str,
        handle: u64,
        before: Option<&[u8]>,
        after: Option<&[u8]>,
    ) -> io::Result<()> {
        if !self.specs.iter().any(|s| !s.retired && s.entity == entity) {
            return Ok(());
        }
        let started = Instant::now();
        let before = before
            .map(serde_json::from_slice::<Map<String, Value>>)
            .transpose()
            .map_err(error)?;
        let after = after
            .map(serde_json::from_slice::<Map<String, Value>>)
            .transpose()
            .map_err(error)?;
        let active = self
            .specs
            .iter()
            .filter(|spec| !spec.retired && spec.entity == entity)
            .count()
            .max(1) as u64;
        let parse_share = started.elapsed().as_nanos().min(u64::MAX as u128) as u64 / active;
        let mut rejected = Vec::new();
        let mut total = self.specs.iter().map(|s| s.bytes).sum::<u64>();
        let mut data = txn.open_table(DATA).map_err(error)?;
        for spec in &mut self.specs {
            if spec.retired || spec.entity != entity {
                continue;
            }
            self.stats.rows_maintained += 1;
            let entry_started = spec
                .cost
                .as_ref()
                .filter(|_| self.policy == DiskPolicy::Cost)
                .map(|_| Instant::now());
            let old = before.as_ref().map(|r| spec.entry(handle, r)).transpose()?;
            let new = after.as_ref().map(|r| spec.entry(handle, r)).transpose()?;
            if old == new {
                if let (Some(cost), Some(started)) = (&mut spec.cost, entry_started) {
                    if cost.maintain(
                        parse_share.saturating_add(
                            started.elapsed().as_nanos().min(u64::MAX as u128) as u64,
                        ),
                    ) {
                        spec.retired = true;
                        spec.ready = false;
                        rejected.push((DiskPattern::from(&*spec), false));
                    }
                }
                continue;
            }
            if let Some((key, _)) = old {
                if let Some(value) = data.remove(key.as_slice()).map_err(error)? {
                    let size = (key.len() + value.value().len() + 128) as u64;
                    spec.bytes = spec.bytes.saturating_sub(size);
                    total = total.saturating_sub(size);
                    self.stats.entries_changed += 1;
                }
            }
            if let Some((key, value)) = new {
                let size = (key.len() + value.len() + 128) as u64;
                if total.saturating_add(size) > self.budget {
                    spec.retired = true;
                    spec.ready = false;
                    rejected.push((DiskPattern::from(&*spec), true));
                    continue;
                }
                if let Some(previous) = data
                    .insert(key.as_slice(), value.as_slice())
                    .map_err(error)?
                {
                    let size = (key.len() + previous.value().len() + 128) as u64;
                    spec.bytes = spec.bytes.saturating_sub(size);
                    total = total.saturating_sub(size);
                }
                spec.bytes += size;
                total += size;
                self.stats.entries_changed += 1;
            }
            if let (Some(cost), Some(started)) = (&mut spec.cost, entry_started) {
                let estimated_io = self.model.commit_ns / 128;
                if cost.maintain(
                    parse_share
                        .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64)
                        .saturating_add(estimated_io),
                ) {
                    spec.retired = true;
                    spec.ready = false;
                    rejected.push((DiskPattern::from(&*spec), false));
                }
            }
        }
        drop(data);
        for (pattern, budget) in rejected {
            self.reject(pattern);
            if budget {
                self.stats.budget_refusals += 1;
            } else {
                self.stats.cost_evictions += 1;
            }
        }
        self.stats.maintenance_ns = self
            .stats
            .maintenance_ns
            .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        Ok(())
    }

    pub fn tick(
        &mut self,
        txn: &WriteTransaction,
        primary: TableDefinition<&[u8], &[u8]>,
    ) -> io::Result<()> {
        let started = Instant::now();
        if self.enabled && self.policy == DiskPolicy::Cost && self.model.samples == 0 {
            // Unknown durability cost is not zero. A tiny, changed advisory
            // record measures a real native commit before a read-only instance
            // can buy a representation. No business row or revision changes.
            let mut meta = txn.open_table(META).map_err(error)?;
            let previous = meta
                .get("cost-probe")
                .map_err(error)?
                .map(|value| value.value().to_vec());
            let value = previous
                .as_deref()
                .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
                .map(u64::from_be_bytes)
                .unwrap_or(0)
                .wrapping_add(1);
            meta.insert("cost-probe", value.to_be_bytes().as_slice())
                .map_err(error)?;
            self.stats.cost_probes += 1;
            return Ok(());
        }
        let mut cold = Vec::new();
        if self.policy == DiskPolicy::Cost {
            for spec in &mut self.specs {
                if !spec.ready && !spec.retired && self.clock.saturating_sub(spec.last_use) >= 32 {
                    spec.retired = true;
                    cold.push(DiskPattern::from(&*spec));
                }
            }
        }
        for pattern in cold {
            self.reject(pattern);
            self.stats.cost_evictions += 1;
        }
        if self.enabled
            && self.specs.len() == self.max_specs
            && !self.specs.iter().any(|s| s.retired)
            && self
                .observations
                .values()
                .any(|o| o.eligible(self.policy, &self.model))
        {
            // Retire the cheapest layout to rebuild, not merely the least
            // recently used one. `bytes` is what the projection has already
            // written and therefore what rebuilding it would cost again, so a
            // block that scanned a few dozen rows can no longer displace a
            // projection that is serving a much larger business query. Idle
            // time only breaks ties between equal costs.
            if let Some(spec) = self
                .specs
                .iter_mut()
                .filter(|s| self.clock.saturating_sub(s.last_use) >= 32)
                .min_by_key(|s| (s.bytes, s.last_use))
            {
                spec.retired = true;
                spec.ready = false;
                self.stats.evictions += 1;
            }
        }
        // Reclaim retired layouts in bounded chunks before admitting new ones.
        if let Some(position) = self.specs.iter().position(|s| s.retired) {
            let id = self.specs[position].id;
            let start = id.to_be_bytes();
            let end = (id + 1).to_be_bytes();
            let mut data = txn.open_table(DATA).map_err(error)?;
            let mut keys = Vec::new();
            let mut charged = 0;
            for item in data
                .range(start.as_slice()..end.as_slice())
                .map_err(error)?
            {
                let (key, value) = item.map_err(error)?;
                charged += key.value().len() + value.value().len() + 128;
                keys.push(key.value().to_vec());
                if keys.len() >= STEP_ROWS || charged >= STEP_BYTES {
                    break;
                }
            }
            let count = keys.len();
            for key in keys {
                data.remove(key.as_slice()).map_err(error)?;
            }
            self.specs[position].bytes = self.specs[position].bytes.saturating_sub(charged as u64);
            self.stats.cleanup_rows += count as u64;
            if count == 0 {
                self.specs.remove(position);
            }
            drop(data);
            self.save(txn)?;
            self.stats.cleanup_ns = self
                .stats
                .cleanup_ns
                .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
            return Ok(());
        }
        if self.enabled && self.specs.len() < self.max_specs {
            let shares = self.admission.shares_parent();
            if let Some((pattern, observation)) = self
                .observations
                .iter()
                .filter(|(_, o)| o.eligible(self.policy, &self.model))
                // #356: under Shared a live projection already answers every
                // tenant of its child shape, so an observation that shape
                // already serves must not buy a second copy of the same bytes.
                // Without this, observations recorded before the first build
                // finished each admit their own identical projection, which is
                // the 24000-rows-built failure with extra steps.
                .filter(|(pattern, _)| {
                    !shares
                        || !self.specs.iter().any(|s| {
                            !s.retired
                                && s.entity == pattern.entity
                                && s.fields == pattern.fields
                                && s.order == pattern.order
                        })
                })
                .max_by_key(|(_, o)| o.rows.saturating_sub(o.matched))
            {
                let id = self.next;
                let cost = if self.policy == DiskPolicy::Cost {
                    self.stats.cost_admissions += 1;
                    Some(Investment::new(&observation.cost, &self.model))
                } else {
                    None
                };
                self.next = self
                    .next
                    .checked_add(1)
                    .ok_or_else(|| error("layout identifiers exhausted"))?;
                self.specs.push(Spec {
                    id,
                    entity: pattern.entity.clone(),
                    parent: pattern.parent.clone(),
                    parent_pred: pattern.parent_pred.clone(),
                    fields: pattern.fields.clone(),
                    order: pattern.order.clone(),
                    cover: observation.cover.iter().cloned().collect(),
                    cursor: None,
                    ready: false,
                    retired: false,
                    bytes: 0,
                    last_use: self.clock,
                    cost,
                });
                let pattern = pattern.clone();
                self.observations.remove(&pattern);
            }
        }
        if let Some(position) = self.specs.iter().position(|s| !s.ready && !s.retired) {
            let step_rows = self.build_step_rows;
            let before_built = self.stats.rows_built;
            let spec = &self.specs[position];
            let mut start = super::btree::entity_prefix(spec.entity.as_bytes())?;
            let end = super::btree::upper(&start);
            start.extend_from_slice(&spec.cursor.map_or(0, |h| h.saturating_add(1)).to_be_bytes());
            let source = txn.open_table(primary).map_err(error)?;
            let mut batch = Vec::new();
            let mut bytes = 0usize;
            let mut exhausted = true;
            for item in source
                .range(start.as_slice()..end.as_slice())
                .map_err(error)?
            {
                let (key, value) = item.map_err(error)?;
                let key = key.value();
                let handle = u64::from_be_bytes(key[key.len() - 8..].try_into().unwrap());
                bytes += value.value().len() + 128;
                batch.push((handle, value.value().to_vec()));
                if batch.len() >= step_rows || bytes >= STEP_BYTES {
                    exhausted = false;
                    break;
                }
            }
            drop(source);
            let mut total = self.specs.iter().map(|s| s.bytes).sum::<u64>();
            let spec = &mut self.specs[position];
            let mut data = txn.open_table(DATA).map_err(error)?;
            for (handle, doc) in batch {
                let row = serde_json::from_slice(&doc).map_err(error)?;
                let (key, value) = spec.entry(handle, &row)?;
                let previous = data
                    .get(key.as_slice())
                    .map_err(error)?
                    .map(|v| (key.len() + v.value().len() + 128) as u64)
                    .unwrap_or(0);
                let size = (key.len() + value.len() + 128) as u64;
                if total.saturating_sub(previous).saturating_add(size) > self.budget {
                    spec.retired = true;
                    break;
                }
                data.insert(key.as_slice(), value.as_slice())
                    .map_err(error)?;
                spec.bytes = spec.bytes.saturating_sub(previous) + size;
                total = total.saturating_sub(previous) + size;
                spec.cursor = Some(handle);
                self.stats.rows_built += 1;
            }
            if exhausted && !spec.retired {
                spec.ready = true;
            }
            self.pending_builds.insert(spec.id);
            let elapsed = started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
            if self.policy == DiskPolicy::Cost {
                self.model
                    .build(self.stats.rows_built.saturating_sub(before_built), elapsed);
            }
            let budget_refused = spec.retired;
            if let Some(cost) = spec
                .cost
                .as_mut()
                .filter(|_| self.policy == DiskPolicy::Cost)
            {
                cost.build(elapsed);
                if cost.credit_ns == 0 {
                    spec.retired = true;
                    spec.ready = false;
                }
            }
            let rejected = spec.retired.then(|| DiskPattern::from(&*spec));
            drop(data);
            if let Some(pattern) = rejected {
                self.reject(pattern);
                if budget_refused {
                    self.stats.budget_refusals += 1;
                } else {
                    self.stats.cost_evictions += 1;
                }
            }
        }
        self.stats.build_ns = self
            .stats
            .build_ns
            .saturating_add(started.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        self.save(txn)
    }
}
fn needed(find: &Find) -> BTreeSet<String> {
    find.select
        .iter()
        .chain(&find.order_by)
        .chain(find.predicates.keys())
        .chain(find.join.iter().flat_map(|j| j.on.keys()))
        .filter(|f| f.as_str() != "_ref")
        .cloned()
        .collect()
}
pub(super) fn data() -> TableDefinition<'static, &'static [u8], &'static [u8]> {
    DATA
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Binding, Literal};
    use redb::{Database, ReadableDatabase};

    // #1254 ruling 1: the shipped default is unchanged. A registry may only
    // be read back by a process whose slot budget is at least as wide as the
    // one that wrote it; anything else is the pre-#356 hard error. The wider
    // path is still reachable, but only through an explicit budget, which is
    // what these tests pass in as a parameter.
    //
    // The budget is a function argument rather than `FLASHDB_MAX_SPECS`
    // because `cargo test` runs these in one process: mutating a global env
    // var in one test would silently change the budget another test measured
    // under. That is the same class of mistake as the thread-id temp paths
    // below, which made two tests share a database file.
    static NEXT_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn spec(id: u64, last_use: u64) -> Spec {
        Spec {
            id,
            entity: "Order".into(),
            parent: String::new(),
            parent_pred: String::new(),
            fields: vec!["customer_id".into()],
            order: vec!["created_at".into()],
            cover: vec!["customer_id".into(), "created_at".into()],
            cursor: None,
            ready: true,
            retired: false,
            bytes: 1024,
            last_use,
            cost: None,
        }
    }

    /// Writes `specs` as a registry and reads it back under `max_specs`.
    fn roundtrip(specs: Vec<Spec>, max_specs: usize) -> io::Result<Layouts> {
        let dir = std::env::temp_dir().join(format!(
            "flashdb-layouts-356-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("registry.redb");
        let _ = std::fs::remove_file(&path);
        let next = specs.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let record = serde_json::to_vec(&(next, &specs)).unwrap();
        let loaded;
        {
            let database = Database::create(&path).unwrap();
            {
                let txn = database.begin_write().unwrap();
                {
                    let mut table = txn.open_table(META).unwrap();
                    table.insert("state", record.as_slice()).unwrap();
                }
                txn.commit().unwrap();
            }
            let txn = database.begin_read().unwrap();
            let table = txn.open_table(META).unwrap();
            // Guard the premise: this test is only meaningful if the record it
            // reads back is the one it wrote.
            let stored = table.get("state").unwrap().expect("state must exist");
            assert_eq!(stored.value(), record.as_slice(), "record changed in transit");
            drop(stored);
            loaded = Layouts::load_with(&table, max_specs);
        }
        // The `Database` handle is dropped at the end of the block above, so the
        // file is closed by now and the temp directory can go.
        if let Some(parent) = path.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
        loaded
    }

    // --- The shipped default, unchanged -----------------------------------

    /// Ruling #1254: this is the behaviour that must hold with no
    /// environment variable set. A registry wider than the live budget is a
    /// hard error, exactly as before #356. If this test ever needs editing,
    /// the default has drifted.
    #[test]
    fn the_shipped_default_still_rejects_a_registry_wider_than_the_slot_budget() {
        assert_eq!(DEFAULT_MAX_SPECS, 4);
        for count in [5usize, 6, 16] {
            let specs: Vec<Spec> = (1..=count as u64).map(|id| spec(id, id)).collect();
            match roundtrip(specs, DEFAULT_MAX_SPECS) {
                Ok(_) => panic!(
                    "{} specs loaded under the shipped budget; the default was widened",
                    count
                ),
                Err(e) => assert_eq!(e.to_string(), "invalid layout registry"),
            }
        }
    }

    /// The negative control for the test above, and the reason it is not
    /// vacuous: the same four-spec registry does load at the shipped budget.
    /// Without this, "everything errors" would pass the test above.
    #[test]
    fn a_registry_at_the_shipped_budget_loads_untouched() {
        let specs: Vec<Spec> = [(1, 400), (2, 300), (3, 200), (4, 100)]
            .iter()
            .map(|&(id, use_)| spec(id, use_))
            .collect();
        let loaded = roundtrip(specs, DEFAULT_MAX_SPECS).expect("four specs load");
        assert_eq!(loaded.max_specs, DEFAULT_MAX_SPECS);
        assert!(loaded.specs.iter().all(|s| !s.retired));
        assert!(loaded.specs.iter().all(|s| s.ready));
        assert!(loaded.stats().retiring == 0);
    }

    /// `MAX_SPECS_LIMIT` bounds what `FLASHDB_MAX_SPECS` may ask for. At the
    /// limit a registry loads; one past it does not. Both halves are needed:
    /// the reject alone would pass at any limit below 17.
    #[test]
    fn the_widest_budget_is_exactly_sixteen() {
        let at_limit: Vec<Spec> = (1..=16).map(|id| spec(id, id)).collect();
        let loaded = roundtrip(at_limit, MAX_SPECS_LIMIT).expect("sixteen specs load");
        assert_eq!(loaded.specs.len(), 16);
        assert_eq!(loaded.max_specs, MAX_SPECS_LIMIT);
        // Nothing retires on load: a wider reader keeps every projection it
        // was given. Retirement is a runtime decision made by `tick`.
        assert!(loaded.specs.iter().all(|s| !s.retired));

        let past: Vec<Spec> = (1..=17).map(|id| spec(id, id)).collect();
        match roundtrip(past, MAX_SPECS_LIMIT) {
            Ok(_) => panic!("seventeen specs must not load even at the widest budget"),
            Err(e) => assert_eq!(e.to_string(), "invalid layout registry"),
        }
    }

    /// `FLASHDB_MAX_SPECS` is clamped to `MAX_SPECS_LIMIT`: an oversized value
    /// is not honoured, and an unparsable one falls back to the default
    /// rather than to zero (a typo must not silently disable the layer).
    #[test]
    fn an_out_of_range_slot_budget_falls_back_to_the_default() {
        assert_eq!(
            clamp_max_specs(MAX_SPECS_LIMIT + 1),
            DEFAULT_MAX_SPECS,
            "an oversized FLASHDB_MAX_SPECS must not widen the layer"
        );
        assert_eq!(clamp_max_specs(0), DEFAULT_MAX_SPECS);
        assert_eq!(clamp_max_specs(MAX_SPECS_LIMIT), MAX_SPECS_LIMIT);
        assert_eq!(clamp_max_specs(1), 1);
    }

    // --- #1281: the parent predicate VALUE dimension ----------------------

    fn parent_find(segment: &str) -> Find {
        let mut predicates = BTreeMap::new();
        predicates.insert(
            "segment".to_string(),
            Binding::Literal(Literal {
                value: Value::String(segment.into()),
            }),
        );
        Find {
            entity: "Partner".into(),
            predicates,
            join: None,
            select: vec!["customer_id".into()],
            order_by: vec!["customer_id".into()],
            limit: 1000,
            after: None,
        }
    }

    fn child_find() -> Find {
        let mut join = BTreeMap::new();
        join.insert("customer_id".to_string(), "customer_id".to_string());
        Find {
            entity: "Order".into(),
            predicates: BTreeMap::new(),
            join: Some(crate::query::Join {
                from: "c".into(),
                on: join,
            }),
            select: vec!["order_no".into()],
            order_by: vec!["created_at".into()],
            limit: 50,
            after: None,
        }
    }

    fn blocks() -> BTreeMap<String, String> {
        [("c".to_string(), "Partner".to_string())]
            .into_iter()
            .collect()
    }

    /// The discriminator the parent asked for, at the identity level: two
    /// parents that filter the SAME field name on DIFFERENT values must not
    /// collapse to one `DiskPattern` when the value dimension is on, and must
    /// collapse when it is off. Both halves are asserted -- the second is what
    /// makes this a test of the switch rather than of `format!`.
    #[test]
    fn same_predicate_key_with_different_values_is_one_identity_off_and_two_on() {
        let params = BTreeMap::new();
        let main = parent_find("main");
        let alt = parent_find("alt");

        let key_only = |parent: &Find| {
            DiskPattern::from_find(
                &child_find(),
                &blocks(),
                LayoutIdentity::Pair,
                Some(parent),
                &params,
                ParentValues::Off,
            )
            .expect("static pattern")
        };
        let with_values = |parent: &Find| {
            DiskPattern::from_find(
                &child_find(),
                &blocks(),
                LayoutIdentity::Pair,
                Some(parent),
                &params,
                ParentValues::On,
            )
            .expect("static pattern")
        };

        assert_eq!(
            key_only(&main),
            key_only(&alt),
            "with the value dimension off the two parents are one identity"
        );
        assert_eq!(key_only(&main).parent_pred, String::new());
        assert_ne!(
            with_values(&main),
            with_values(&alt),
            "with the value dimension on the two parents are two identities"
        );
        assert_ne!(with_values(&main).parent_pred, String::new());
        // The value dimension must not move anything on the child side: same
        // child, so the difference between the two patterns is only the value.
        assert_eq!(with_values(&main).entity, with_values(&alt).entity);
        assert_eq!(with_values(&main).fields, with_values(&alt).fields);
        assert_eq!(with_values(&main).order, with_values(&alt).order);

        // A `Join` identity drops the parent entirely, so it must also drop the
        // value: otherwise `join` would silently gain a dimension it never had.
        let joined = DiskPattern::from_find(
            &child_find(),
            &blocks(),
            LayoutIdentity::Join,
            Some(&main),
            &params,
            ParentValues::On,
        )
        .expect("static pattern");
        assert_eq!(joined.parent, String::new());
        assert_eq!(joined.parent_pred, String::new());
    }

    /// `Blank` is the control and must behave exactly like `Off` at the
    /// identity level: the dimension is named but never filled. If this test
    /// ever fails, the `blank` arm stops being a control and any reading taken
    /// with it becomes uninterpretable.
    #[test]
    fn the_blank_control_is_one_identity_like_the_switch_off() {
        let params = BTreeMap::new();
        let main = parent_find("main");
        let alt = parent_find("alt");
        let pattern = |parent: &Find, values: ParentValues| {
            DiskPattern::from_find(
                &child_find(),
                &blocks(),
                LayoutIdentity::Pair,
                Some(parent),
                &params,
                values,
            )
            .expect("static pattern")
        };
        assert_eq!(pattern(&main, ParentValues::Blank), pattern(&alt, ParentValues::Blank));
        assert_eq!(pattern(&main, ParentValues::Blank), pattern(&main, ParentValues::Off));
        assert_eq!(pattern(&main, ParentValues::Blank).parent_pred, String::new());
    }

    /// The value dimension has to survive the registry round trip. If it did
    /// not, a reopened process would serve a layout learned for `main` to a
    /// tenant reading `alt` -- silently, because the two patterns would look
    /// identical again and the spec would still be `ready`.
    #[test]
    fn the_value_dimension_survives_a_save_and_load_round_trip() {
        let keyed = |value: &str| Spec {
            parent_pred: format!("segment=\"{value}\""),
            ..spec(1, 1)
        };
        let specs = vec![keyed("main"), Spec { id: 2, ..keyed("alt") }];
        let loaded = roundtrip(specs, DEFAULT_MAX_SPECS).expect("two specs load");
        let restored: Vec<String> = loaded.specs.iter().map(|s| s.parent_pred.clone()).collect();
        assert_eq!(
            restored,
            vec![String::from("segment=\"main\""), String::from("segment=\"alt\"")],
            "parent_pred was not persisted, so a reopened process cannot tell the tenants apart"
        );
        // And the restored specs must project back to two different identities.
        let patterns: BTreeSet<DiskPattern> =
            loaded.specs.iter().map(DiskPattern::from).collect();
        assert_eq!(patterns.len(), 2, "two value ranges collapsed to one identity on load");
    }

    /// A `Binding::Param` parent predicate is rendered through the request's
    /// own params -- the same resolution the read path performs. This is the
    /// half the unbound test below does not cover: without it, "a parameter
    /// renders" would be a claim no test holds up.
    #[test]
    fn a_bound_parent_predicate_renders_the_value_it_resolves_to() {
        let mut params = BTreeMap::new();
        params.insert("seg".to_string(), Value::String("alt".into()));
        let param_find = |name: &str| {
            let mut parent = parent_find("main");
            parent.predicates.insert(
                "segment".to_string(),
                Binding::Param(crate::query::Parameter {
                    param: name.into(),
                }),
            );
            parent
        };
        let pattern = |parent: &Find, params: &BTreeMap<String, Value>| {
            DiskPattern::from_find(
                &child_find(),
                &blocks(),
                LayoutIdentity::Pair,
                Some(parent),
                params,
                ParentValues::On,
            )
            .expect("bound pattern")
        };
        let bound = pattern(&param_find("seg"), &params);
        // The rendered form must equal what the literal form renders for the
        // same value, or a parameterised tenant and a literal tenant would take
        // two identities for one predicate.
        assert_eq!(bound, pattern(&parent_find("alt"), &params));
        assert!(bound.parent_pred.contains("alt"));
        // And two different values must still separate under a parameter.
        let mut other = BTreeMap::new();
        other.insert("seg".to_string(), Value::String("main".into()));
        assert_ne!(bound, pattern(&param_find("seg"), &other));
    }

    /// An unresolvable parent predicate is refused, not guessed at: a layout
    /// keyed by an accident would serve another tenant's value range.
    #[test]
    fn an_unbound_parent_predicate_yields_no_pattern() {
        let mut parent = parent_find("main");
        parent.predicates.insert(
            "segment".to_string(),
            Binding::Param(crate::query::Parameter {
                param: "missing".into(),
            }),
        );
        let pattern = DiskPattern::from_find(
            &child_find(),
            &blocks(),
            LayoutIdentity::Pair,
            Some(&parent),
            &BTreeMap::new(),
            ParentValues::On,
        );
        assert!(pattern.is_none(), "an unbound predicate must not key a layout");
    }

    /// The read path never serves a retired projection, and a read never
    /// clears a retirement. This drives `observe()`, not `load()`.
    #[test]
    fn observing_a_read_never_selects_a_retired_projection() {
        // Four specs, one of them retired by hand: retirement from a read is
        // what this asserts, so the setup must not depend on how retirement
        // came about.
        let mut specs: Vec<Spec> = (1..=4).map(|id| spec(id, id * 10)).collect();
        specs[0].retired = true
        ;
        specs[0].ready = false;
        let mut loaded = roundtrip(specs, DEFAULT_MAX_SPECS).expect("four specs load");

        // `DiskPattern::fields` comes from predicates and join keys
        // (`adaptive.rs:22-27`), so the find needs a `customer_id` predicate
        // to line up with `spec()`'s fields.
        let mut predicates = BTreeMap::new();
        predicates.insert(
            "customer_id".to_string(),
            Binding::Literal(Literal {
                value: Value::String("C0000".into()),
            }),
        );
        let find = Find {
            entity: "Order".into(),
            predicates,
            join: None,
            select: vec!["customer_id".into()],
            order_by: vec!["created_at".into()],
            limit: 50,
            after: None,
        };
        let work = ReadWork {
            access_path: "learned_covering",
            rows_examined: 50,
            rows_matched: 50,
            rows_returned: 50,
            elapsed_ns: 1_000,
            decoded_bytes: 0,
            projected_bytes: 0,
        };
        let before: Vec<(u64, bool, u64)> = loaded
            .specs
            .iter()
            .map(|s| (s.id, s.retired, s.last_use))
            .collect();
        loaded.observe_with(
            &find,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &work,
        );
        let after: Vec<(u64, bool, u64)> = loaded
            .specs
            .iter()
            .map(|s| (s.id, s.retired, s.last_use))
            .collect();

        for (before, after) in before.iter().zip(&after) {
            assert_eq!(before.0, after.0);
            assert_eq!(
                before.1, after.1,
                "spec {} changed retirement state on a read",
                before.0
            );
        }
        let touched: Vec<u64> = before
            .iter()
            .zip(&after)
            .filter(|(b, a)| b.2 != a.2)
            .map(|(b, _)| b.0)
            .collect();
        assert_eq!(touched.len(), 1, "exactly one projection serves a read");
        assert_ne!(
            touched[0], 1,
            "the retired projection (id 1) was selected to serve a read"
        );
    }
}
