use flashdb_engine::model::{Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn setup() -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-ordered-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{error}"),
        }
    };
    let schema:Schema=serde_json::from_value(json!({"version":1,"entities":{
        "Parent":{"fields":{"g":{"type":"integer"}}},
        "E":{"fields":{"n":{"type":"integer"},"g":{"type":"integer"},"rank":{"type":"integer","nullable":true},"label":{"type":"text"},"cold":{"type":"text"}},"unique":{"n":["n"]}}
    }})).unwrap();
    let db = Database::create_with_backend(root.join("database"), schema, StorageBackend::Btree)
        .unwrap();
    (root, db)
}
fn insert(db: &mut Database, n: i64, g: i64, rank: Value, label: &str) -> u64 {
    let result = db
        .atomic(&[Mutation::Insert {
            entity: "E".into(),
            row: json!({"n":n,"g":g,"rank":rank,"label":label,"cold":"x".repeat(512)})
                .as_object()
                .unwrap()
                .clone(),
        }])
        .unwrap();
    let flashdb_engine::model::AtomicOutcome::Committed { inserted, .. } = result else {
        panic!()
    };
    inserted[0]
}
fn query() -> ReadRequest {
    serde_json::from_value(json!({"version":1,"params":{"cursor":null},"blocks":{"q":{"find":{"entity":"E","select":["n"],"order_by":["rank","label"],"limit":7,"after":{"param":"cursor"}}}}})).unwrap()
}
fn train(db: &Database, query: &ReadRequest) {
    for _ in 0..40 {
        db.read(query.clone()).unwrap();
        if db.physical_stats().unwrap().ready > 0 {
            return;
        }
    }
    panic!("bounded build did not finish");
}

