use flashdb_engine::model::{AtomicOutcome, AtomicRequest, Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "flashdb-btree-model-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}
fn insert(n: i64, group: &str) -> Mutation {
    Mutation::Insert {
        entity: "Row".into(),
        row: json!({"n":n,"group":group,"value":10})
            .as_object()
            .unwrap()
            .clone(),
    }
}
fn query() -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"rows":{"find":{"entity":"Row","select":["_ref","n","group","value"],"order_by":["n"],"limit":1000}}}})).unwrap()
}
fn schema(unique: bool) -> Schema {
    let mut value = json!({"version":1,"entities":{"Row":{"fields":{"n":{"type":"integer"},"group":{"type":"text"},"value":{"type":"integer"}}}}});
    if unique {
        value["entities"]["Row"]["unique"] = json!({"n":["n"]});
    }
    serde_json::from_value(value).unwrap()
}

#[test]
fn logical_results_match_both_pagers_through_groups_conflicts_guards_and_reopen() {
    for unique in [false, true] {
        let mut states = Vec::new();
        for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
            let path = path();
            let mut db = Database::create_with_backend(&path, schema(unique), backend).unwrap();
            let requests: Vec<_> = (0..40)
                .map(|n| AtomicRequest {
                    mutations: vec![insert(n, "G")],
                    on_condition_miss: None,
                    returning: Some(query()),
                })
                .collect();
            let batch = db.execute_batch(&requests).unwrap();
            assert_eq!(batch.durability_groups, 3);
            assert!(batch
                .requests
                .iter()
                .all(|r| matches!(r.main, AtomicOutcome::Committed { .. })));
            for (i, result) in batch.requests.iter().enumerate() {
                assert_eq!(result.returned.as_ref().unwrap()["rows"].len(), i + 1);
            }
            let revision = db.revision();
            let duplicate = db
                .atomic(&[insert(1, "other"), insert(200, "after")])
                .unwrap();
            if unique {
                assert!(matches!(
                    duplicate,
                    AtomicOutcome::ConstraintViolation { .. }
                ));
                assert_eq!(db.revision(), revision);
            } else {
                assert!(matches!(duplicate, AtomicOutcome::Committed { .. }));
            }
            let request:AtomicRequest=serde_json::from_value(json!({"mutations":[{"op":"adjust_one","entity":"Row","where":{"n":3},"field":"value","delta":-100,"after_at_least":0}],"on_condition_miss":[{"op":"insert","entity":"Row","row":{"n":300,"group":"fallback","value":0}}],"returning":query()})).unwrap();
            let result = db.execute_atomic(&request).unwrap();
            assert!(matches!(result.main, AtomicOutcome::ConditionFailed));
            assert!(matches!(
                result.on_condition_miss,
                Some(AtomicOutcome::Committed { .. })
            ));
            let expected = db.read(query()).unwrap().blocks;
            let revision = db.revision();
            drop(db);
            let mut db = Database::open(&path).unwrap();
            assert_eq!(db.storage_backend(), backend);
            assert_eq!(db.revision(), revision);
            assert_eq!(db.read(query()).unwrap().blocks, expected);
            // Removing the highest row must not recycle its reference on reopen.
            let top = expected["rows"].last().unwrap()["_ref"].as_u64().unwrap();
            db.atomic(&[Mutation::Delete {
                entity: "Row".into(),
                reference: top,
            }])
            .unwrap();
            drop(db);
            let mut db = Database::open(&path).unwrap();
            let inserted = db.atomic(&[insert(400, "new")]).unwrap();
            let AtomicOutcome::Committed { inserted, .. } = inserted else {
                panic!()
            };
            assert!(inserted[0] > top);
            let mut final_rows = db.read(query()).unwrap().blocks["rows"].clone();
            // Legacy's allocator is WAL-history based; logical row values still agree.
            for row in &mut final_rows {
                row.as_object_mut().unwrap().remove("_ref");
            }
            states.push(final_rows);
            drop(db);
            std::fs::remove_dir_all(path).unwrap();
        }
        assert_eq!(states[0], states[1]);
    }
}

