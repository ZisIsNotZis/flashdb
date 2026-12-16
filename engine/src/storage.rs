//! Logical row storage is independent of the physical pager. The original
//! engine remains the legacy compatibility format; normal Database creation
//! uses the bounded-cache B-tree. Both share the logical and failure contracts.
use crate::engine::{Engine, Op, Outcome};
use std::io;
use std::path::Path;

mod btree;
mod cost;
pub use cost::DiskPolicy;
mod layouts;
mod ordered;
pub(crate) use btree::Btree;
pub use layouts::PhysicalStats;

/// A read call holds one single-writer instance state; visitors may stop early
/// with an error. Implementations must stream rather than collect the entity.
pub trait RowStore {
    fn get(&self, entity: &[u8], handle: u64) -> io::Result<Option<Vec<u8>>>;
    fn scan_primary<F>(&self, entity: &[u8], visitor: F) -> io::Result<()>
    where
        F: FnMut(u64, &[u8]) -> io::Result<()>;
}
impl RowStore for Engine {
    fn get(&self, entity: &[u8], handle: u64) -> io::Result<Option<Vec<u8>>> {
        Engine::get(self, entity, handle)
    }
    fn scan_primary<F>(&self, entity: &[u8], visitor: F) -> io::Result<()>
    where
        F: FnMut(u64, &[u8]) -> io::Result<()>,
    {
        Engine::scan_primary(self, entity, visitor)
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StorageBackend {
    Legacy,
    Btree,
}

pub struct Store {
    inner: Inner,
}
enum Inner {
    Legacy(Engine),
    Btree(Btree),
}
impl Store {
    pub(crate) fn primary_ordered_candidates(
        &self,
        find: &crate::query::Find,
        params: &std::collections::BTreeMap<String, serde_json::Value>,
    ) -> io::Result<Option<crate::query::CandidateRows>> {
        if find.order_by != ["_ref"] || !find.predicates.is_empty() || find.join.is_some() {
            return Ok(None);
        }
        let after = find.page_cursor(params)?.and_then(|cursor| {
            cursor.values[0].as_u64().map(|value| {
                if value <= cursor.reference {
                    value
                } else {
                    value - 1
                }
            })
        });
        let mut handles = Vec::new();
        let mut documents = std::collections::BTreeMap::new();
        let mut cached = 0usize;
        let mut visitor = |handle, doc: &[u8]| {
            handles.push(handle);
            if cached.saturating_add(doc.len() + 128) <= 256 * 1024 {
                cached += doc.len() + 128;
                documents.insert(handle, doc.to_vec());
            }
            Ok(handles.len() < find.limit + 1)
        };
        match &self.inner {
            Inner::Legacy(engine) => {
                engine.scan_primary_after(find.entity.as_bytes(), after, &mut visitor)?;
            }
            Inner::Btree(engine) => {
                engine.scan_primary_after(find.entity.as_bytes(), after, &mut visitor)?
            }
        }
        Ok(Some(crate::query::CandidateRows {
            handles,
            documents,
            access_path: "primary_ordered",
        }))
    }
    pub(crate) fn scan_reverse(
        &self,
        entity: &[u8],
        field: &[u8],
        target: u64,
        visitor: impl FnMut(u64) -> io::Result<bool>,
    ) -> io::Result<()> {
        match &self.inner {
            Inner::Legacy(engine) => engine.scan_reverse(entity, field, target, visitor),
            Inner::Btree(engine) => engine.scan_reverse(entity, field, target, visitor),
        }
    }
    pub(crate) fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self {
            inner: Inner::Legacy(Engine::create(path)?),
        })
    }
    pub(crate) fn create_btree(path: &Path) -> io::Result<Self> {
        Ok(Self {
            inner: Inner::Btree(Btree::create(path)?),
        })
    }
    pub(crate) fn open(directory: &Path) -> io::Result<Self> {
        let btree = directory.join("data.redb").try_exists()?;
        let legacy = directory.join("data.wal").try_exists()?;
        if btree && legacy {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ambiguous database formats",
            ));
        }
        if btree {
            Ok(Self {
                inner: Inner::Btree(Btree::open(&directory.join("data.redb"))?),
            })
        } else {
            Ok(Self {
                inner: Inner::Legacy(Engine::open_discover(directory)?),
            })
        }
    }
    pub fn backend(&self) -> StorageBackend {
        match self.inner {
            Inner::Legacy(_) => StorageBackend::Legacy,
            Inner::Btree(_) => StorageBackend::Btree,
        }
    }
    pub(crate) fn legacy_mut(&mut self) -> Option<&mut Engine> {
        match &mut self.inner {
            Inner::Legacy(engine) => Some(engine),
            _ => None,
        }
    }
    pub(crate) fn ensure_healthy(&self) -> io::Result<()> {
        match &self.inner {
            Inner::Btree(e) => e.ensure_healthy(),
            _ => Ok(()),
        }
    }
    pub(crate) fn physical_candidates(
        &self,
        find: &crate::query::Find,
        params: &std::collections::BTreeMap<String, serde_json::Value>,
        blocks: &std::collections::BTreeMap<String, Vec<serde_json::Value>>,
        parents: &std::collections::BTreeMap<String, String>,
        finds: &std::collections::BTreeMap<String, crate::query::Find>,
    ) -> io::Result<Option<crate::query::CandidateRows>> {
        match &self.inner {
            Inner::Btree(e) => e.candidates(find, params, blocks, parents, finds),
            _ => Ok(None),
        }
    }
    pub(crate) fn observe_physical(
        &self,
        finds: &[(String, crate::query::Find)],
        parents: &std::collections::BTreeMap<String, String>,
        params: &std::collections::BTreeMap<String, serde_json::Value>,
        work: &std::collections::BTreeMap<String, crate::query::ReadWork>,
    ) -> io::Result<()> {
        match &self.inner {
            Inner::Btree(e) => e.observe_and_tick(finds, parents, params, work),
            _ => Ok(()),
        }
    }
    pub(crate) fn configure_learning_use(&self, use_learned: bool) {
        if let Inner::Btree(e) = &self.inner {
            e.configure_learning_use(use_learned);
        }
    }
    pub(crate) fn configure_physical(&self, enabled: bool) {
        if let Inner::Btree(e) = &self.inner {
            e.configure_physical(enabled);
        }
    }
    pub(crate) fn configure_disk_policy(&self, policy: DiskPolicy) {
        if let Inner::Btree(engine) = &self.inner {
            engine.configure_disk_policy(policy);
        }
    }
    pub(crate) fn physical_stats(&self) -> Option<PhysicalStats> {
        match &self.inner {
            Inner::Btree(e) => Some(e.physical_stats()),
            _ => None,
        }
    }
    pub(crate) fn csn(&self) -> u64 {
        match &self.inner {
            Inner::Legacy(e) => e.csn(),
            Inner::Btree(e) => e.csn(),
        }
    }
    pub(crate) fn next_handle(&self) -> io::Result<u64> {
        match &self.inner {
            Inner::Legacy(e) => e.next_handle(),
            Inner::Btree(e) => e.next_handle(),
        }
    }
    pub(crate) fn unique_lookup(
        &self,
        entity: &[u8],
        field: &[u8],
        value: &[u8],
    ) -> io::Result<Option<u64>> {
        match &self.inner {
            Inner::Legacy(e) => e.unique_lookup(entity, field, value),
            Inner::Btree(e) => e.unique_lookup(entity, field, value),
        }
    }
    pub(crate) fn group_open(&self) -> bool {
        match &self.inner {
            Inner::Legacy(e) => e.group_open(),
            Inner::Btree(e) => e.group_open(),
        }
    }
    pub(crate) fn begin_group(&mut self) -> io::Result<()> {
        match &mut self.inner {
            Inner::Legacy(e) => e.begin_group(),
            Inner::Btree(e) => e.begin_group(),
        }
    }
    pub(crate) fn end_group(&mut self) -> io::Result<()> {
        match &mut self.inner {
            Inner::Legacy(e) => e.end_group(),
            Inner::Btree(e) => e.end_group(),
        }
    }
    pub(crate) fn commit_block(&mut self, id: &[u8], ops: &[Op]) -> io::Result<Outcome> {
        match &mut self.inner {
            Inner::Legacy(e) => e.commit_block(id, ops),
            Inner::Btree(e) => e.commit_block(ops),
        }
    }
    pub(crate) fn commit_block_grouped(&mut self, id: &[u8], ops: &[Op]) -> io::Result<Outcome> {
        match &mut self.inner {
            Inner::Legacy(e) => e.commit_block_grouped(id, ops),
            Inner::Btree(e) => e.commit_block_grouped(ops),
        }
    }
    /// Group sizing counts logical submitted bytes for B-tree, WAL bytes for legacy.
    pub(crate) fn group_input_bytes(&self) -> u64 {
        match &self.inner {
            Inner::Legacy(e) => e.wal_valid_len(),
            Inner::Btree(e) => e.submitted_bytes(),
        }
    }
    pub(crate) fn wal_valid_len(&self) -> u64 {
        match &self.inner {
            Inner::Legacy(e) => e.wal_valid_len(),
            _ => 0,
        }
    }
    pub(crate) fn serving_memtable_entries(&self) -> usize {
        match &self.inner {
            Inner::Legacy(e) => e.serving_memtable_entries(),
            _ => 0,
        }
    }
    #[cfg(test)]
    pub(crate) fn arm_sync_error(&mut self) {
        match &mut self.inner {
            Inner::Legacy(e) => e.arm_sync_error(),
            Inner::Btree(e) => e.arm_sync_error(),
        }
    }
}
impl RowStore for Store {
    fn get(&self, entity: &[u8], handle: u64) -> io::Result<Option<Vec<u8>>> {
        match &self.inner {
            Inner::Legacy(e) => e.get(entity, handle),
            Inner::Btree(e) => e.get(entity, handle),
        }
    }
    fn scan_primary<F>(&self, entity: &[u8], visitor: F) -> io::Result<()>
    where
        F: FnMut(u64, &[u8]) -> io::Result<()>,
    {
        match &self.inner {
            Inner::Legacy(e) => e.scan_primary(entity, visitor),
            Inner::Btree(e) => e.scan_primary(entity, visitor),
        }
    }
}
