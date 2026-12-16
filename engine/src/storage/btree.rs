//! Reusable transactional pager; logical constraints and learned layouts remain
//! flashdb decisions. No unbounded per-request outcome journal is stored here.
use super::layouts::Layouts;
use super::RowStore;
use crate::engine::{Conflict, Op, Outcome};
use redb::{
    Database, ReadableDatabase, ReadableTable, TableDefinition, TableHandle, WriteTransaction,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

const PRIMARY: TableDefinition<&[u8], &[u8]> = TableDefinition::new("flashdb.rows.v1");
const UNIQUE: TableDefinition<&[u8], u64> = TableDefinition::new("flashdb.unique.v1");
const REVERSE: TableDefinition<&[u8], u8> = TableDefinition::new("flashdb.reverse.v1");
const META: TableDefinition<&str, u64> = TableDefinition::new("flashdb.meta.v1");
pub(crate) const CACHE_BYTES: usize = 32 * 1024 * 1024;
fn error(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}
fn invalid(e: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, e)
}
fn scan_reverse_table(
    table: &impl ReadableTable<&'static [u8], u8>,
    prefix: &[u8],
    mut visitor: impl FnMut(u64) -> io::Result<bool>,
) -> io::Result<()> {
    let end = upper(prefix);
    for entry in table.range(prefix..end.as_slice()).map_err(error)? {
        let (key, _) = entry.map_err(error)?;
        let bytes = key.value();
        if bytes.len() != prefix.len() + 8 {
            return Err(error("invalid reverse relation key"));
        }
        let source = u64::from_be_bytes(bytes[bytes.len() - 8..].try_into().unwrap());
        if !visitor(source)? {
            break;
        }
    }
    Ok(())
}

fn primary_after(
    table: &impl ReadableTable<&'static [u8], &'static [u8]>,
    entity: &[u8],
    after: Option<u64>,
    mut visitor: impl FnMut(u64, &[u8]) -> io::Result<bool>,
) -> io::Result<()> {
    let mut start = entity_prefix(entity)?;
    let end = upper(&start);
    let next = match after {
        Some(value) => match value.checked_add(1) {
            Some(value) => value,
            None => return Ok(()),
        },
        None => 0,
    };
    start.extend_from_slice(&next.to_be_bytes());
    for entry in table
        .range(start.as_slice()..end.as_slice())
        .map_err(error)?
    {
        let (key, value) = entry.map_err(error)?;
        let key = key.value();
        if key.len() != start.len() {
            return Err(error("invalid primary row key"));
        }
        let handle = u64::from_be_bytes(key[key.len() - 8..].try_into().unwrap());
        if !visitor(handle, value.value())? {
            break;
        }
    }
    Ok(())
}
pub(super) fn entity_prefix(entity: &[u8]) -> io::Result<Vec<u8>> {
    crate::keys::check_name(entity)?;
    let mut prefix = vec![b'P'];
    prefix.extend_from_slice(entity);
    prefix.push(0);
    Ok(prefix)
}
pub(super) fn upper(prefix: &[u8]) -> Vec<u8> {
    let mut end = prefix.to_vec();
    for position in (0..end.len()).rev() {
        if end[position] != 255 {
            end[position] += 1;
            end.truncate(position + 1);
            return end;
        }
    }
    unreachable!("all namespaces have an ASCII first byte")
}

