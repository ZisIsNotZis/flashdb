//! Bounded, disposable secondary representations learned from complete reads.
//! Admission is a simple observed-work rule, not a calibrated cost optimizer.
use crate::query::{Find, ReadWork};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

type Row = Map<String, Value>;
type Entry = (Box<[u8]>, u64);
const ENTRY_CHARGE: usize = 160;
const MAX_PATTERNS: usize = 32;
const MAX_REPRESENTATIONS: usize = 4;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) struct Pattern {
    pub entity: String,
    pub fields: Vec<String>,
}

impl Pattern {
    pub fn from_find(find: &Find) -> Option<Self> {
        // A range or an inequality is a filter, not a key: it names no bucket.
        // Equality names one value and `in` names a finite set of them, and a
        // learned index is keyed by value and takes a list of keys -- so both
        // can be served (#1441).
        let fields: BTreeSet<_> = find
            .predicates
            .iter()
            .filter(|(_, binding)| !matches!(binding, crate::query::Binding::Range(_) | crate::query::Binding::NotEqual(_)))
            .map(|(field, _)| field)
            .chain(find.join.iter().flat_map(|join| join.on.keys()))
            .cloned()
            .collect();
        if fields.is_empty() || fields.len() > 8 || fields.contains("_ref") {
            return None;
        }
        Some(Self {
            entity: find.entity.clone(),
            fields: fields.into_iter().collect(),
        })
    }

    fn key(&self, row: &Row) -> Option<Box<[u8]>> {
        let values: Option<Vec<_>> = self.fields.iter().map(|field| row.get(field)).collect();
        serde_json::to_vec(&values?).ok().map(Vec::into_boxed_slice)
    }
}

/// A conservative allocation charge, not a measurement of allocator/RSS usage.
#[derive(Clone, Debug, Default, Serialize)]
pub struct AdaptiveStats {
    pub enabled: bool,
    pub budget_bytes: usize,
    pub charged_bytes: usize,
    pub representations: usize,
    pub observed_patterns: usize,
    pub rows_collected: u64,
    pub successful_builds: u64,
    pub rejected_builds: u64,
    pub indexed_reads: u64,
    pub maintenance_rows_considered: u64,
    pub maintenance_entries_changed: u64,
    pub evictions: u64,
}

#[derive(Default)]
struct Observation {
    scans: u64,
    rows: u64,
    matched: u64,
    retry_at: u64,
    last_use: u64,
}

struct Representation {
    entries: BTreeSet<Entry>,
    charge: usize,
    csn: u64,
}

pub(crate) struct AdaptiveState {
    observations: BTreeMap<Pattern, Observation>,
    ready: BTreeMap<Pattern, Representation>,
    stats: AdaptiveStats,
    clock: u64,
    /// #1858: whether a ready representation may *serve* a read. Building is
    /// gated by `stats.enabled` only, so an arm with this off pays for every
    /// build and reaps nothing -- which is how the build cost and the reuse
    /// benefit are separated instead of argued about.
    use_learned: bool,
}

impl Default for AdaptiveState {
    fn default() -> Self {
        Self {
            observations: BTreeMap::new(),
            ready: BTreeMap::new(),
            clock: 0,
            use_learned: true,
            stats: AdaptiveStats {
                enabled: true,
                budget_bytes: 8 * 1024 * 1024,
                ..Default::default()
            },
        }
    }
}

impl AdaptiveState {
    pub fn configure(&mut self, enabled: bool, budget_bytes: usize) {
        self.ready.clear();
        self.observations.clear();
        self.stats.enabled = enabled;
        self.stats.budget_bytes = budget_bytes.min(64 * 1024 * 1024);
        self.stats.charged_bytes = 0;
    }

    /// #1858: stop a ready representation from serving, without stopping it
    /// from being observed, built or maintained.
    pub fn configure_learning_use(&mut self, use_learned: bool) {
        self.use_learned = use_learned;
    }

    pub fn stats(&self) -> AdaptiveStats {
        AdaptiveStats {
            representations: self.ready.len(),
            observed_patterns: self.observations.len(),
            ..self.stats.clone()
        }
    }

    pub fn lookup(&mut self, pattern: &Pattern, csn: u64, keys: &[Vec<Value>]) -> Option<Vec<u64>> {
        if !self.stats.enabled || !self.use_learned {
            return None;
        }
        let index = self.ready.get(pattern)?;
        if index.csn != csn {
            return None;
        }
        let mut handles = BTreeSet::new();
        for values in keys {
            let key = serde_json::to_vec(values).ok()?.into_boxed_slice();
            for (_, handle) in index.entries.range((key.clone(), 0)..=(key, u64::MAX)) {
                handles.insert(*handle);
                if handles.len() > 65_536 {
                    return None;
                }
            }
        }
        self.stats.indexed_reads += 1;
        self.clock = self.clock.saturating_add(1);
        if let Some(observation) = self.observations.get_mut(pattern) {
            observation.last_use = self.clock;
        }
        Some(handles.into_iter().collect())
    }

