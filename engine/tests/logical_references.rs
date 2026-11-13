use flashdb_engine::model::{AtomicOutcome, Database, Mutation, Schema};
use flashdb_engine::program::AtomicInput;
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn setup(backend: StorageBackend, unique: bool) -> (std::path::PathBuf, Database) {
    let path = std::env::temp_dir().join(format!(
        "flashdb-references-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let schema:Schema=serde_json::from_value(json!({"version":1,"entities":{
        "Parent":{"fields":{"name":{"type":"text"}},"unique":{"name":["name"]}},
        "Other":{"fields":{"name":{"type":"text"}}},
        "Child":{"fields":{"name":{"type":"text"},"parent":{"type":"reference","target":"Parent","nullable":true,"reverse_unique":unique}},"unique":{"name":["name"]}}
    }})).unwrap();
    let db = Database::create_with_backend(&path, schema, backend).unwrap();
    (path, db)
}
fn execute(db: &mut Database, mutations: Value) -> AtomicOutcome {
    let input: AtomicInput = serde_json::from_value(json!({"mutations":mutations})).unwrap();
    db.execute_input(&input).unwrap().main
}
fn insert_parent(db: &mut Database, name: &str) -> u64 {
    let AtomicOutcome::Committed { inserted, .. } = execute(
        db,
        json!([{"op":"insert","entity":"Parent","row":{"name":name}}]),
    ) else {
        panic!()
    };
    inserted[0]
}
fn insert_child(db: &mut Database, name: &str, parent: Value) -> AtomicOutcome {
    execute(
        db,
        json!([{"op":"insert","entity":"Child","row":{"name":name,"parent":parent}}]),
    )
}
fn delete(entity: &str, reference: u64) -> Value {
    json!({"op":"delete","entity":entity,"reference":reference})
}
fn replace_child(reference: u64, name: &str, parent: Value) -> Value {
    json!({"op":"replace","entity":"Child","reference":reference,"row":{"name":name,"parent":parent}})
}