#[test]
fn broad_ordered_projection_serves_bounded_pages_with_exact_null_text_and_identity_order() {
    let (root, mut db) = setup();
    for n in 0..320 {
        insert(
            &mut db,
            n,
            n % 4,
            if n % 9 == 0 {
                Value::Null
            } else {
                json!(n % 17 - 8)
            },
            match n % 4 {
                0 => "",
                1 => "a\0z",
                2 => "a",
                _ => "汉字",
            },
        );
    }
    db.configure_adaptation(false, 0);
    let query = query();
    let expected = db.read(query.clone()).unwrap().blocks;
    assert_eq!(db.read(query.clone()).unwrap().work["q"].rows_examined, 320);
    db.configure_disk_adaptation(true);
    train(&db, &query);
    let result = db.read(query.clone()).unwrap();
    assert_eq!(result.blocks, expected);
    assert_eq!(result.work["q"].access_path, "learned_covering");
    assert!(result.work["q"].rows_examined <= 8);
    assert!(db.physical_stats().unwrap().ordered_reads > 0);
    let mut next = query.clone();
    next.params.insert(
        "cursor".into(),
        serde_json::to_value(result.continuations["q"].clone()).unwrap(),
    );
    let learned = db.read(next.clone()).unwrap();
    assert!(learned.work["q"].rows_examined <= 8);
    db.configure_disk_adaptation(false);
    let ordinary = db.read(next.clone()).unwrap();
    assert_eq!(learned.blocks, ordinary.blocks);
    assert_eq!(learned.continuations, ordinary.continuations);
    drop(db);
    let db = Database::open(root.join("database")).unwrap();
    let reopened = db.read(next).unwrap();
    assert_eq!(reopened.blocks, ordinary.blocks);
    assert!(reopened.work["q"].rows_examined <= 8);
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn ordinary_identity_order_is_bounded_with_learning_off_including_after_a_deleted_boundary() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup();
        drop(db);
        let path = root.join("identity");
        let schema: Schema = serde_json::from_value(
            json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"}}}}}),
        )
        .unwrap();
        let mut db = Database::create_with_backend(&path, schema, backend).unwrap();
        for n in 0..100 {
            db.atomic(&[Mutation::Insert {
                entity: "E".into(),
                row: json!({"n":n}).as_object().unwrap().clone(),
            }])
            .unwrap();
        }
        db.configure_adaptation(false, 0);
        let mut request:ReadRequest=serde_json::from_value(json!({"version":1,"params":{"cursor":null},"blocks":{"q":{"find":{"entity":"E","select":["n"],"order_by":["_ref"],"limit":3,"after":{"param":"cursor"}}}}})).unwrap();
        let first = db.read(request.clone()).unwrap();
        assert_eq!(first.work["q"].access_path, "primary_ordered");
        assert_eq!(first.work["q"].rows_examined, 4);
        let cursor = first.continuations["q"].clone();
        db.atomic(&[Mutation::Delete {
            entity: "E".into(),
            reference: cursor.reference,
        }])
        .unwrap();
        request
            .params
            .insert("cursor".into(), serde_json::to_value(cursor).unwrap());
        let next = db.read(request).unwrap();
        assert_eq!(
            next.blocks["q"],
            vec![json!({"n":3}), json!({"n":4}), json!({"n":5})]
        );
        assert_eq!(next.work["q"].rows_examined, 4);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn ordered_union_of_associated_keys_keeps_the_global_top_and_maintains_sort_key_mutations() {
    let (root, mut db) = setup();
    for g in [1, 2, 1] {
        db.atomic(&[Mutation::Insert {
            entity: "Parent".into(),
            row: json!({"g":g}).as_object().unwrap().clone(),
        }])
        .unwrap();
    }
    let mut references = Vec::new();
    for n in 0..512 {
        references.push(insert(&mut db, n, n % 4, json!(512 - n), "same"));
    }
    db.configure_adaptation(false, 0);
    let query:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{
        "parents":{"find":{"entity":"Parent","select":["g"],"order_by":["g"],"limit":10}},
        "q":{"needs":["parents"],"find":{"entity":"E","join":{"from":"parents","on":{"g":"g"}},"select":["n"],"order_by":["rank","label"],"limit":7}}
    }})).unwrap();
    let ordinary = db.read(query.clone()).unwrap().blocks;
    db.configure_disk_adaptation(true);
    train(&db, &query);
    let learned = db.read(query.clone()).unwrap();
    assert_eq!(learned.blocks, ordinary);
    assert!(learned.work["q"].rows_examined <= 8);
    db.atomic(&[
        Mutation::Adjust {
            entity: "E".into(),
            reference: references[1],
            field: "rank".into(),
            delta: -1000,
            after_at_least: None,
        },
        Mutation::Delete {
            entity: "E".into(),
            reference: references[509],
        },
    ])
    .unwrap();
    insert(&mut db, 900, 2, json!(-900), "new");
    let learned = db.read(query.clone()).unwrap();
    assert!(learned.work["q"].rows_examined <= 8);
    db.configure_disk_adaptation(false);
    let ordinary = db.read(query.clone()).unwrap();
    assert_eq!(learned.blocks, ordinary.blocks);
    assert_eq!(learned.continuations, ordinary.continuations);
    drop(db);
    let db = Database::open(root.join("database")).unwrap();
    assert_eq!(db.read(query).unwrap().blocks, ordinary.blocks);
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn four_wide_legal_layout_registries_reopen_at_the_same_writer_reader_budget() {
    let (root, db) = setup();
    drop(db);
    let names: Vec<_> = (0..128)
        .map(|n| format!("f{n:03}_{}", "x".repeat(100)))
        .collect();
    let fields: serde_json::Map<_, _> = names
        .iter()
        .map(|name| (name.clone(), json!({"type":"integer"})))
        .collect();
    let schema: Schema =
        serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":fields}}})).unwrap();
    let path = root.join("wide");
    let mut db = Database::create_with_backend(&path, schema, StorageBackend::Btree).unwrap();
    for n in 0..256 {
        let row = names
            .iter()
            .enumerate()
            .map(|(position, name)| (name.clone(), json!(if position < 4 { 0 } else { n })))
            .collect();
        db.atomic(&[Mutation::Insert {
            entity: "E".into(),
            row,
        }])
        .unwrap();
    }
    db.configure_adaptation(false, 0);
    db.configure_disk_adaptation(true);
    let mut queries = Vec::new();
    for field in &names[..4] {
        let query:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
            "entity":"E","where":{field:{"value":0}},"select":&names[..64],"order_by":&names[64..],"limit":1
        }}}})).unwrap();
        let count = queries.len() + 1;
        for _ in 0..40 {
            db.read(query.clone()).unwrap();
            if db.physical_stats().unwrap().ready == count {
                break;
            }
        }
        assert_eq!(db.physical_stats().unwrap().ready, count);
        queries.push(query);
    }
    let expected: Vec<_> = queries
        .iter()
        .map(|query| db.read(query.clone()).unwrap().blocks)
        .collect();
    drop(db);
    let db = Database::open(&path).unwrap();
    assert_eq!(db.physical_stats().unwrap().ready, 4);
    for (query, expected) in queries.into_iter().zip(expected) {
        let result = db.read(query).unwrap();
        assert_eq!(result.blocks, expected);
        assert!(result.work["q"].rows_examined <= 2);
    }
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
