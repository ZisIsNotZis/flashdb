//! Persisted logical schemas and atomic row mutations. Constraints are declared
//! logically; only declared unique constraints generate secondary-key work.
pub use crate::adaptive::AdaptiveStats;
use crate::engine::{Op, Outcome};
use crate::storage::{RowStore, StorageBackend, Store as Engine};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::{self, ErrorKind};

mod candidates;
mod program;
mod references;
mod stage;

const CATALOG_ENTITY: &[u8] = b"__flashdb_catalog";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Schema {
    pub version: u32,
    pub entities: BTreeMap<String, Entity>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    pub fields: BTreeMap<String, Field>,
    #[serde(default)]
    pub unique: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Field {
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default)]
    pub nullable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse_unique: bool,
}
fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    Text,
    Integer,
    Boolean,
    Json,
    Reference,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mutation {
    Insert {
        entity: String,
        row: Map<String, Value>,
    },
    Replace {
        entity: String,
        reference: u64,
        row: Map<String, Value>,
    },
    Delete {
        entity: String,
        reference: u64,
    },
    Adjust {
        entity: String,
        reference: u64,
        field: String,
        delta: i64,
        #[serde(default)]
        after_at_least: Option<i64>,
    },
    AdjustOne {
        entity: String,
        #[serde(rename = "where")]
        predicates: BTreeMap<String, Value>,
        field: String,
        delta: i64,
        #[serde(default)]
        after_at_least: Option<i64>,
    },
    ReplaceOne {
        entity: String,
        #[serde(rename = "where")]
        predicates: BTreeMap<String, Value>,
        row: Map<String, Value>,
    },
    DeleteOne {
        entity: String,
        #[serde(rename = "where")]
        predicates: BTreeMap<String, Value>,
    },
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AtomicOutcome {
    Committed { csn: u64, inserted: Vec<u64> },
    Replayed { csn: u64 },
    ConditionFailed,
    ConstraintViolation { entity: String, constraint: String },
    Unchanged { csn: u64 },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AtomicRequest {
    pub mutations: Vec<Mutation>,
    #[serde(default)]
    pub on_condition_miss: Option<Vec<Mutation>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returning: Option<crate::query::ReadRequest>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct AtomicExecution {
    #[serde(skip)]
    returned_bytes: usize,
    pub main: AtomicOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_condition_miss: Option<AtomicOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub returned: Option<BTreeMap<String, Vec<Value>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_error: Option<ReadFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuations: Option<BTreeMap<String, crate::query::PageCursor>>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReadFailure {
    pub message: String,
    pub requires_reopen: bool,
}

#[derive(Debug, Serialize)]
pub struct BatchExecution {
    pub requests: Vec<AtomicExecution>,
    /// Diagnostic: nonempty durability groups, not a throughput estimate.
    pub durability_groups: usize,
}

#[derive(Debug)]
pub struct BatchFailure {
    pub durable: Vec<AtomicExecution>,
    pub unacknowledged_from: usize,
    pub source: io::Error,
    pub requires_reopen: bool,
}
impl std::fmt::Display for BatchFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "batch failed after {} acknowledged requests (requires_reopen={}): {}",
            self.durable.len(),
            self.requires_reopen,
            self.source
        )
    }
}
impl std::error::Error for BatchFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

pub struct Catalog {
    schema: Schema,
    references: Vec<ReferenceSpec>,
}
struct ReferenceSpec {
    source: String,
    field: String,
    target: String,
    unique: bool,
}

/// Own the engine/catalog association so row mutations cannot accidentally use
/// a catalog loaded from another database. Raw Engine remains a substrate API.
pub struct Database {
    engine: Engine,
    catalog: Catalog,
    // Declared after engine so its writer/barrier handles drop before the lease.
    _lease: std::fs::File,
    unusable: bool,
    adaptive: std::cell::RefCell<crate::adaptive::AdaptiveState>,
    directory: std::path::PathBuf,
    checkpoint_trigger: u64,
    checkpoint_count: u64,
    rotation_count: u64,
    grouping: crate::grouping::GroupController,
}

#[derive(Debug, Serialize)]
pub struct MaintenanceStats {
    pub backend: StorageBackend,
    pub checkpoint_trigger_bytes: u64,
    pub retained_wal_bytes: u64,
    pub serving_entries: usize,
    pub checkpoints: u64,
    pub rotations: u64,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message.into())
}
fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && !name.contains('\0') && !name.starts_with("__flashdb_")
}