#[test]
fn btree_unique_swap_is_validated_by_net_effect_and_conflict_changes_nothing() {
    let path = path();
    let mut db = Database::create_with_backend(&path, schema(true), StorageBackend::Btree).unwrap();
    let AtomicOutcome::Committed { inserted, .. } =
        db.atomic(&[insert(1, "A"), insert(2, "B")]).unwrap()
    else {
        panic!()
    };
    let replacement = |reference, n| Mutation::Replace {
        entity: "Row".into(),
        reference,
        row: json!({"n":n,"group":"swapped","value":20})
            .as_object()
            .unwrap()
            .clone(),
    };
    assert!(matches!(
        db.atomic(&[replacement(inserted[0], 2), replacement(inserted[1], 1)])
            .unwrap(),
        AtomicOutcome::Committed { .. }
    ));
    let before = db.read(query()).unwrap().blocks;
    assert!(matches!(
        db.atomic(&[replacement(inserted[0], 1)]).unwrap(),
        AtomicOutcome::ConstraintViolation { .. }
    ));
    assert_eq!(db.read(query()).unwrap().blocks, before);
    drop(db);
    let db = Database::open(&path).unwrap();
    assert_eq!(db.read(query()).unwrap().blocks, before);
    drop(db);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn btree_can_learn_and_keep_secondary_candidates_current_across_mutations() {
    let path = path();
    let mut db =
        Database::create_with_backend(&path, schema(false), StorageBackend::Btree).unwrap();
    db.atomic(
        &(0..200)
            .map(|n| insert(n, if n % 20 == 0 { "hot" } else { "cold" }))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let q:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"rows":{"find":{"entity":"Row","where":{"group":{"value":"hot"}},"select":["n","value"],"order_by":["n"],"limit":1000}}}})).unwrap();
    for _ in 0..5 {
        assert_eq!(db.read(q.clone()).unwrap().blocks["rows"].len(), 10);
    }
    assert_eq!(
        db.read(q.clone()).unwrap().work["rows"].access_path,
        "learned_covering"
    );
    db.atomic(&[insert(300, "hot")]).unwrap();
    assert_eq!(db.read(q.clone()).unwrap().blocks["rows"].len(), 11);
    drop(db);
    let db = Database::open(&path).unwrap();
    let result = db.read(q).unwrap();
    assert_eq!(result.blocks["rows"].len(), 11);
    assert_eq!(result.work["rows"].access_path, "learned_covering");
    drop(db);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn incremental_covering_build_keeps_updates_deletes_and_late_inserts_consistent() {
    let path = path();
    let mut db = Database::create_with_backend(&path, schema(true), StorageBackend::Btree).unwrap();
    db.configure_adaptation(true, 0); // force the disk representation, no RAM collection
    for group in 0..16 {
        db.atomic(
            &(group * 100..group * 100 + 100)
                .map(|n| insert(n, if n % 100 == 0 { "hot" } else { "cold" }))
                .collect::<Vec<_>>(),
        )
        .unwrap();
    }
    let q:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"rows":{"find":{"entity":"Row","where":{"group":{"value":"hot"}},"select":["n"],"order_by":["n"],"limit":1000}}}})).unwrap();
    for _ in 0..3 {
        assert_eq!(db.read(q.clone()).unwrap().blocks["rows"].len(), 16);
    }
    let stats = db.physical_stats().unwrap();
    assert_eq!(stats.building, 1);
    assert_eq!(stats.rows_built, 128);
    // Changes on both sides of the persisted cursor; all occur after the first
    // build chunk, without a long-lived source snapshot or copying the entity.
    let update = |n, group| Mutation::ReplaceOne {
        entity: "Row".into(),
        predicates: std::collections::BTreeMap::from([("n".into(), json!(n))]),
        row: json!({"n":n,"group":group,"value":77})
            .as_object()
            .unwrap()
            .clone(),
    };
    db.atomic(&[
        update(0, "cold"),
        update(1000, "cold"),
        update(1, "hot"),
        update(1001, "hot"),
        Mutation::DeleteOne {
            entity: "Row".into(),
            predicates: std::collections::BTreeMap::from([("n".into(), json!(100))]),
        },
        Mutation::DeleteOne {
            entity: "Row".into(),
            predicates: std::collections::BTreeMap::from([("n".into(), json!(1500))]),
        },
        insert(2000, "hot"),
    ])
    .unwrap();
    drop(db);
    let db = Database::open(&path).unwrap();
    db.configure_adaptation(true, 0);
    assert_eq!(db.physical_stats().unwrap().building, 1);
    for _ in 0..20 {
        db.read(q.clone()).unwrap();
    }
    let indexed = db.read(q.clone()).unwrap();
    assert_eq!(indexed.work["rows"].access_path, "learned_covering");
    assert_eq!(indexed.blocks["rows"].len(), 15);
    db.configure_adaptation(false, 0);
    let scan = db.read(q.clone()).unwrap();
    assert_eq!(scan.work["rows"].access_path, "scan");
    assert_eq!(indexed.blocks, scan.blocks);
    db.configure_adaptation(true, 0);
    // Additional output field is fetched from the authoritative row if it was
    // absent from the learned physical projection.
    let mut expanded = q;
    expanded
        .blocks
        .get_mut("rows")
        .unwrap()
        .find
        .select
        .push("value".into());
    let result = db.read(expanded.clone()).unwrap();
    assert_eq!(result.work["rows"].access_path, "learned_disk_secondary");
    db.configure_adaptation(false, 0);
    assert_eq!(result.blocks, db.read(expanded).unwrap().blocks);
    drop(db);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn bounded_registry_reclaims_cold_layouts_after_access_pattern_drift() {
    let path = path();
    let mut db =
        Database::create_with_backend(&path, schema(false), StorageBackend::Btree).unwrap();
    db.configure_adaptation(true, 0);
    db.atomic(
        &(0..200)
            .map(|n| insert(n, if n % 20 == 0 { "hot" } else { "cold" }))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let request = |fields: Vec<(&str, serde_json::Value)>| -> ReadRequest {
        let predicates: serde_json::Map<_, _> = fields
            .into_iter()
            .map(|(field, value)| (field.to_string(), json!({"value":value})))
            .collect();
        serde_json::from_value(json!({"version":1,"blocks":{"rows":{"find":{"entity":"Row","where":predicates,"select":["n"],"order_by":["n"],"limit":1000}}}})).unwrap()
    };
    for fields in [
        vec![("group", json!("hot"))],
        vec![("n", json!(0))],
        vec![("group", json!("hot")), ("n", json!(0))],
        vec![("group", json!("hot")), ("value", json!(10))],
    ] {
        let q = request(fields);
        for _ in 0..6 {
            db.read(q.clone()).unwrap();
        }
    }
    assert_eq!(db.physical_stats().unwrap().ready, 4);
    let shifted = request(vec![("n", json!(0)), ("value", json!(10))]);
    for _ in 0..50 {
        assert_eq!(
            db.read(shifted.clone()).unwrap().blocks["rows"],
            vec![json!({"n":0})]
        );
    }
    let stats = db.physical_stats().unwrap();
    assert!(stats.evictions > 0);
    assert!(stats.ready + stats.building + stats.retiring <= 4);
    assert_eq!(
        db.read(shifted.clone()).unwrap().work["rows"].access_path,
        "learned_covering"
    );
    drop(db);
    let db = Database::open(&path).unwrap();
    assert_eq!(
        db.read(shifted).unwrap().blocks["rows"],
        vec![json!({"n":0})]
    );
    drop(db);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn logical_identity_lookup_and_association_are_complete_without_learning() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let path = path();
        let mut db = Database::create_with_backend(&path, schema(false), backend).unwrap();
        db.configure_adaptation(false, 0);
        let AtomicOutcome::Committed { inserted, .. } =
            db.atomic(&[insert(7, "hot"), insert(8, "cold")]).unwrap()
        else {
            panic!()
        };
        let request = |reference: serde_json::Value| -> ReadRequest {
            serde_json::from_value(json!({"version":1,"blocks":{"rows":{"find":{"entity":"Row","where":{"_ref":{"value":reference}},"select":["n"],"order_by":["n"],"limit":10}}}})).unwrap()
        };
        let result = db.read(request(json!(inserted[0]))).unwrap();
        assert_eq!(result.blocks["rows"], vec![json!({"n":7})]);
        assert_eq!(result.work["rows"].access_path, "primary_key");
        assert_eq!(result.work["rows"].rows_examined, 1);
        for missing in [json!(u64::MAX), json!(-1), serde_json::Value::Null] {
            let result = db.read(request(missing)).unwrap();
            assert!(result.blocks["rows"].is_empty());
            assert_eq!(result.work["rows"].rows_examined, 0);
        }
        // A matching source value is a logical reference supplied by another
        // block. Its other semijoin/predicate fields still need to match.
        let joined:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{
            "source":{"find":{"entity":"Row","where":{"n":{"value":7}},"select":["_ref","n"],"order_by":["n"],"limit":1}},
            "rows":{"needs":["source"],"find":{"entity":"Row","join":{"from":"source","on":{"_ref":"_ref","n":"n"}},"select":["n"],"order_by":["n"],"limit":10}}
        }})).unwrap();
        let result = db.read(joined).unwrap();
        assert_eq!(result.blocks["rows"], vec![json!({"n":7})]);
        assert_eq!(result.work["rows"].access_path, "primary_key");
        db.atomic(&[Mutation::Delete {
            entity: "Row".into(),
            reference: inserted[0],
        }])
        .unwrap();
        assert!(db.read(request(json!(inserted[0]))).unwrap().blocks["rows"].is_empty());
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn identity_association_keeps_rows_when_source_documents_exceed_candidate_cache() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let path = path();
        let mut db = Database::create_with_backend(&path, schema(false), backend).unwrap();
        db.configure_adaptation(false, 0);
        let wide = "x".repeat(32_000);
        for n in 0..64 {
            db.atomic(&[insert(n, &wide)]).unwrap();
        }
        let joined:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{
            "source":{"find":{"entity":"Row","select":["_ref"],"order_by":["n"],"limit":64}},
            "rows":{"needs":["source"],"find":{"entity":"Row","join":{"from":"source","on":{"_ref":"_ref"}},"select":["n"],"order_by":["n"],"limit":64}}
        }})).unwrap();
        let result = db.read(joined).unwrap();
        assert_eq!(
            result.blocks["rows"],
            (0..64).map(|n| json!({"n":n})).collect::<Vec<_>>()
        );
        assert_eq!(result.work["rows"].access_path, "primary_key");
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}
