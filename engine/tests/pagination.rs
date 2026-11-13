use flashdb_engine::model::{AtomicOutcome, Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn setup(backend: StorageBackend) -> (std::path::PathBuf, Database) {
    let path = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-pages-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{error}"),
        }
    };
    let schema:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"},"rank":{"type":"integer","nullable":true},"label":{"type":"text","nullable":true},"enabled":{"type":"boolean"}},"unique":{"n":["n"]}}}})).unwrap();
    let path = path.join("database");
    let mut db = Database::create_with_backend(&path, schema, backend).unwrap();
    for n in 0..47 {
        db.atomic(&[Mutation::Insert{entity:"E".into(),row:json!({"n":n,"rank":match n%5{0=>Value::Null,1=>json!(i64::MIN),2=>json!(-1),3=>json!(0),_=>json!(i64::MAX)},"label":match n%4{0=>Value::Null,1=>json!(""),2=>json!("a\0z"),_=>json!("汉字")},"enabled":n%2==0}).as_object().unwrap().clone()}]).unwrap();
    }
    (path, db)
}
fn request(limit: usize) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"params":{"cursor":null},"blocks":{"rows":{"find":{"entity":"E","select":["n"],"order_by":["rank","label","enabled"],"limit":limit,"after":{"param":"cursor"}}}}})).unwrap()
}

#[test]
fn pages_cover_nulls_extreme_integers_text_and_duplicate_sort_keys_without_exposing_sort_columns() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, db) = setup(backend);
        let expected = db
            .read(request(1000))
            .unwrap()
            .blocks
            .remove("rows")
            .unwrap();
        assert_eq!(expected.len(), 47);
        let mut query = request(3);
        let mut result = Vec::new();
        let mut pages = 0;
        loop {
            let mut execution = db.read(query.clone()).unwrap();
            pages += 1;
            let rows = execution.blocks.remove("rows").unwrap();
            assert!(rows.len() <= 3);
            result.extend(rows);
            let Some(cursor) = execution.continuations.remove("rows") else {
                break;
            };
            assert_eq!(cursor.values.len(), 3);
            query
                .params
                .insert("cursor".into(), serde_json::to_value(cursor).unwrap());
            assert!(pages < 20);
        }
        assert_eq!(result, expected);
        assert_eq!(pages, 16);
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(db.read(query).unwrap().blocks["rows"], expected[45..]);
        drop(db);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[test]
fn a_cursor_is_a_logical_position_even_after_its_boundary_row_is_deleted() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let mut query = request(3);
        query.blocks.get_mut("rows").unwrap().find.order_by = vec!["n".into()];
        let first = db.read(query.clone()).unwrap();
        let cursor = first.continuations["rows"].clone();
        assert_eq!(cursor.values, vec![json!(2)]);
        db.atomic(&[Mutation::Delete {
            entity: "E".into(),
            reference: cursor.reference,
        }])
        .unwrap();
        query
            .params
            .insert("cursor".into(), serde_json::to_value(cursor).unwrap());
        assert_eq!(
            db.read(query).unwrap().blocks["rows"],
            vec![json!({"n":3}), json!({"n":4}), json!({"n":5})]
        );
        drop(db);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[test]
fn malformed_cursor_is_rejected_before_writes_and_returning_preserves_continuation() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        for cursor in [
            json!({"values":[1],"reference":3}),
            json!({"values":[1,"a",true],"reference":0}),
            json!({"values":["wrong","a",true],"reference":3}),
            json!({"values":[1,"a",true],"reference":3,"unknown":1}),
        ] {
            let mut query = request(2);
            query.params.insert("cursor".into(), cursor);
            let revision = db.revision();
            let request = flashdb_engine::model::AtomicRequest {
                mutations: vec![Mutation::AdjustOne {
                    entity: "E".into(),
                    predicates: std::collections::BTreeMap::from([("n".into(), json!(1))]),
                    field: "rank".into(),
                    delta: 1,
                    after_at_least: None,
                }],
                on_condition_miss: None,
                returning: Some(query),
            };
            assert_eq!(
                db.execute_atomic(&request).unwrap_err().kind(),
                std::io::ErrorKind::InvalidInput
            );
            assert_eq!(db.revision(), revision);
        }
        let atomic:flashdb_engine::model::AtomicRequest=serde_json::from_value(json!({"mutations":[{"op":"adjust_one","entity":"E","where":{"n":1},"field":"rank","delta":1}],"returning":request(2)})).unwrap();
        let result = db.execute_atomic(&atomic).unwrap();
        assert!(matches!(result.main, AtomicOutcome::Committed { .. }));
        assert_eq!(result.returned.as_ref().unwrap()["rows"].len(), 2);
        assert!(result.continuations.as_ref().unwrap().contains_key("rows"));
        drop(db);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

#[test]
fn continuation_metadata_shares_the_batch_encoded_budget_and_is_dropped_with_omitted_rows() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let wide = "\\".repeat(30_000);
        let mutations: Vec<_> = [(0, wide.as_str()), (1, "~")]
            .into_iter()
            .map(|(n, label)| Mutation::ReplaceOne {
                entity: "E".into(),
                predicates: std::collections::BTreeMap::from([("n".into(), json!(n))]),
                row: json!({"n":n,"rank":999,"label":label,"enabled":true})
                    .as_object()
                    .unwrap()
                    .clone(),
            })
            .collect();
        db.atomic(&mutations).unwrap();
        let mut query = request(1);
        let mut block = query.blocks.remove("rows").unwrap();
        block.find.order_by = vec!["label".into()];
        block.find.predicates.insert(
            "rank".into(),
            serde_json::from_value(json!({"value":999})).unwrap(),
        );
        for n in 0..32 {
            query.blocks.insert(format!("rows_{n}"), block.clone());
        }
        let request = flashdb_engine::model::AtomicRequest {
            mutations: vec![Mutation::AdjustOne {
                entity: "E".into(),
                predicates: std::collections::BTreeMap::from([("n".into(), json!(0))]),
                field: "rank".into(),
                delta: 0,
                after_at_least: None,
            }],
            on_condition_miss: None,
            returning: Some(query),
        };
        let result = db.execute_batch(&vec![request; 10]).unwrap();
        assert!(result
            .requests
            .iter()
            .all(|result| matches!(result.main, AtomicOutcome::Unchanged { .. })));
        assert!(result.requests[0].continuations.is_some());
        let omitted: Vec<_> = result
            .requests
            .iter()
            .filter(|result| result.read_error.is_some())
            .collect();
        assert!(!omitted.is_empty());
        for result in omitted {
            assert!(result.returned.is_none() && result.continuations.is_none());
            assert!(result
                .read_error
                .as_ref()
                .unwrap()
                .message
                .contains("16 MiB"));
        }
        drop(db);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