impl Schema {
    pub fn validate(&self) -> io::Result<()> {
        if self.version != 1 || self.entities.is_empty() || self.entities.len() > 128 {
            return Err(invalid("schema requires version 1 and 1..128 entities"));
        }
        if serde_json::to_vec(self).map_err(io::Error::other)?.len() > 65_536 {
            return Err(invalid("schema exceeds 64 KiB"));
        }
        for (name, entity) in &self.entities {
            if !valid_name(name)
                || entity.fields.is_empty()
                || entity.fields.len() > 128
                || entity.unique.len() > 16
            {
                return Err(invalid("invalid entity schema"));
            }
            if entity.fields.keys().any(|f| !valid_name(f) || f == "_ref") {
                return Err(invalid("invalid or reserved field name"));
            }
            for field in entity.fields.values() {
                if field.kind == FieldType::Reference {
                    if !field
                        .target
                        .as_ref()
                        .is_some_and(|target| self.entities.contains_key(target))
                    {
                        return Err(invalid("reference requires a declared target entity"));
                    }
                } else if field.target.is_some() || field.reverse_unique {
                    return Err(invalid(
                        "target and reverse_unique require a reference field",
                    ));
                }
            }
            for (constraint, fields) in &entity.unique {
                if !valid_name(constraint) || fields.is_empty() || fields.len() > 8 {
                    return Err(invalid("invalid unique constraint"));
                }
                let distinct: std::collections::BTreeSet<_> = fields.iter().collect();
                if distinct.len() != fields.len()
                    || fields.iter().any(|f| {
                        !entity.fields.contains_key(f) || entity.fields[f].kind == FieldType::Json
                    })
                {
                    return Err(invalid(
                        "unique constraints require distinct declared scalar fields",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Entity {
    fn validate_row(&self, row: &Map<String, Value>) -> io::Result<()> {
        if row.len() != self.fields.len() {
            return Err(invalid("row must provide exactly the declared fields"));
        }
        for (name, field) in &self.fields {
            let value = row
                .get(name)
                .ok_or_else(|| invalid(format!("missing field {name}")))?;
            let valid = if value.is_null() {
                field.nullable
            } else {
                match field.kind {
                    FieldType::Text => value.is_string(),
                    FieldType::Integer => value.as_i64().is_some(),
                    FieldType::Boolean => value.is_boolean(),
                    FieldType::Json => true,
                    FieldType::Reference => value.as_u64().is_some_and(|reference| reference > 0),
                }
            };
            if !valid {
                return Err(invalid(format!("invalid type/null for {name}")));
            }
        }
        crate::budget::validate_map(row.iter())?;
        crate::budget::encoded_size(row, 65_536, "row exceeds 64 KiB")?;
        Ok(())
    }

    fn unique_value(
        &self,
        fields: &[String],
        row: &Map<String, Value>,
    ) -> io::Result<Option<Vec<u8>>> {
        let values: Vec<_> = fields.iter().map(|field| &row[field]).collect();
        if values.iter().any(|v| v.is_null()) {
            return Ok(None);
        }
        serde_json::to_vec(&values)
            .map(Some)
            .map_err(io::Error::other)
    }
}

impl Catalog {
    fn from_schema(schema: Schema) -> Self {
        let references = schema
            .entities
            .iter()
            .flat_map(|(source, entity)| {
                entity.fields.iter().filter_map(|(name, field)| {
                    if field.kind != FieldType::Reference {
                        return None;
                    }
                    Some(ReferenceSpec {
                        source: source.clone(),
                        field: name.clone(),
                        target: field.target.clone().expect("validated reference target"),
                        unique: field.reverse_unique,
                    })
                })
            })
            .collect();
        Self { schema, references }
    }
    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    pub fn open(engine: &Engine) -> io::Result<Option<Self>> {
        let mut schema = None;
        engine.scan_primary(CATALOG_ENTITY, |_, doc| {
            if schema.is_some() {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "multiple catalog roots",
                ));
            }
            if doc.len() > 65_536 {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "catalog exceeds 64 KiB",
                ));
            }
            let parsed: Schema = serde_json::from_slice(doc)
                .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
            parsed.validate()?;
            schema = Some(parsed);
            Ok(())
        })?;
        Ok(schema.map(Self::from_schema))
    }

    /// Initial declaration only: refuse retrofitting unchecked constraints onto
    /// existing rows. Schema evolution requires its own validation/migration path.
    pub fn install(engine: &mut Engine, schema: Schema) -> io::Result<Self> {
        schema.validate()?;
        if Self::open(engine)?.is_some() {
            return Err(io::Error::new(
                ErrorKind::AlreadyExists,
                "catalog already installed",
            ));
        }
        for entity in schema.entities.keys() {
            engine.scan_primary(entity.as_bytes(), |_, _| {
                Err(invalid("cannot install schema over existing entity rows"))
            })?;
        }
        let op = Op::PutDoc {
            entity: CATALOG_ENTITY.to_vec(),
            handle: engine.next_handle()?,
            doc: serde_json::to_vec(&schema).map_err(io::Error::other)?,
        };
        match engine.commit_block(b"flashdb-catalog-install-v1", &[op])? {
            Outcome::Committed { .. } => Ok(Self::from_schema(schema)),
            _ => Err(io::Error::other("catalog installation did not commit")),
        }
    }

    fn validate_mutations(&self, mutations: &[Mutation]) -> io::Result<()> {
        if mutations.is_empty() || mutations.len() > 1000 {
            return Err(invalid(
                "atomic block requires 1..1000 mutations within 64 KiB",
            ));
        }
        // Shape/type errors are found before a guard miss can short-circuit.
        for mutation in mutations {
            let entity = match mutation {
                Mutation::Insert { entity, .. }
                | Mutation::Replace { entity, .. }
                | Mutation::Delete { entity, .. }
                | Mutation::Adjust { entity, .. }
                | Mutation::AdjustOne { entity, .. }
                | Mutation::ReplaceOne { entity, .. }
                | Mutation::DeleteOne { entity, .. } => entity,
            };
            let definition = self
                .schema
                .entities
                .get(entity)
                .ok_or_else(|| invalid("unknown schema entity"))?;
            match mutation {
                Mutation::Insert { row, .. }
                | Mutation::Replace { row, .. }
                | Mutation::ReplaceOne { row, .. } => definition.validate_row(row)?,
                Mutation::Adjust { field, .. } | Mutation::AdjustOne { field, .. } => {
                    if definition.fields.get(field).map(|f| &f.kind) != Some(&FieldType::Integer) {
                        return Err(invalid("adjust requires an integer field"));
                    }
                }
                _ => {}
            }
            if let Mutation::AdjustOne { predicates, .. }
            | Mutation::ReplaceOne { predicates, .. }
            | Mutation::DeleteOne { predicates, .. } = mutation
            {
                if predicates.is_empty() {
                    return Err(invalid("one-row mutation requires a nonempty selector"));
                }
                for (field, value) in predicates {
                    if field == "_ref" {
                        if !value.is_null() && value.as_i64().is_none() && value.as_u64().is_none()
                        {
                            return Err(invalid("identity selector requires an integer or null"));
                        }
                        continue;
                    }
                    let declared = definition
                        .fields
                        .get(field)
                        .ok_or_else(|| invalid("unknown selector field"))?;
                    let correct = if value.is_null() {
                        true
                    } else {
                        match declared.kind {
                            FieldType::Text => value.is_string(),
                            FieldType::Integer => value.as_i64().is_some(),
                            FieldType::Boolean => value.is_boolean(),
                            FieldType::Json => false,
                            FieldType::Reference => {
                                value.as_u64().is_some_and(|reference| reference > 0)
                            }
                        }
                    };
                    if !correct {
                        return Err(invalid("selector value has an incompatible type"));
                    }
                }
            }
        }
        crate::budget::encoded_size(
            mutations,
            65_536,
            "atomic block requires 1..1000 mutations within 64 KiB",
        )?;
        Ok(())
    }

    /// One atomic block over logical row references. A guard miss publishes no
    /// mutations. `block_id` is the engine's internal replay identity, not a
    /// request-result journal: Replayed intentionally carries no invented refs.
    pub(crate) fn apply(
        &self,
        engine: &mut Engine,
        block_id: &[u8],
        mutations: &[Mutation],
        adaptive: &mut crate::adaptive::AdaptiveState,
    ) -> io::Result<AtomicOutcome> {
        let mut staged = stage::StagedBlock::new(self, engine);
        for mutation in mutations {
            match staged.apply_validated(mutation)? {
                stage::StageAction::ConditionFailed => return Ok(AtomicOutcome::ConditionFailed),
                stage::StageAction::Inserted(reference) => debug_assert!(reference > 0),
                stage::StageAction::Applied => {}
            }
        }
        staged.finish()?.commit(engine, block_id, adaptive)
    }

    fn resolve_one(
        &self,
        engine: &Engine,
        entity: &str,
        predicates: &BTreeMap<String, Value>,
        projected: &BTreeMap<(String, u64), Option<Map<String, Value>>>,
    ) -> io::Result<Option<u64>> {
        self.resolve_one_among(engine, entity, predicates, projected, || Ok(None), |id, _| id)
    }

    /// Resolve declared identities and unique keys before computing learned
    /// candidates. Project from the matching row while it is still decoded.
    /// #1809: `candidates` is the optional set of row identities an access path
    /// says can match. It only narrows which stored rows are examined -- each one
    /// is still re-tested against `predicates`, and ambiguity is still an error,
    /// so the answer cannot differ from the full scan. `None` keeps the full scan.
    fn resolve_one_among<T>(
        &self,
        engine: &Engine,
        entity: &str,
        predicates: &BTreeMap<String, Value>,
        projected: &BTreeMap<(String, u64), Option<Map<String, Value>>>,
        candidates: impl FnOnce() -> io::Result<Option<Vec<u64>>>,
        project: impl Fn(u64, &Map<String, Value>) -> T,
    ) -> io::Result<Option<T>> {
        let matches = |reference: u64, row: &Map<String, Value>| {
            predicates.iter().all(|(field, value)| {
                if field == "_ref" {
                    value == &Value::from(reference)
                } else {
                    row.get(field) == Some(value)
                }
            })
        };
        let mut found = None;
        let mut accept = |reference, row: &Map<String, Value>| -> io::Result<()> {
            if found.is_some() {
                return Err(invalid("one-row selector is ambiguous"));
            }
            found = Some(project(reference, row));
            Ok(())
        };
        for ((name, reference), row) in projected {
            if name == entity {
                if let Some(row) = row.as_ref().filter(|row| matches(*reference, row)) {
                    accept(*reference, row)?;
                }
            }
        }
        if let Some(identity) = predicates.get("_ref") {
            if let Some(reference) = identity.as_u64() {
                if !projected.contains_key(&(entity.to_owned(), reference)) {
                    if let Some(doc) = engine.get(entity.as_bytes(), reference)? {
                        if doc.len() > 65_536 {
                            return Err(io::Error::new(
                                ErrorKind::InvalidData,
                                "stored row exceeds 64 KiB",
                            ));
                        }
                        let row: Map<String, Value> = serde_json::from_slice(&doc)
                            .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
                        if matches(reference, &row) {
                            accept(reference, &row)?;
                        }
                    }
                }
            }
            return Ok(found);
        }
        let definition = &self.schema.entities[entity];
        // An ordinary declared candidate key is usable without exposing its
        // constraint/index name in the request. Null keys use the scan path.
        let candidate = definition.unique.iter().find(|(_, fields)| {
            fields
                .iter()
                .all(|field| predicates.get(field).is_some_and(|value| !value.is_null()))
        });
        if let Some((constraint, fields)) = candidate {
            let values: Vec<_> = fields.iter().map(|field| &predicates[field]).collect();
            let key = serde_json::to_vec(&values).map_err(io::Error::other)?;
            if let Some(reference) =
                engine.unique_lookup(entity.as_bytes(), constraint.as_bytes(), &key)?
            {
                if !projected.contains_key(&(entity.to_owned(), reference)) {
                    let doc = engine.get(entity.as_bytes(), reference)?.ok_or_else(|| {
                        io::Error::new(ErrorKind::InvalidData, "dangling unique selector")
                    })?;
                    if doc.len() > 65_536 {
                        return Err(io::Error::new(
                            ErrorKind::InvalidData,
                            "stored row exceeds 64 KiB",
                        ));
                    }
                    let row: Map<String, Value> = serde_json::from_slice(&doc)
                        .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
                    if matches(reference, &row) {
                        accept(reference, &row)?;
                    }
                }
            }
        } else if let Some(handles) = candidates()? {
            // The access path already named the rows that can match; this still
            // re-tests each one, so a stale or narrowed candidate set can only
            // lose a row the path claimed, never invent the wrong answer.
            for reference in &handles {
                if projected.contains_key(&(entity.to_owned(), *reference)) {
                    continue;
                }
                let Some(doc) = engine.get(entity.as_bytes(), *reference)? else {
                    continue;
                };
                if doc.len() > 65_536 {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "stored row exceeds 64 KiB",
                    ));
                }
                let row: Map<String, Value> = serde_json::from_slice(&doc)
                    .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
                if matches(*reference, &row) {
                    accept(*reference, &row)?;
                }
            }
        } else {
            engine.scan_primary(entity.as_bytes(), |reference, doc| {
                if projected.contains_key(&(entity.to_owned(), reference)) {
                    return Ok(());
                }
                if doc.len() > 65_536 {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "stored row exceeds 64 KiB",
                    ));
                }
                let row: Map<String, Value> = serde_json::from_slice(doc)
                    .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
                if matches(reference, &row) {
                    accept(reference, &row)?;
                }
                Ok(())
            })?;
        }
        Ok(found)
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn direct_selectors_skip_fallback_and_still_check_private_rows() {
        let root = crate::platform::test_directory("direct-selector");
        let schema: Schema = serde_json::from_value(json!({
            "version": 1, "entities": {"E": {
                "fields": {"n": {"type": "integer"}},
                "unique": {"by_n": ["n"]}
            }}
        })).unwrap();
        let mut db = Database::create(root.join("database"), schema).unwrap();
        let insert: Mutation = serde_json::from_value(
            json!({"op":"insert","entity":"E","row":{"n":7}}),
        ).unwrap();
        let AtomicOutcome::Committed { inserted, .. } = db.atomic(&[insert.clone()]).unwrap()
        else {
            panic!("seed failed");
        };
        let mut staged = stage::StagedBlock::new(&db.catalog, &db.engine);
        let select = ["n".to_string(), "_ref".to_string()];
        let fallback = || panic!("direct selector invoked learned fallback");
        let key = BTreeMap::from([("n".to_string(), json!(7))]);
        let id = BTreeMap::from([("_ref".to_string(), json!(inserted[0]))]);
        for selector in [&key, &id] {
            let row = staged.read_one_with("E", selector, &select, fallback).unwrap();
            assert_eq!(row, Some(json!({"n":7,"_ref":inserted[0]})));
        }
        staged.apply_validated(&insert).unwrap();
        let error = staged.read_one_with("E", &key, &select, fallback).unwrap_err();
        assert!(error.to_string().contains("ambiguous"));
        drop(staged);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn read_only_or_rejected_groups_do_not_consume_a_write_barrier() {
        for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
            let root = crate::platform::test_directory("no-op-barrier");
            let path = root.join("database");
            let schema: Schema = serde_json::from_value(
                json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"}}}}}),
            )
            .unwrap();
            let mut db = Database::create_with_backend(&path, schema, backend).unwrap();
            let missing: AtomicRequest = serde_json::from_value(
                json!({"mutations":[{"op":"delete","entity":"E","reference":999}]}),
            )
            .unwrap();
            db.engine.arm_sync_error();
            let result = db.execute_batch(&[missing]).unwrap();
            assert_eq!(result.durability_groups, 0);
            assert_eq!(result.requests[0].main, AtomicOutcome::ConditionFailed);
            let write: AtomicRequest = serde_json::from_value(
                json!({"mutations":[{"op":"insert","entity":"E","row":{"n":1}}]}),
            )
            .unwrap();
            let failure = db.execute_batch(&[write]).unwrap_err();
            assert!(failure.source.to_string().contains("injected"));
            assert!(failure.durable.is_empty());
            drop(db);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn failed_batch_sync_does_not_acknowledge_published_but_unsynced_rows() {
        for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
            let dir = std::env::temp_dir().join(format!(
                "flashdb-batch-sync-{}-{backend:?}",
                std::process::id()
            ));
            let schema: Schema = serde_json::from_value(
                json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"}}}}}),
            )
            .unwrap();
            let mut db = Database::create_with_backend(&dir, schema, backend).unwrap();
            let request: AtomicRequest = serde_json::from_value(
                json!({"mutations":[{"op":"insert","entity":"E","row":{"n":1}}]}),
            )
            .unwrap();
            db.engine.arm_sync_error();
            let failure = db.execute_batch(&[request]).unwrap_err();
            assert!(failure.source.to_string().contains("injected"));
            assert!(failure.durable.is_empty());
            assert_eq!(failure.unacknowledged_from, 0);
            assert!(failure.requires_reopen);
            let query: crate::query::ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","select":["n"],"order_by":["n"],"limit":10}}}})).unwrap();
            assert!(db.read(query.clone()).is_err());
            drop(db);
            let db = Database::open(&dir).unwrap();
            // Complete but unacknowledged WAL frames may survive. Recovery must not
            // silently turn the prior failure into an acknowledgement.
            let expected = if backend == StorageBackend::Legacy {
                vec![json!({"n":1})]
            } else {
                Vec::new()
            };
            assert_eq!(db.read(query).unwrap().blocks["q"], expected);
            drop(db);
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}

impl Database {
    pub fn create(directory: impl AsRef<std::path::Path>, schema: Schema) -> io::Result<Self> {
        Self::create_with_backend(directory, schema, StorageBackend::Btree)
    }

    /// Explicit physical pager selection belongs to instance policy, never
    /// the business request. Existing logical API and constraints are shared.
    pub fn create_with_backend(
        directory: impl AsRef<std::path::Path>,
        schema: Schema,
        backend: StorageBackend,
    ) -> io::Result<Self> {
        schema.validate()?;
        std::fs::create_dir(directory.as_ref())?;
        let directory = std::fs::canonicalize(directory.as_ref())?;
        let parent = directory
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        crate::platform::sync_directory(parent)?;
        let lease = crate::platform::lock_directory(&directory)?;
        let mut engine = match backend {
            StorageBackend::Legacy => Engine::create(directory.join("data.wal"))?,
            StorageBackend::Btree => Engine::create_btree(&directory.join("data.redb"))?,
        };
        let catalog = Catalog::install(&mut engine, schema)?;
        Ok(Self {
            engine,
            catalog,
            _lease: lease,
            unusable: false,
            adaptive: std::cell::RefCell::default(),
            directory,
            checkpoint_trigger: 64 * 1024 * 1024,
            checkpoint_count: 0,
            rotation_count: 0,
            grouping: crate::grouping::GroupController::default(),
        })
    }

    pub fn open(directory: impl AsRef<std::path::Path>) -> io::Result<Self> {
        let directory = std::fs::canonicalize(directory.as_ref())?;
        let lease = crate::platform::lock_directory(&directory)?;
        let engine = Engine::open(&directory)?;
        let catalog =
            Catalog::open(&engine)?.ok_or_else(|| invalid("instance has no logical catalog"))?;
        Ok(Self {
            engine,
            catalog,
            _lease: lease,
            unusable: false,
            adaptive: std::cell::RefCell::default(),
            directory,
            checkpoint_trigger: 64 * 1024 * 1024,
            checkpoint_count: 0,
            rotation_count: 0,
            grouping: crate::grouping::GroupController::default(),
        })
    }

    pub fn schema(&self) -> &Schema {
        self.catalog.schema()
    }
    pub fn revision(&self) -> u64 {
        self.engine.csn()
    }

    pub fn storage_backend(&self) -> StorageBackend {
        self.engine.backend()
    }

    /// Fresh atomic invocation; no client idempotency promise is made. A future
    /// optional request journal must preserve exact intent and original results.
    pub fn atomic(&mut self, mutations: &[Mutation]) -> io::Result<AtomicOutcome> {
        self.catalog.validate_mutations(mutations)?;
        let timing = self.grouping.begin(1);
        let result = self.atomic_validated(mutations);
        self.grouping.finish(timing);
        result
    }

    fn atomic_validated(&mut self, mutations: &[Mutation]) -> io::Result<AtomicOutcome> {
        self.healthy()?;
        if !self.engine.group_open() {
            self.maintain()?;
        }
        let identity = format!("flashdb-atomic-{}", self.engine.csn());
        let attempt = self.catalog.apply(
            &mut self.engine,
            identity.as_bytes(),
            mutations,
            &mut self.adaptive.borrow_mut(),
        );
        let outcome = match attempt {
            Ok(outcome) => outcome,
            Err(error) => {
                self.unusable |= error.kind() != ErrorKind::InvalidInput;
                return Err(error);
            }
        };
        if matches!(outcome, AtomicOutcome::Replayed { .. }) {
            return Err(io::Error::other(
                "fresh atomic identity unexpectedly replayed",
            ));
        }
        Ok(outcome)
    }

    /// Submit the complete atomic intent and its expected-condition fallback in
    /// one call. Constraint violations and errors never take the fallback.
    pub fn execute_atomic(&mut self, request: &AtomicRequest) -> io::Result<AtomicExecution> {
        self.validate_atomic(request)?;
        let timing = self.grouping.begin(1);
        let result = self.execute_atomic_validated(request);
        self.grouping.finish(timing);
        result
    }

    fn validate_atomic(&self, request: &AtomicRequest) -> io::Result<()> {
        self.healthy()?;
        self.catalog.validate_mutations(&request.mutations)?;
        if let Some(fallback) = &request.on_condition_miss {
            self.catalog.validate_mutations(fallback)?;
        }
        if let Some(returning) = &request.returning {
            crate::query::validate_binding_budget(&returning.params, &returning.blocks)?;
            self.prepare_read(returning.clone())?;
        }
        crate::budget::encoded_size(request, 65_536, "atomic request exceeds 64 KiB")?;
        Ok(())
    }

    fn execute_atomic_validated(&mut self, request: &AtomicRequest) -> io::Result<AtomicExecution> {
        let main = self.atomic_validated(&request.mutations)?;
        let on_condition_miss = if main == AtomicOutcome::ConditionFailed {
            request
                .on_condition_miss
                .as_ref()
                .map(|fallback| self.atomic_validated(fallback))
                .transpose()?
        } else {
            None
        };
        self.finish_execution(main, on_condition_miss, request.returning.as_ref())
    }

    fn finish_execution(
        &mut self,
        main: AtomicOutcome,
        on_condition_miss: Option<AtomicOutcome>,
        returning: Option<&crate::query::ReadRequest>,
    ) -> io::Result<AtomicExecution> {
        let succeeded = matches!(
            main,
            AtomicOutcome::Committed { .. } | AtomicOutcome::Unchanged { .. }
        ) || on_condition_miss.as_ref().is_some_and(|outcome| {
            matches!(
                outcome,
                AtomicOutcome::Committed { .. } | AtomicOutcome::Unchanged { .. }
            )
        });
        let mut returned = None;
        let mut returned_bytes = 0;
        let mut read_error = None;
        let mut continuations = None;
        if succeeded {
            if let Some(query) = returning {
                match self.read(query.clone()) {
                    Ok(result) => {
                        returned_bytes = result
                            .encoded_result_bytes
                            .saturating_add(result.encoded_continuation_bytes);
                        returned = Some(result.blocks);
                        if !result.continuations.is_empty() {
                            continuations = Some(result.continuations);
                        }
                    }
                    Err(error) => {
                        let requires_reopen = error.kind() != ErrorKind::InvalidInput;
                        self.unusable |= requires_reopen;
                        read_error = Some(ReadFailure {
                            message: error.to_string(),
                            requires_reopen,
                        });
                    }
                }
            }
        }
        Ok(AtomicExecution {
            returned_bytes,
            main,
            on_condition_miss,
            returned,
            read_error,
            continuations,
        })
    }

    fn healthy(&self) -> io::Result<()> {
        self.engine.ensure_healthy()?;
        if self.unusable {
            Err(io::Error::new(
                ErrorKind::BrokenPipe,
                "database requires reopen after an incomplete or failed operation",
            ))
        } else {
            Ok(())
        }
    }

    /// Already-ready business requests, with separate atomic outcomes. No timer
    /// waits to fill a batch. A singleton flushes immediately; ready requests
    /// share bounded groups (16 requests or >=16 MiB WAL, at most one 8 MiB
    /// block of overshoot). No response is acknowledged before its group sync.
    pub fn execute_batch(
        &mut self,
        requests: &[AtomicRequest],
    ) -> Result<BatchExecution, BatchFailure> {
        self.execute_batch_inner(
            requests,
            Self::validate_atomic,
            Self::execute_atomic_validated,
        )
    }

    fn execute_batch_inner<T: Serialize>(
        &mut self,
        requests: &[T],
        validate: fn(&Self, &T) -> io::Result<()>,
        execute: fn(&mut Self, &T) -> io::Result<AtomicExecution>,
    ) -> Result<BatchExecution, BatchFailure> {
        let preflight = (|| -> io::Result<()> {
            self.healthy()?;
            if requests.is_empty() || requests.len() > 1024 {
                return Err(invalid("batch requires 1..1024 requests within 4 MiB"));
            }
            for request in requests {
                validate(self, request)?;
            }
            crate::budget::encoded_size(
                requests,
                4 * 1024 * 1024,
                "batch requires 1..1024 requests within 4 MiB",
            )?;
            Ok(())
        })();
        if let Err(source) = preflight {
            return Err(BatchFailure {
                durable: Vec::new(),
                unacknowledged_from: 0,
                source,
                requires_reopen: self.unusable,
            });
        }
        let mut durable = Vec::new();
        let batch_timing = self.grouping.begin(requests.len());
        let mut group_limit = 16usize;
        let mut pending = Vec::new();
        let mut groups = 0;
        let mut group_start = 0;
        let mut returned_bytes = 0usize;
        let mut returned_allocation = 0usize;
        for (index, request) in requests.iter().enumerate() {
            let attempt = (|| -> io::Result<()> {
                if !self.engine.group_open() {
                    self.maintain()?;
                    self.engine.begin_group()?;
                    group_start = self.engine.group_input_bytes();
                    group_limit = self.grouping.limit(requests.len() - index);
                }
                let stage_timing = self.grouping.timing();
                let mut outcome = execute(self, request)?;
                self.grouping.stage(stage_timing);
                let allocation = outcome
                    .returned
                    .as_ref()
                    .map(crate::budget::blocks)
                    .unwrap_or(0)
                    .saturating_add(
                        outcome
                            .continuations
                            .as_ref()
                            .map(crate::query::continuations_charge)
                            .unwrap_or(0),
                    );
                let allocation_overflow =
                    returned_allocation.saturating_add(allocation) > crate::budget::WORKING_BYTES;
                if returned_bytes + outcome.returned_bytes > 16 * 1024 * 1024 || allocation_overflow
                {
                    outcome.returned = None;
                    outcome.continuations = None;
                    outcome.returned_bytes = 0;
                    outcome.read_error = Some(ReadFailure {
                        message: if allocation_overflow {"batch returned allocation exceeds 32 MiB; write outcome remains authoritative"} else {"batch returned data exceeds 16 MiB; write outcome remains authoritative"}.into(),
                        requires_reopen: false,
                    });
                }
                returned_bytes += outcome.returned_bytes;
                if outcome.returned.is_some() {
                    returned_allocation = returned_allocation.saturating_add(allocation);
                }
                pending.push(outcome);
                let written = self.engine.group_input_bytes().saturating_sub(group_start);
                if pending.len() >= group_limit
                    || written >= 16 * 1024 * 1024
                    || index + 1 == requests.len()
                {
                    let end_timing = self.grouping.timing();
                    self.engine.end_group()?;
                    self.grouping.group_end(end_timing);
                    if written > 0 {
                        groups += 1;
                    }
                    durable.append(&mut pending);
                }
                Ok(())
            })();
            if let Err(source) = attempt {
                self.grouping.finish(batch_timing);
                self.unusable = true;
                let unacknowledged_from = durable.len();
                return Err(BatchFailure {
                    durable,
                    unacknowledged_from,
                    source,
                    requires_reopen: true,
                });
            }
        }
        self.grouping.finish(batch_timing);
        Ok(BatchExecution {
            requests: durable,
            durability_groups: groups,
        })
    }

    fn prepare_read(
        &self,
        request: crate::query::ReadRequest,
    ) -> io::Result<crate::query::ReadPlan> {
        self.healthy()?;
        prepare_schema_read(self.schema(), request)
    }

    pub fn read(
        &self,
        request: crate::query::ReadRequest,
    ) -> io::Result<crate::query::ReadExecution> {
        use crate::adaptive::{Pattern, ReadSession};
        let finds: Vec<_> = request
            .blocks
            .iter()
            .map(|(name, block)| (name.clone(), block.find.clone()))
            .collect();
        // #1047: `Find.join.from` names a block, not a table. The layout layer
        // needs block->entity to learn which table a projection is for. It is
        // the request's own text, not a physical hint; a block without a join
        // never consults it.
        let parents: BTreeMap<String, String> = request
            .blocks
            .iter()
            .map(|(name, block)| (name.clone(), block.find.entity.clone()))
            .collect();
        // #1281: a child block reaches its source parent's predicate values
        // through this by-name view. `request` is moved into `prepare_read`
        // below, so the params are taken out first; they are what resolves a
        // `Binding::Param` parent predicate.
        let by_name: BTreeMap<String, crate::query::Find> = finds.iter().cloned().collect();
        let request_params = request.params.clone();
        let patterns: BTreeMap<_, _> = request
            .blocks
            .iter()
            .filter_map(|(name, block)| {
                Pattern::from_find(&block.find).map(|pattern| (name.clone(), pattern))
            })
            .collect();
        let plan = self.prepare_read(request)?;
        let session = std::cell::RefCell::new(ReadSession::default());
        let attempt = plan.execute_with_candidates(
            &self.engine,
            |block, find, params, blocks| {
                let source = self.candidate_source();
                source.block_candidates(
                    block, find, params, blocks, &parents, &by_name, &patterns, &session,
                )
            },
            |block, handle, row| {
                session.borrow_mut().row(
                    block,
                    handle,
                    row,
                    self.adaptive.borrow().remaining_budget(),
                );
            },
        );
        let result = match attempt {
            Ok(result) => result,
            Err(error) => {
                self.adaptive.borrow_mut().abandon(session.into_inner());
                return Err(error);
            }
        };
        self.record_read(
            &finds,
            &parents,
            &request_params,
            patterns,
            session.into_inner(),
            &result,
        )?;
        Ok(result)
    }

    /// Host/instance policy, never a physical hint in the business request.
    /// Reconfiguring discards disposable learned state; ordinary key planning remains.
    pub fn configure_adaptation(&self, enabled: bool, budget_bytes: usize) {
        self.adaptive.borrow_mut().configure(enabled, budget_bytes);
        self.engine.configure_physical(enabled);
    }

    pub fn physical_stats(&self) -> Option<crate::storage::PhysicalStats> {
        self.engine.physical_stats()
    }
    /// #1858: measurement control, not a business hint. Turning this off keeps
    /// observation and building on and stops only *serving*, so one arm pays
    /// the build cost and reaps no reuse. Without that arm, "learning did not
    /// pay" and "learning never got reused" cannot be told apart by counters.
    pub fn configure_learning_use(&self, use_learned: bool) {
        self.adaptive
            .borrow_mut()
            .configure_learning_use(use_learned);
        self.engine.configure_learning_use(use_learned);
    }

    /// Host policy/control for measuring the RAM and disk mechanisms separately.
    pub fn configure_disk_adaptation(&self, enabled: bool) {
        self.engine.configure_physical(enabled);
    }
    pub fn configure_disk_policy(&self, policy: crate::storage::DiskPolicy) {
        self.engine.configure_disk_policy(policy);
    }

    pub fn adaptation_stats(&self) -> AdaptiveStats {
        self.adaptive.borrow().stats()
    }
    pub fn configure_group_policy(&mut self, policy: crate::grouping::GroupPolicy) {
        self.grouping.configure(policy);
    }
    pub fn group_stats(&self) -> crate::grouping::GroupStats {
        self.grouping.stats()
    }

    pub fn checkpoint(&mut self) -> io::Result<()> {
        self.healthy()?;
        if self.engine.serving_memtable_entries() == 0 {
            return Ok(());
        }
        // Unpublished crash leftovers are not overwritten or deleted.
        let cutoff = self.engine.csn();
        let mut sequence = 0u64;
        let path = loop {
            let path = self
                .directory
                .join(format!("checkpoint-{cutoff}-{sequence}.tile"));
            if !path.try_exists()? {
                break path;
            }
            sequence = sequence
                .checked_add(1)
                .ok_or_else(|| io::Error::other("checkpoint names exhausted"))?;
        };
        self.engine
            .legacy_mut()
            .ok_or_else(|| invalid("legacy checkpoint unavailable"))?
            .publish_tile(path, cutoff)?;
        self.checkpoint_count += 1;
        Ok(())
    }

    /// Instance policy, not a business request hint. This bounds retained ingest
    /// between safe group boundaries, not total process RSS or the OS file cache.
    pub fn configure_checkpoint_bytes(&mut self, bytes: u64) -> io::Result<()> {
        if !(65_536..=1024 * 1024 * 1024).contains(&bytes) {
            return Err(invalid("checkpoint trigger must be within 64 KiB..1 GiB"));
        }
        self.checkpoint_trigger = bytes;
        Ok(())
    }

    pub fn maintenance_stats(&self) -> MaintenanceStats {
        MaintenanceStats {
            backend: self.engine.backend(),
            checkpoint_trigger_bytes: self.checkpoint_trigger,
            retained_wal_bytes: self.engine.wal_valid_len(),
            serving_entries: self.engine.serving_memtable_entries(),
            checkpoints: self.checkpoint_count,
            rotations: self.rotation_count,
        }
    }

    /// Failure occurs before the next write/group, preserving prior outcomes.
    pub fn maintain(&mut self) -> io::Result<()> {
        self.healthy()?;
        if self.engine.group_open() {
            return Err(invalid("maintenance requires a completed durability group"));
        }
        if self.engine.wal_valid_len() < self.checkpoint_trigger {
            return Ok(());
        }
        let attempt = (|| -> io::Result<()> {
            self.checkpoint()?;
            if self
                .engine
                .legacy_mut()
                .ok_or_else(|| invalid("legacy maintenance unavailable"))?
                .rotate_wal(0)?
            {
                self.rotation_count += 1;
            }
            Ok(())
        })();
        match attempt {
            Ok(()) => Ok(()),
            Err(error) => {
                self.unusable = true;
                Err(io::Error::new(error.kind(), format!("maintenance failed before next write group; no request in that group was applied: {error}")))
            }
        }
    }
}

fn prepare_schema_read(
    schema: &Schema,
    request: crate::query::ReadRequest,
) -> io::Result<crate::query::ReadPlan> {
    for block in request.blocks.values() {
        let find = &block.find;
        let entity = schema
            .entities
            .get(&find.entity)
            .ok_or_else(|| invalid("unknown schema entity"))?;
        let fields = find
            .select
            .iter()
            .chain(&find.order_by)
            .chain(find.predicates.keys())
            .chain(find.join.iter().flat_map(|join| join.on.keys()));
        for field in fields {
            if field != "_ref" && !entity.fields.contains_key(field) {
                return Err(invalid("unknown schema field"));
            }
        }
        for field in find.order_by.iter().chain(find.predicates.keys()) {
            if entity
                .fields
                .get(field)
                .is_some_and(|field| field.kind == FieldType::Json)
            {
                return Err(invalid(
                    "JSON fields cannot be compared or ordered in read v1",
                ));
            }
        }
        for (field, binding) in &find.predicates {
            let kind = if field == "_ref" {
                &FieldType::Integer
            } else {
                &entity.fields[field].kind
            };
            // A range has no single value to type-check; each present bound is
            // checked against the same schema field the equality form uses.
            if let Some(bounds) = binding.filter_bounds(&request.params)? {
                // Only a *range* is refused on a row identity: identity has no
                // business order. Membership and inequality are per-value
                // equality tests and stay meaningful there (#1441). Before this
                // check was narrowed, `_ref in [3, 7, 11]` -- a real request --
                // was rejected by the catalog path with a message about ranges.
                if field == "_ref" && matches!(binding, crate::query::Binding::Range(_)) {
                    return Err(invalid("a range predicate cannot select a row identity"));
                }
                if *kind == FieldType::Json {
                    return Err(invalid(
                        "JSON fields cannot be compared or ordered in read v1",
                    ));
                }
                for (bound_name, value) in bounds {
                    let valid = match kind {
                        FieldType::Text => value.is_string(),
                        FieldType::Integer => value.as_i64().is_some() || value.as_u64().is_some(),
                        // The comparable subset a range works in is integers and
                        // text; nothing else can be bounded with one meaning.
                        _ => false,
                    };
                    if !valid {
                        return Err(invalid(format!(
                            "bound {bound_name} on {field} differs from its schema field"
                        )));
                    }
                }
                continue;
            }
            let value = binding.resolve(&request.params)?;
            if value.is_null() {
                continue;
            }
            let valid = match kind {
                FieldType::Text => value.is_string(),
                FieldType::Integer => {
                    value.as_i64().is_some() || (field == "_ref" && value.as_u64().is_some())
                }
                FieldType::Boolean => value.is_boolean(),
                FieldType::Json => false,
                FieldType::Reference => value.as_u64().is_some_and(|reference| reference > 0),
            };
            if !valid {
                return Err(invalid("predicate type differs from its schema field"));
            }
        }
        if let Some(cursor) = find.page_cursor(&request.params)? {
            for (field, value) in find.order_by.iter().zip(&cursor.values) {
                if value.is_null() {
                    continue;
                }
                let kind = if field == "_ref" {
                    &FieldType::Reference
                } else {
                    &entity.fields[field].kind
                };
                let valid = match kind {
                    FieldType::Text => value.is_string(),
                    FieldType::Integer => value.as_i64().is_some(),
                    FieldType::Boolean => value.is_boolean(),
                    FieldType::Reference => value.as_u64().is_some_and(|reference| reference > 0),
                    FieldType::Json => false,
                };
                if !valid {
                    return Err(invalid("cursor type differs from its schema order field"));
                }
            }
        }
        if let Some(join) = &find.join {
            if let Some(source) = request.blocks.get(&join.from) {
                let source_entity = schema
                    .entities
                    .get(&source.find.entity)
                    .ok_or_else(|| invalid("unknown join entity"))?;
                for (left, right) in &join.on {
                    let left_type = if left == "_ref" {
                        Some(&FieldType::Integer)
                    } else {
                        entity.fields.get(left).map(|f| &f.kind)
                    };
                    let right_type = if right == "_ref" {
                        Some(&FieldType::Integer)
                    } else {
                        source_entity.fields.get(right).map(|f| &f.kind)
                    };
                    let reference_join = left_type == Some(&FieldType::Reference)
                        || right_type == Some(&FieldType::Reference);
                    let left_target = if left == "_ref" {
                        Some(&find.entity)
                    } else {
                        entity
                            .fields
                            .get(left)
                            .and_then(|field| field.target.as_ref())
                    };
                    let right_target = if right == "_ref" {
                        Some(&source.find.entity)
                    } else {
                        source_entity
                            .fields
                            .get(right)
                            .and_then(|field| field.target.as_ref())
                    };
                    let compatible = if reference_join {
                        left_target.is_some() && left_target == right_target
                    } else {
                        left_type == right_type
                    };
                    if left_type.is_none() || !compatible || left_type == Some(&FieldType::Json) {
                        return Err(invalid("join field types differ or are unsupported"));
                    }
                }
            }
        }
    }
    crate::query::ReadPlan::prepare(request)
}
