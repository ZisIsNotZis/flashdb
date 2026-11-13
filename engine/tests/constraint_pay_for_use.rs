use flashdb_engine::model::{AtomicOutcome, Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use redb::{ReadableDatabase, TableHandle};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn root() -> std::path::PathBuf {
    loop {
        let root = std::env::temp_dir().join(format!(
            "flashdb-constraint-use-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&root) {
            Ok(()) => return root,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{error}"),
        }
    }
}
fn schema(unique: bool) -> Schema {
    let keys = if unique {
        json!({"n":["n"]})
    } else {
        json!({})
    };
    serde_json::from_value(json!({
        "version":1,
        "entities":{"E":{"fields":{"n":{"type":"integer"}},"unique":keys}}
    }))
    .unwrap()
}
fn row(n: i64) -> Mutation {
    Mutation::Insert {
        entity: "E".into(),
        row: json!({"n":n}).as_object().unwrap().clone(),
    }
}
fn query() -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","where":{"n":{"value":1}},"select":["n"],"order_by":["n"],"limit":10}}}})).unwrap()
}
fn tables(path: &std::path::Path) -> Vec<String> {
    let db = redb::Database::open(path.join("data.redb")).unwrap();
    let tx = db.begin_read().unwrap();
    let names = tx
        .list_tables()
        .unwrap()
        .map(|table| table.name().to_owned())
        .collect();
    names
}
#[test]
fn undeclared_constraints_create_neither_unique_nor_reverse_storage_during_writes_or_reopen() {
    let root = root();
    let path = root.join("database");
    let mut db =
        Database::create_with_backend(&path, schema(false), StorageBackend::Btree).unwrap();
    db.configure_adaptation(false, 0);
    assert!(matches!(
        db.atomic(&[row(1), row(1)]).unwrap(),
        AtomicOutcome::Committed { .. }
    ));
    assert_eq!(db.read(query()).unwrap().blocks["q"].len(), 2);
    drop(db);
    let names = tables(&path);
    assert!(
        !names
            .iter()
            .any(|name| name.contains("unique") || name.contains("reverse")),
        "{names:?}"
    );
    let db = Database::open(&path).unwrap();
    assert_eq!(db.read(query()).unwrap().blocks["q"].len(), 2);
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn an_empty_declared_key_is_readable_and_first_successful_use_creates_its_index_atomically() {
    let root = root();
    let path = root.join("database");
    let mut db = Database::create_with_backend(&path, schema(true), StorageBackend::Btree).unwrap();
    assert!(db.read(query()).unwrap().blocks["q"].is_empty());
    // A conflict on an initially empty key must not poison cached index state.
    assert!(matches!(
        db.atomic(&[row(1), row(1)]).unwrap(),
        AtomicOutcome::ConstraintViolation { .. }
    ));
    assert!(db.read(query()).unwrap().blocks["q"].is_empty());
    db.atomic(&[row(1)]).unwrap();
    assert_eq!(db.read(query()).unwrap().blocks["q"], vec![json!({"n":1})]);
    drop(db);
    let names = tables(&path);
    assert!(names.iter().any(|name| name == "flashdb.unique.v1"));
    assert!(!names.iter().any(|name| name.contains("reverse")));
    let db = Database::open(&path).unwrap();
    assert_eq!(db.read(query()).unwrap().blocks["q"], vec![json!({"n":1})]);
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
