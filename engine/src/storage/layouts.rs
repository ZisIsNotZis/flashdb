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
const MAX_SPECS: usize = 4;
const STEP_ROWS: usize = 128;
const STEP_BYTES: usize = 256 * 1024;
const DEFAULT_BUDGET: u64 = 64 * 1024 * 1024;
// Four legal layouts can each repeat 8 equality, 64 ordering and 128 covered
// field names of up to 128 bytes. The reader and writer share this bound.
const REGISTRY_BYTES: usize = 128 * 1024;
fn error(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

#[derive(Clone, Serialize, Deserialize)]
struct Spec {
    id: u64,
    entity: String,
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

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct DiskPattern {
    entity: String,
    fields: Vec<String>,
    order: Vec<String>,
}
impl From<&Spec> for DiskPattern {
    fn from(spec: &Spec) -> Self {
        Self {
            entity: spec.entity.clone(),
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
    fn from_find(find: &Find) -> Option<Self> {
        let fields = if find.predicates.is_empty() && find.join.is_none() {
            Vec::new()
        } else {
            Pattern::from_find(find)?.fields
        };
        Some(Self {
            entity: find.entity.clone(),
            fields,
            order: find.order_by.clone(),
        })
    }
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
    pub cleanup_ns: u64,
    pub build_ns: u64,
    /// Durability barriers for standalone physical-build transactions.
    pub build_commit_ns: u64,
    /// Whole authoritative group commits, not attributed marginal layout cost.
    pub authoritative_commit_ns: u64,
    pub maintenance_ns: u64,
    pub cleanup_rows: u64,
    pub evictions: u64,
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
        let mut result = Self::default();
        if let Some(record) = table.get("state").map_err(error)? {
            if record.value().len() > REGISTRY_BYTES {
                return Err(error("layout metadata exceeds 128 KiB"));
            }
            let (next, mut specs): (u64, Vec<Spec>) =
                serde_json::from_slice(record.value()).map_err(error)?;
            if specs.len() > MAX_SPECS || next == 0 {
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
    pub fn configure_policy(&mut self, policy: DiskPolicy) {
        if policy == DiskPolicy::Cost {
            // Fixed-rule or foreign-host layouts have no priced investment.
            // Retire them instead of silently granting unlimited maintenance;
            // ordinary Work control may still use compatible physical data.
            for spec in &mut self.specs {
                if !spec.retired && spec.cost.is_none() {
                    spec.retired = true;
                    spec.ready = false;
                    self.stats.cost_evictions += 1;
                }
            }
        }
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
        stats.observed_commit_ns = (self.model.samples > 0).then_some(self.model.commit_ns);
        stats.estimated_entry_ns = (self.model.entry_ns > 0).then_some(self.model.entry_ns);
        stats.cost_samples = self.model.samples;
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
    pub fn observe(&mut self, find: &Find, work: &ReadWork) {
        if !self.enabled {
            return;
        }
        let Some(pattern) = DiskPattern::from_find(find) else {
            return;
        };
        self.clock = self.clock.saturating_add(1);
        if let Some(spec) = self.specs.iter_mut().find(|s| {
            !s.retired
                && s.entity == pattern.entity
                && s.fields == pattern.fields
                && s.order == pattern.order
        }) {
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
        let changed = self.policy == DiskPolicy::Cost && observation.cost.observe(find, work);
        if changed && self.policy == DiskPolicy::Cost {
            observation.cover.clear();
        }
        observation.cover.extend(needed(find));
    }
    pub fn needs_tick(&self) -> bool {
        self.specs.iter().any(|s| !s.ready || s.retired)
            || (self.enabled
                && (self.specs.len() < MAX_SPECS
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
    ) -> io::Result<Option<CandidateRows>> {
        if !self.enabled {
            return Ok(None);
        }
        let Some(pattern) = DiskPattern::from_find(find) else {
            return Ok(None);
        };
        let Some(spec) = self
            .specs
            .iter()
            .filter(|s| {
                s.ready
                    && !s.retired
                    && s.entity == pattern.entity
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
            && self.specs.len() == MAX_SPECS
            && !self.specs.iter().any(|s| s.retired)
            && self
                .observations
                .values()
                .any(|o| o.eligible(self.policy, &self.model))
        {
            if let Some(spec) = self
                .specs
                .iter_mut()
                .filter(|s| self.clock.saturating_sub(s.last_use) >= 32)
                .min_by_key(|s| s.last_use)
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
        if self.enabled && self.specs.len() < MAX_SPECS {
            if let Some((pattern, observation)) = self
                .observations
                .iter()
                .filter(|(_, o)| o.eligible(self.policy, &self.model))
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
                if batch.len() >= STEP_ROWS || bytes >= STEP_BYTES {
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