    pub fn can_build(&self, pattern: &Pattern) -> bool {
        self.stats.enabled
            && self.stats.budget_bytes > 0
            && !self.ready.contains_key(pattern)
            && self.observations.get(pattern).is_some_and(|o| {
                o.scans >= 3
                    && o.scans >= o.retry_at
                    && o.rows >= 64
                    && o.matched.saturating_mul(4) < o.rows
            })
    }

    pub fn remaining_budget(&self) -> usize {
        self.stats
            .budget_bytes
            .saturating_sub(self.stats.charged_bytes)
    }

    pub fn prepare_build(&mut self, pattern: &Pattern) -> bool {
        if !self.can_build(pattern) {
            return false;
        }
        if self.remaining_budget() < self.stats.budget_bytes / 4 {
            if let Some(victim) = self
                .ready
                .keys()
                .min_by_key(|p| self.observations.get(*p).map(|o| o.last_use).unwrap_or(0))
                .cloned()
            {
                self.evict(&victim);
            }
        }
        true
    }

    pub fn observe(&mut self, pattern: Pattern, work: &ReadWork) {
        if !self.stats.enabled || work.access_path != "scan" {
            return;
        }
        self.clock = self.clock.saturating_add(1);
        if !self.observations.contains_key(&pattern) && self.observations.len() >= MAX_PATTERNS {
            let victim = self
                .observations
                .iter()
                .min_by_key(|(_, o)| o.last_use)
                .map(|(p, _)| p.clone())
                .unwrap();
            self.evict(&victim);
            self.observations.remove(&victim);
        }
        let o = self.observations.entry(pattern).or_default();
        o.scans = o.scans.saturating_add(1);
        o.rows = work.rows_examined;
        o.matched = work.rows_matched;
        o.last_use = self.clock;
    }

    fn evict(&mut self, pattern: &Pattern) {
        if let Some(old) = self.ready.remove(pattern) {
            self.stats.charged_bytes -= old.charge;
            self.stats.evictions += 1;
        }
    }

    pub fn finish(&mut self, session: ReadSession, csn: u64) {
        self.stats.rows_collected += session.rows_collected;
        for (_, builder) in session.building {
            let pattern = builder.pattern;
            if builder.rejected || builder.charge > self.remaining_budget() {
                self.stats.rejected_builds += 1;
                if let Some(o) = self.observations.get_mut(&pattern) {
                    o.retry_at = o.scans.saturating_add(32);
                }
                continue;
            }
            if self.ready.len() >= MAX_REPRESENTATIONS {
                let victim = self
                    .ready
                    .keys()
                    .min_by_key(|p| self.observations.get(*p).map(|o| o.last_use).unwrap_or(0))
                    .cloned()
                    .unwrap();
                self.evict(&victim);
            }
            self.evict(&pattern);
            self.stats.charged_bytes += builder.charge;
            self.ready.insert(
                pattern,
                Representation {
                    entries: builder.entries,
                    charge: builder.charge,
                    csn,
                },
            );
            self.stats.successful_builds += 1;
        }
    }

    pub fn abandon(&mut self, session: ReadSession) {
        self.stats.rows_collected += session.rows_collected;
        self.stats.rejected_builds += session.building.len() as u64;
    }

    /// Called only after the authoritative commit succeeds. All representations
    /// advance to the same state; an over-budget one is discarded, never partial.
    pub fn committed(
        &mut self,
        old: &BTreeMap<(String, u64), Option<Row>>,
        new: &BTreeMap<(String, u64), Option<Row>>,
        csn: u64,
    ) {
        if self.ready.is_empty() {
            return;
        }
        let mut evicted = Vec::new();
        for (pattern, index) in &mut self.ready {
            for ((entity, handle), after) in new {
                if entity != &pattern.entity {
                    continue;
                }
                let before = &old[&(entity.clone(), *handle)];
                if before == after {
                    continue;
                }
                self.stats.maintenance_rows_considered += 1;
                let previous = before.as_ref().and_then(|row| pattern.key(row));
                let next = after.as_ref().and_then(|row| pattern.key(row));
                if previous == next {
                    continue;
                }
                if let Some(key) = previous {
                    let charge = key.len() + ENTRY_CHARGE;
                    if index.entries.remove(&(key, *handle)) {
                        index.charge -= charge;
                        self.stats.charged_bytes -= charge;
                        self.stats.maintenance_entries_changed += 1;
                    } else {
                        evicted.push(pattern.clone());
                        break;
                    }
                }
                if let Some(key) = next {
                    let charge = key.len() + ENTRY_CHARGE;
                    if self.stats.charged_bytes.saturating_add(charge) > self.stats.budget_bytes {
                        evicted.push(pattern.clone());
                        break;
                    }
                    if index.entries.insert((key, *handle)) {
                        index.charge += charge;
                        self.stats.charged_bytes += charge;
                        self.stats.maintenance_entries_changed += 1;
                    }
                }
            }
            index.csn = csn;
        }
        for pattern in evicted {
            self.evict(&pattern);
        }
    }
}