pub(crate) struct Btree {
    // Owned transaction must drop first, including on an abandoned ready group.
    group: Option<WriteTransaction>,
    group_changed: Cell<bool>,
    unique_available: Cell<bool>,
    database: Database,
    csn: u64,
    next: u64,
    submitted: u64,
    layouts: RefCell<Layouts>,
    poisoned: Cell<bool>,
    #[cfg(test)]
    fail_sync: bool,
}
impl Btree {
    pub fn scan_primary_after(
        &self,
        entity: &[u8],
        after: Option<u64>,
        visitor: impl FnMut(u64, &[u8]) -> io::Result<bool>,
    ) -> io::Result<()> {
        self.ensure_healthy()?;
        if let Some(txn) = &self.group {
            primary_after(
                &txn.open_table(PRIMARY).map_err(error)?,
                entity,
                after,
                visitor,
            )
        } else {
            let txn = self.database.begin_read().map_err(error)?;
            primary_after(
                &txn.open_table(PRIMARY).map_err(error)?,
                entity,
                after,
                visitor,
            )
        }
    }
    fn builder() -> redb::Builder {
        let mut builder = Database::builder();
        builder.set_cache_size(CACHE_BYTES);
        builder
    }
    pub fn create(path: &Path) -> io::Result<Self> {
        // Database directory lease is already held by the owning logical instance.
        // Refuse overwriting an existing file rather than silently accepting it.
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)?;
        let backend = redb::backends::FileBackend::new(file).map_err(error)?;
        let database = Self::builder()
            .create_with_backend(backend)
            .map_err(error)?;
        let mut txn = database.begin_write().map_err(error)?;
        txn.set_quick_repair(true);
        {
            txn.open_table(PRIMARY).map_err(error)?;
            txn.open_table(super::layouts::META).map_err(error)?;
            txn.open_table(super::layouts::data()).map_err(error)?;
            let mut meta = txn.open_table(META).map_err(error)?;
            meta.insert("format", 1).map_err(error)?;
            meta.insert("csn", 0).map_err(error)?;
            meta.insert("next", 1).map_err(error)?;
        }
        txn.commit().map_err(error)?;
        crate::platform::sync_directory(path.parent().unwrap())?;
        Ok(Self {
            database,
            group: None,
            group_changed: Cell::new(false),
            unique_available: Cell::new(false),
            csn: 0,
            next: 1,
            submitted: 0,
            layouts: RefCell::default(),
            poisoned: Cell::new(false),
            #[cfg(test)]
            fail_sync: false,
        })
    }
    pub fn open(path: &Path) -> io::Result<Self> {
        let database = Self::builder().open(path).map_err(error)?;
        let (csn, next) = {
            let txn = database.begin_read().map_err(error)?;
            let meta = txn.open_table(META).map_err(error)?;
            if meta
                .get("format")
                .map_err(error)?
                .map(|value| value.value())
                != Some(1)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported logical B-tree format",
                ));
            }
            let required = |key| {
                meta.get(key)
                    .map_err(error)?
                    .map(|v| v.value())
                    .ok_or_else(|| error("missing database metadata"))
            };
            (required("csn")?, required("next")?)
        };
        if next == 0 {
            return Err(error("invalid allocator high-water mark"));
        }
        let unique_available = {
            let txn = database.begin_read().map_err(error)?;
            let available = txn
                .list_tables()
                .map_err(error)?
                .any(|table| table.name() == "flashdb.unique.v1");
            available
        };
        let layouts = {
            let txn = database.begin_read().map_err(error)?;
            Layouts::load(&txn.open_table(super::layouts::META).map_err(error)?)?
        };
        Ok(Self {
            database,
            group: None,
            group_changed: Cell::new(false),
            unique_available: Cell::new(unique_available),
            csn,
            next,
            submitted: 0,
            layouts: RefCell::new(layouts),
            poisoned: Cell::new(false),
            #[cfg(test)]
            fail_sync: false,
        })
    }
    pub fn csn(&self) -> u64 {
        self.csn
    }
    pub fn next_handle(&self) -> io::Result<u64> {
        if self.next == u64::MAX {
            Err(invalid("row references exhausted"))
        } else {
            Ok(self.next)
        }
    }
    pub fn group_open(&self) -> bool {
        self.group.is_some()
    }
    pub fn submitted_bytes(&self) -> u64 {
        self.submitted
    }
    pub fn begin_group(&mut self) -> io::Result<()> {
        self.ensure_healthy()?;
        if self.group.is_some() {
            return Err(invalid("durability group already open"));
        }
        let mut txn = self.database.begin_write().map_err(error)?;
        // Default Immediate durability: acknowledgement includes both barriers.
        txn.set_quick_repair(true);
        self.group = Some(txn);
        self.group_changed.set(false);
        Ok(())
    }
    pub fn end_group(&mut self) -> io::Result<()> {
        let txn = self
            .group
            .take()
            .ok_or_else(|| invalid("no durability group open"))?;
        if !self.group_changed.replace(false) {
            drop(txn);
            return Ok(());
        }
        #[cfg(test)]
        if std::mem::take(&mut self.fail_sync) {
            drop(txn);
            self.poisoned.set(true);
            return Err(error("injected B-tree commit failure"));
        }
        let started = std::time::Instant::now();
        let result = txn.commit().map_err(error);
        self.layouts
            .borrow_mut()
            .record_commit(started.elapsed(), false);
        if result.is_err() {
            self.poisoned.set(true);
        }
        result
    }
    #[cfg(test)]
    pub fn arm_sync_error(&mut self) {
        self.fail_sync = true;
    }

    pub fn unique_lookup(
        &self,
        entity: &[u8],
        field: &[u8],
        value: &[u8],
    ) -> io::Result<Option<u64>> {
        if !self.unique_available.get() {
            return Ok(None);
        }
        let key = crate::keys::unique_prefix(entity, field, value)?;
        if let Some(txn) = &self.group {
            let table = txn.open_table(UNIQUE).map_err(error)?;
            let value = table.get(key.as_slice()).map_err(error)?.map(|v| v.value());
            Ok(value)
        } else {
            let txn = self.database.begin_read().map_err(error)?;
            let table = txn.open_table(UNIQUE).map_err(error)?;
            Ok(table.get(key.as_slice()).map_err(error)?.map(|v| v.value()))
        }
    }
    pub fn commit_block(&mut self, ops: &[Op]) -> io::Result<Outcome> {
        if self.group_open() {
            return Err(invalid("standalone commit inside group"));
        }
        self.begin_group()?;
        let outcome = match self.commit_block_grouped(ops) {
            Ok(value) => value,
            Err(e) => {
                self.group.take();
                return Err(e);
            }
        };
        self.end_group()?;
        Ok(outcome)
    }
    pub fn scan_reverse(
        &self,
        entity: &[u8],
        field: &[u8],
        target: u64,
        visitor: impl FnMut(u64) -> io::Result<bool>,
    ) -> io::Result<()> {
        self.ensure_healthy()?;
        let prefix = crate::keys::reverse_prefix(entity, field, target)?;
        if let Some(txn) = &self.group {
            if !txn
                .list_tables()
                .map_err(error)?
                .any(|table| table.name() == "flashdb.reverse.v1")
            {
                return Ok(());
            }
            scan_reverse_table(&txn.open_table(REVERSE).map_err(error)?, &prefix, visitor)
        } else {
            let txn = self.database.begin_read().map_err(error)?;
            match txn.open_table(REVERSE) {
                Ok(table) => scan_reverse_table(&table, &prefix, visitor),
                Err(redb::TableError::TableDoesNotExist(_)) => Ok(()),
                Err(e) => Err(error(e)),
            }
        }
    }
    pub fn commit_block_grouped(&mut self, ops: &[Op]) -> io::Result<Outcome> {
        self.ensure_healthy()?;
        let txn = self
            .group
            .as_ref()
            .ok_or_else(|| invalid("no durability group open"))?;
        let csn = self
            .csn
            .checked_add(1)
            .ok_or_else(|| invalid("revision exhausted"))?;
        // All business conflicts are resolved before touching the transaction.
        // Later ops for one owner win, including swaps and insert-then-delete.
        type Effect = (Vec<u8>, Vec<u8>, Vec<u8>, BTreeMap<u64, bool>);
        let mut effects: BTreeMap<Vec<u8>, Effect> = BTreeMap::new();
        let mut primary = BTreeMap::new();
        let mut reverse = BTreeMap::new();
        let mut next = self.next;
        let mut bytes = 0u64;
        for op in ops {
            match op {
                Op::PutDoc {
                    entity,
                    handle,
                    doc,
                } => {
                    let key = crate::keys::primary_prefix(entity, *handle)?;
                    if doc.len() > 65_536 {
                        return Err(invalid("row exceeds 64 KiB"));
                    }
                    next = next.max(
                        handle
                            .checked_add(1)
                            .ok_or_else(|| invalid("row references exhausted"))?,
                    );
                    bytes = bytes.saturating_add((key.len() + doc.len() + 64) as u64);
                    primary.insert(key, Some(doc.as_slice()));
                }
                Op::DelDoc { entity, handle } => {
                    let key = crate::keys::primary_prefix(entity, *handle)?;
                    bytes = bytes.saturating_add((key.len() + 64) as u64);
                    primary.insert(key, None);
                }
                Op::PutUnique {
                    entity,
                    field,
                    value,
                    handle,
                }
                | Op::DelUnique {
                    entity,
                    field,
                    value,
                    handle,
                } => {
                    let key = crate::keys::unique_prefix(entity, field, value)?;
                    bytes = bytes.saturating_add((key.len() + 64) as u64);
                    effects
                        .entry(key)
                        .or_insert_with(|| {
                            (
                                entity.clone(),
                                field.clone(),
                                value.clone(),
                                BTreeMap::new(),
                            )
                        })
                        .3
                        .insert(*handle, matches!(op, Op::PutUnique { .. }));
                }
                Op::PutReverse {
                    entity,
                    field,
                    target,
                    source,
                }
                | Op::DelReverse {
                    entity,
                    field,
                    target,
                    source,
                } => {
                    let mut key = crate::keys::reverse_prefix(entity, field, *target)?;
                    key.extend_from_slice(&source.to_be_bytes());
                    bytes = bytes.saturating_add((key.len() + 64) as u64);
                    reverse.insert(key, matches!(op, Op::PutReverse { .. }));
                }
            }
        }
        if bytes > 8 * 1024 * 1024 {
            return Err(invalid("block expansion exceeds 8 MiB"));
        }
        let unique_effects = !effects.is_empty();
        if unique_effects {
            let mut unique = txn.open_table(UNIQUE).map_err(error)?;
            let mut resolved = Vec::new();
            for (key, (entity, field, value, changes)) in effects {
                let mut owners = BTreeSet::new();
                if let Some(current) = unique.get(key.as_slice()).map_err(error)? {
                    owners.insert(current.value());
                }
                for (owner, present) in changes {
                    if present {
                        owners.insert(owner);
                    } else {
                        owners.remove(&owner);
                    }
                }
                if owners.len() > 1 {
                    return Ok(Outcome::Conflict(Conflict {
                        kind: "unique",
                        entity,
                        field,
                        value,
                    }));
                }
                resolved.push((key, owners.into_iter().next()));
            }
            for (key, owner) in resolved {
                if let Some(owner) = owner {
                    unique.insert(key.as_slice(), owner).map_err(error)?;
                } else {
                    unique.remove(key.as_slice()).map_err(error)?;
                }
            }
            drop(unique);
        }
        // Lazily created only when a declared reference actually changes.
        if !reverse.is_empty() {
            let mut table = txn.open_table(REVERSE).map_err(error)?;
            for (key, present) in reverse {
                if present {
                    table.insert(key.as_slice(), 1).map_err(error)?;
                } else {
                    table.remove(key.as_slice()).map_err(error)?;
                }
            }
        }
        let mut rows = txn.open_table(PRIMARY).map_err(error)?;
        for (key, doc) in primary {
            let entity = std::str::from_utf8(&key[1..key.len() - 9]).map_err(error)?;
            let handle = u64::from_be_bytes(key[key.len() - 8..].try_into().unwrap());
            if self.layouts.borrow().maintains(entity) {
                let before = rows
                    .get(key.as_slice())
                    .map_err(error)?
                    .map(|v| v.value().to_vec());
                self.layouts
                    .borrow_mut()
                    .changed(txn, entity, handle, before.as_deref(), doc)?;
            }
            if let Some(doc) = doc {
                rows.insert(key.as_slice(), doc).map_err(error)?;
            } else {
                rows.remove(key.as_slice()).map_err(error)?;
            }
        }
        drop(rows);
        if self.layouts.borrow().has_specs() {
            self.layouts.borrow().save(txn)?;
        }
        let mut meta = txn.open_table(META).map_err(error)?;
        meta.insert("csn", csn).map_err(error)?;
        meta.insert("next", next).map_err(error)?;
        self.csn = csn;
        self.next = next;
        self.submitted = self.submitted.saturating_add(bytes);
        if unique_effects {
            self.unique_available.set(true);
        }
        self.group_changed.set(true);
        Ok(Outcome::Committed { csn })
    }
    pub fn ensure_healthy(&self) -> io::Result<()> {
        if self.poisoned.get() {
            Err(error("B-tree requires reopen after storage failure"))
        } else {
            Ok(())
        }
    }
    pub fn configure_learning_use(&self, use_learned: bool) {
        self.layouts
            .borrow_mut()
            .configure_learning_use(use_learned);
    }
    pub fn configure_physical(&self, enabled: bool) {
        self.layouts.borrow_mut().configure(enabled);
    }
    pub fn configure_disk_policy(&self, policy: super::DiskPolicy) {
        self.layouts.borrow_mut().configure_policy(policy);
    }
    pub fn physical_stats(&self) -> super::PhysicalStats {
        self.layouts.borrow().stats()
    }
    /// #1281: `finds` is the request's own block->find map. It is how a child
    /// block reaches its source parent's predicate values; with
    /// `FLASHDB_PARENT_PRED_VALUES` off nothing below reads it, so the shipped
    /// path is unchanged.
    pub fn candidates(
        &self,
        find: &crate::query::Find,
        params: &BTreeMap<String, serde_json::Value>,
        blocks: &BTreeMap<String, Vec<serde_json::Value>>,
        parents: &BTreeMap<String, String>,
        finds: &BTreeMap<String, crate::query::Find>,
    ) -> io::Result<Option<crate::query::CandidateRows>> {
        self.ensure_healthy()?;
        if let Some(txn) = &self.group {
            self.layouts.borrow_mut().candidates(
                &txn.open_table(super::layouts::data()).map_err(error)?,
                find,
                params,
                blocks,
                parents,
                finds,
            )
        } else {
            let txn = self.database.begin_read().map_err(error)?;
            self.layouts.borrow_mut().candidates(
                &txn.open_table(super::layouts::data()).map_err(error)?,
                find,
                params,
                blocks,
                parents,
                finds,
            )
        }
    }
    pub fn observe_and_tick(
        &self,
        finds: &[(String, crate::query::Find)],
        parents: &BTreeMap<String, String>,
        params: &BTreeMap<String, serde_json::Value>,
        work: &BTreeMap<String, crate::query::ReadWork>,
    ) -> io::Result<()> {
        self.ensure_healthy()?;
        let mut layouts = self.layouts.borrow_mut();
        let by_name: BTreeMap<String, crate::query::Find> = finds.iter().cloned().collect();
        for (name, find) in finds {
            layouts.observe_with(find, parents, &by_name, params, &work[name]);
        }
        if !layouts.needs_tick() {
            return Ok(());
        }
        let result = (|| {
            if let Some(txn) = &self.group {
                self.group_changed.set(true);
                layouts.tick(txn, PRIMARY)
            } else {
                let mut txn = self.database.begin_write().map_err(error)?;
                txn.set_quick_repair(true);
                layouts.tick(&txn, PRIMARY)?;
                let started = std::time::Instant::now();
                let result = txn.commit().map_err(error);
                layouts.record_commit(started.elapsed(), true);
                result
            }
        })();
        if result.is_err() {
            self.poisoned.set(true);
        }
        result
    }
}

