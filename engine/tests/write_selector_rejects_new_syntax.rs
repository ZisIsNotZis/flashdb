//! #1441 write side: the new predicate syntax does not apply to mutation
//! selectors, and that must be an error, not a silent no-op.
//!
//! A read predicate and a mutation selector are different types on purpose:
//! a selector names ONE row (`validate_mutations` refuses an ambiguous match),
//! while `ne`/`in` are filters over many. So `{"ne": ...}` in a selector is a
//! misuse of freshly-learned syntax, which is exactly the kind of thing an
//! author will try right after reading the read docs.
//!
//! What must not happen is that it silently matches nothing. A delete that
//! deletes nothing and a delete whose selector was never understood look
//! identical to the caller -- the same "plausible-looking wrong answer" family
//! as #1433 and #1390.
use flashdb_engine::model::{Database, Mutation, Schema};
use flashdb_engine::storage::StorageBackend;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn setup(backend: StorageBackend) -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-writesel-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{error}"),
        }
    };
    let schema: Schema = serde_json::from_value(json!({"version":1,"entities":{
        "Order":{"fields":{
            "order_no":{"type":"text"},
            "status":{"type":"text"},
            "total_cents":{"type":"integer"}
        },"unique":{"order_no":["order_no"]}}
    }}))
    .unwrap();
    let mut db = Database::create_with_backend(root.join("database"), schema, backend).unwrap();
    let mut ops = Vec::new();
    for n in 0..20 {
        ops.push(Mutation::Insert {
            entity: "Order".into(),
            row: json!({
                "order_no": format!("O{n:03}"),
                "status": if n % 2 == 0 { "paid" } else { "cancelled" },
                "total_cents": 1000 + n
            })
            .as_object()
            .unwrap()
            .clone(),
        });
    }
    db.atomic(&ops).unwrap();
    (root, db)
}

fn selector(field: &str, value: serde_json::Value) -> Mutation {
    Mutation::DeleteOne {
        entity: "Order".into(),
        predicates: BTreeMap::from([(field.to_string(), value)]),
    }
}

/// A selector carrying an object where a scalar belongs is refused. It must not
/// be accepted as "matches nothing".
#[test]
fn a_selector_with_predicate_object_syntax_is_refused() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, mut db) = setup(backend);

        for (label, value) in [
            ("ne", json!({"ne": "cancelled"})),
            ("in", json!({"in": ["paid", "cancelled"]})),
            ("param", json!({"param": "whoever"})),
            ("literal", json!({"value": "O000"})),
        ] {
            let attempt = db.atomic(&[selector("status", value)]);
            let error = attempt.err().unwrap_or_else(|| {
                panic!("a selector shaped like a read predicate ({label}) was accepted")
            });
            let text = error.to_string();
            assert!(
                text.contains("incompatible type") || text.contains("unknown"),
                "expected a type refusal for {label}, got: {text}"
            );
        }

        // Nothing was deleted by any of the refused attempts.
        let request: flashdb_engine::query::ReadRequest =
            serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
                "entity":"Order","where":{},"select":["order_no","status"],
                "order_by":["order_no"],"limit":1000}}}}))
            .unwrap();
        assert_eq!(db.read(request).unwrap().blocks["q"].len(), 20,
                   "a refused selector must not have deleted anything");

        // The honest scalar form still works, so the refusals above are about
        // the shape and not about deleting in general.
        db.atomic(&[selector("order_no", json!("O000"))]).unwrap();
        let request: flashdb_engine::query::ReadRequest =
            serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
                "entity":"Order","where":{},"select":["order_no"],
                "order_by":["order_no"],"limit":1000}}}}))
            .unwrap();
        assert_eq!(db.read(request).unwrap().blocks["q"].len(), 19);

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