#[test]
fn references_target_entity_identity_and_restrict_parent_deletion_after_reopen() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend, false);
        let parent = insert_parent(&mut db, "P");
        assert!(matches!(
            insert_child(&mut db, "missing", json!(999_999)),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        let AtomicOutcome::Committed { inserted, .. } = execute(
            &mut db,
            json!([{"op":"insert","entity":"Other","row":{"name":"other"}}]),
        ) else {
            panic!()
        };
        assert!(matches!(
            insert_child(&mut db, "wrong-entity", json!(inserted[0])),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        let AtomicOutcome::Committed { inserted, .. } = insert_child(&mut db, "C", json!(parent))
        else {
            panic!()
        };
        let child = inserted[0];
        assert!(matches!(
            insert_child(&mut db, "null", Value::Null),
            AtomicOutcome::Committed { .. }
        ));
        drop(db);
        let mut db = Database::open(&path).unwrap();
        let revision = db.revision();
        assert!(matches!(
            execute(&mut db, json!([delete("Parent", parent)])),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        assert_eq!(db.revision(), revision);
        // Mutation order does not change final-net reference semantics.
        assert!(matches!(
            execute(
                &mut db,
                json!([delete("Parent", parent), delete("Child", child)])
            ),
            AtomicOutcome::Committed { .. }
        ));
        let next = insert_parent(&mut db, "P");
        assert_ne!(next, parent);
        assert!(matches!(
            insert_child(&mut db, "old-identity", json!(parent)),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn reverse_unique_checks_the_final_owners_and_allows_atomic_swaps_or_nulls() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend, true);
        let first = insert_parent(&mut db, "P1");
        let second = insert_parent(&mut db, "P2");
        let AtomicOutcome::Committed { inserted, .. } = insert_child(&mut db, "C1", json!(first))
        else {
            panic!()
        };
        let c1 = inserted[0];
        let AtomicOutcome::Committed { inserted, .. } = insert_child(&mut db, "C2", json!(second))
        else {
            panic!()
        };
        let c2 = inserted[0];
        let revision = db.revision();
        assert!(matches!(
            insert_child(&mut db, "duplicate", json!(first)),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        assert_eq!(db.revision(), revision);
        assert!(matches!(
            execute(
                &mut db,
                json!([
                    replace_child(c1, "C1", json!(second)),
                    replace_child(c2, "C2", json!(first))
                ])
            ),
            AtomicOutcome::Committed { .. }
        ));
        drop(db);
        let mut db = Database::open(&path).unwrap();
        assert!(matches!(
            insert_child(&mut db, "still-duplicate", json!(first)),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        assert!(matches!(
            execute(
                &mut db,
                json!([
                    replace_child(c2, "C2", Value::Null),
                    delete("Parent", first)
                ])
            ),
            AtomicOutcome::Committed { .. }
        ));
        assert!(matches!(
            insert_child(&mut db, "null1", Value::Null),
            AtomicOutcome::Committed { .. }
        ));
        assert!(matches!(
            insert_child(&mut db, "null2", Value::Null),
            AtomicOutcome::Committed { .. }
        ));
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn reverse_maintenance_is_atomic_with_uniques_condition_misses_and_ready_groups() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend, false);
        let parent = insert_parent(&mut db, "P");
        let input = |mutations| {
            serde_json::from_value::<AtomicInput>(json!({"mutations":mutations})).unwrap()
        };
        let requests = [
            input(json!([{"op":"insert","entity":"Child","row":{"name":"C","parent":parent}}])),
            input(json!([delete("Parent", parent)])),
        ];
        let batch = db.execute_inputs(&requests).unwrap();
        assert_eq!(batch.durability_groups, 1);
        assert!(matches!(
            batch.requests[0].main,
            AtomicOutcome::Committed { .. }
        ));
        assert!(matches!(
            batch.requests[1].main,
            AtomicOutcome::ConstraintViolation { .. }
        ));
        let AtomicOutcome::Committed { inserted, .. } = &batch.requests[0].main else {
            panic!()
        };
        let child = inserted[0];
        // A final unique conflict must not leak a staged reverse removal.
        assert!(matches!(
            execute(
                &mut db,
                json!([replace_child(child,"C",Value::Null),{"op":"insert","entity":"Parent","row":{"name":"P"}}])
            ),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        assert!(matches!(
            execute(&mut db, json!([delete("Parent", parent)])),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        let result = execute(
            &mut db,
            json!([
                replace_child(child, "C", Value::Null),
                delete("Child", 999_999)
            ]),
        );
        assert_eq!(result, AtomicOutcome::ConditionFailed);
        drop(db);
        let mut db = Database::open(&path).unwrap();
        assert!(matches!(
            execute(&mut db, json!([delete("Parent", parent)])),
            AtomicOutcome::ConstraintViolation { .. }
        ));
        assert!(matches!(
            execute(
                &mut db,
                json!([delete("Parent", parent), delete("Child", child)])
            ),
            AtomicOutcome::Committed { .. }
        ));
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn typed_reference_joins_match_only_the_declared_identity_domain() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend, false);
        let parent = insert_parent(&mut db, "P");
        insert_child(&mut db, "C", json!(parent));
        let mut query:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{
            "parent":{"find":{"entity":"Parent","select":["_ref"],"order_by":["_ref"],"limit":10}},
            "child":{"needs":["parent"],"find":{"entity":"Child","join":{"from":"parent","on":{"parent":"_ref"}},"select":["name"],"order_by":["name"],"limit":10}}
        }})).unwrap();
        assert_eq!(
            db.read(query.clone()).unwrap().blocks["child"],
            vec![json!({"name":"C"})]
        );
        query.blocks.get_mut("parent").unwrap().find.entity = "Other".into();
        assert_eq!(
            db.read(query).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        // Invalid reference values are input errors, not deferred constraints.
        let error = db
            .atomic(&[Mutation::Insert {
                entity: "Child".into(),
                row: json!({"name":"bad","parent":0})
                    .as_object()
                    .unwrap()
                    .clone(),
            }])
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}