fn visit(
    table: &impl ReadableTable<&'static [u8], &'static [u8]>,
    entity: &[u8],
    mut visitor: impl FnMut(u64, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let start = entity_prefix(entity)?;
    let end = upper(&start);
    for row in table
        .range(start.as_slice()..end.as_slice())
        .map_err(error)?
    {
        let (key, value) = row.map_err(error)?;
        let key = key.value();
        if key.len() != start.len() + 8 {
            return Err(error("invalid primary row key"));
        }
        visitor(
            u64::from_be_bytes(key[start.len()..].try_into().unwrap()),
            value.value(),
        )?;
    }
    Ok(())
}
impl RowStore for Btree {
    fn get(&self, entity: &[u8], handle: u64) -> io::Result<Option<Vec<u8>>> {
        self.ensure_healthy()?;
        let key = crate::keys::primary_prefix(entity, handle)?;
        if let Some(txn) = &self.group {
            let table = txn.open_table(PRIMARY).map_err(error)?;
            let value = table
                .get(key.as_slice())
                .map_err(error)?
                .map(|v| v.value().to_vec());
            Ok(value)
        } else {
            let txn = self.database.begin_read().map_err(error)?;
            let table = txn.open_table(PRIMARY).map_err(error)?;
            Ok(table
                .get(key.as_slice())
                .map_err(error)?
                .map(|v| v.value().to_vec()))
        }
    }
    fn scan_primary<F>(&self, entity: &[u8], visitor: F) -> io::Result<()>
    where
        F: FnMut(u64, &[u8]) -> io::Result<()>,
    {
        self.ensure_healthy()?;
        if let Some(txn) = &self.group {
            visit(&txn.open_table(PRIMARY).map_err(error)?, entity, visitor)
        } else {
            let txn = self.database.begin_read().map_err(error)?;
            visit(&txn.open_table(PRIMARY).map_err(error)?, entity, visitor)
        }
    }
}
