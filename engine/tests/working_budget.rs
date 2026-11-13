use flashdb_engine::model::{AtomicOutcome, Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "flashdb-working-budget-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}
fn schema() -> Schema {
    serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"},"j":{"type":"json"},"counter":{"type":"integer"}},"unique":{"n":["n"]}}}})).unwrap()
}
fn query(select: Value) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","select":select,"order_by":["n"],"limit":1000}}}})).unwrap()
}

#[test]
fn acknowledged_rust_json_values_match_the_actual_stored_document_reader_depth() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let path = path();
        let mut db = Database::create_with_backend(&path, schema(), backend).unwrap();
        let mut accepted = 0;
        for depth in 125..130 {
            let mut value = Value::Null;
            for _ in 0..depth {
                value = Value::Array(vec![value]);
            }
            let row: Map<_, _> = Map::from_iter([
                ("n".into(), json!(depth)),
                ("j".into(), value),
                ("counter".into(), json!(0)),
            ]);
            let encoded = serde_json::to_vec(&row).unwrap();
            let readable = serde_json::from_slice::<Map<String, Value>>(&encoded).is_ok();
            let revision = db.revision();
            let outcome = db.atomic(&[Mutation::Insert {
                entity: "E".into(),
                row,
            }]);
            assert_eq!(outcome.is_ok(), readable, "depth {depth}: {outcome:?}");
            if readable {
                assert!(matches!(outcome.unwrap(), AtomicOutcome::Committed { .. }));
                accepted += 1;
            } else {
                assert_eq!(
                    outcome.unwrap_err().kind(),
                    std::io::ErrorKind::InvalidInput
                );
                assert_eq!(db.revision(), revision);
            }
        }
        assert!(accepted > 0);
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(
            db.read(query(json!(["n"]))).unwrap().blocks["q"].len(),
            accepted
        );
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn json_allocation_amplification_is_bounded_without_partial_writes_or_poisoning() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let path = path();
        let mut db = Database::create_with_backend(&path, schema(), backend).unwrap();
        db.configure_adaptation(false, 0);
        let mut references = Vec::new();
        for n in 0..64 {
            // <64 KiB encoded, much larger after serde_json Value allocation.
            let row = json!({"n":n,"j":vec![0;30_000],"counter":0})
                .as_object()
                .unwrap()
                .clone();
            let AtomicOutcome::Committed { inserted, .. } = db
                .atomic(&[Mutation::Insert {
                    entity: "E".into(),
                    row,
                }])
                .unwrap()
            else {
                panic!()
            };
            references.extend(inserted);
        }
        let revision = db.revision();
        let mutations: Vec<_> = references
            .iter()
            .map(|&reference| Mutation::Adjust {
                entity: "E".into(),
                reference,
                field: "counter".into(),
                delta: 1,
                after_at_least: None,
            })
            .collect();
        let error = db.atomic(&mutations).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("staging exceeds 32 MiB"));
        assert_eq!(db.revision(), revision);
        let rows = db
            .read(query(json!(["counter"])))
            .unwrap()
            .blocks
            .remove("q")
            .unwrap();
        assert_eq!(rows, vec![json!({"counter":0}); 64]);
        let error = db.read(query(json!(["j"]))).unwrap_err();
        assert!(error.to_string().contains("working set exceeds 32 MiB"));
        // Both rejected operations leave the instance healthy and usable.
        assert!(matches!(
            db.atomic(&mutations[..1]).unwrap(),
            AtomicOutcome::Committed { .. }
        ));
        drop(db);
        let db = Database::open(&path).unwrap();
        let rows = db
            .read(query(json!(["counter"])))
            .unwrap()
            .blocks
            .remove("q")
            .unwrap();
        assert_eq!(rows[0], json!({"counter":1}));
        assert_eq!(rows[1..], vec![json!({"counter":0}); 63]);
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn retained_dependency_blocks_share_one_working_set_budget() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let path = path();
        let mut db = Database::create_with_backend(&path, schema(), backend).unwrap();
        db.configure_adaptation(false, 0);
        for n in 0..8 {
            let row = json!({"n":n,"j":vec![json!({"a":0});2000],"counter":0})
                .as_object()
                .unwrap()
                .clone();
            db.atomic(&[Mutation::Insert {
                entity: "E".into(),
                row,
            }])
            .unwrap();
        }
        let mut request = query(json!(["j"]));
        assert_eq!(db.read(request.clone()).unwrap().blocks["q"].len(), 8);
        request
            .blocks
            .insert("second".into(), request.blocks["q"].clone());
        let error = db.read(request).unwrap_err();
        assert!(error.to_string().contains("working set exceeds 32 MiB"));
        assert_eq!(db.read(query(json!(["n"]))).unwrap().blocks["q"].len(), 8);
        let request = flashdb_engine::model::AtomicRequest {
            mutations: vec![Mutation::AdjustOne {
                entity: "E".into(),
                predicates: std::collections::BTreeMap::from([("n".into(), json!(0))]),
                field: "counter".into(),
                delta: 1,
                after_at_least: None,
            }],
            on_condition_miss: None,
            returning: Some(query(json!(["j"]))),
        };
        let batch = db.execute_batch(&vec![request; 3]).unwrap();
        assert!(batch
            .requests
            .iter()
            .all(|result| matches!(result.main, AtomicOutcome::Committed { .. })));
        assert!(batch.requests[0].returned.is_some());
        assert!(batch.requests[1..]
            .iter()
            .all(|result| result.returned.is_none()
                && result
                    .read_error
                    .as_ref()
                    .is_some_and(|error| error.message.contains("allocation exceeds 32 MiB")
                        && !error.requires_reopen)));
        assert_eq!(
            db.read(query(json!(["counter"]))).unwrap().blocks["q"][0],
            json!({"counter":3})
        );
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}