#[derive(Default)]
pub(crate) struct ReadSession {
    building: BTreeMap<String, Builder>,
    rows_collected: u64,
}

struct Builder {
    pattern: Pattern,
    entries: BTreeSet<Entry>,
    charge: usize,
    rejected: bool,
}

impl ReadSession {
    pub fn start(&mut self, block: &str, pattern: Pattern) {
        self.building.entry(block.to_owned()).or_insert(Builder {
            pattern,
            entries: BTreeSet::new(),
            charge: 0,
            rejected: false,
        });
    }

    pub fn row(&mut self, block: &str, handle: u64, row: &Row, budget: usize) {
        let total: usize = self.building.values().map(|b| b.charge).sum();
        let Some(builder) = self.building.get_mut(block).filter(|b| !b.rejected) else {
            return;
        };
        self.rows_collected += 1;
        let Some(key) = builder.pattern.key(row) else {
            builder.rejected = true;
            builder.entries.clear();
            builder.charge = 0;
            return;
        };
        let charge = key.len() + ENTRY_CHARGE;
        if total.saturating_add(charge) > budget {
            builder.rejected = true;
            builder.entries.clear();
            builder.charge = 0;
            return;
        }
        if builder.entries.insert((key, handle)) {
            builder.charge += charge;
        }
    }
}

/// Composite combinations always come from one source row. Predicates and joins
/// that disagree yield no key, rather than crossing unrelated parent values.
pub(crate) fn query_keys(
    find: &Find,
    params: &BTreeMap<String, Value>,
    blocks: &BTreeMap<String, Vec<Value>>,
    fields: &[String],
) -> std::io::Result<Vec<Vec<Value>>> {
    // A range or inequality names no bucket: callers must not ask for one of
    // its columns as a key field -- the unique-candidate check excludes them.
    // Equality names one value and `in` names a finite set; those expand into
    // one key per value below (#1441).
    let fixed: BTreeMap<String, Value> = find
        .predicates
        .iter()
        .filter(|(_, binding)| binding.is_equality())
        .map(|(field, binding)| Ok((field.clone(), binding.resolve(params)?.clone())))
        .collect::<std::io::Result<_>>()?;
    // Fields whose binding is an `in`, and which the requested key actually
    // needs: the key set is their cartesian product. Filtering by `fields`
    // matters -- a unique-index lookup must not be repeated once per member of
    // an unrelated `in` field.
    let multi: Vec<(String, Vec<Value>)> = find
        .predicates
        .iter()
        .filter(|(field, binding)| fields.contains(field) && !binding.is_equality())
        .filter_map(|(field, binding)| {
            binding.key_values(params).ok().flatten().map(|v| (field.clone(), v))
        })
        .collect();
    let mut keys = Vec::new();
    let key_value = |values: &BTreeMap<String, Value>, field: &String| {
        values.get(field).cloned().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("predicate {field} has no equality value to key a lookup by"),
            )
        })
    };
    if let Some(join) = &find.join {
        for row in &blocks[&join.from] {
            let mut values = fixed.clone();
            let mut compatible = true;
            for (left, right) in &join.on {
                let Some(value) = row.get(right).filter(|value| !value.is_null()) else {
                    compatible = false;
                    break;
                };
                if values.get(left).is_some_and(|old| old != value) {
                    compatible = false;
                    break;
                }
                values.insert(left.clone(), value.clone());
            }
            if compatible {
                keys.push(
                    fields
                        .iter()
                        .map(|field| key_value(&values, field))
                        .collect::<std::io::Result<Vec<_>>>()?,
                );
            }
        }
    } else {
        // Every combination of the single-valued fields with one member of each
        // `in` field. A field absent from `fixed` but present in `multi` is only
        // keyable when the pattern asked for it, which `Pattern::from_find`
        // guarantees for the fields it selected.
        let mut partial = vec![fixed.clone()];
        for (field, values) in &multi {
            let mut next = Vec::with_capacity(partial.len() * values.len());
            for base in &partial {
                for value in values {
                    let mut row = base.clone();
                    row.insert(field.clone(), value.clone());
                    next.push(row);
                }
            }
            partial = next;
        }
        for values in &partial {
            keys.push(
                fields
                    .iter()
                    .map(|field| key_value(values, field))
                    .collect::<std::io::Result<Vec<_>>>()?,
            );
        }
    }
    Ok(keys)
}
