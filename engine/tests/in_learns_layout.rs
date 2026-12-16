//! #1441, learning axis: the one-request form must reuse what the engine learned.
//!
//! The disjunction node buys a shorter request. That is not enough: if `in`
//! cannot learn or hit a layout, a caller who gathers the same question into one
//! request *pays more* than a caller who splits it. Measured on a warmed
//! instance before this fix: `in` examined 6000 rows for a 15-row answer, while
//! three equality calls examined 15 in total.
//!
//! A learned index is keyed by value and already took a list of keys, so an
//! `in` field is a finite key set and belongs in the pattern. A range or an
//! inequality names no bucket and must stay out -- that is the other half of
//! this guard, and it is what stops "indexable" from spreading to predicates
//! that cannot be looked up.
use flashdb_engine::model::{Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const ROWS: i64 = 400;

fn setup(backend: StorageBackend) -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-inlearn-{}-{}",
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
            "customer_id":{"type":"text"},
            "status":{"type":"text"},
            "total_cents":{"type":"integer"}
        },"unique":{"order_no":["order_no"]}}
    }}))
    .unwrap();
    let mut db = Database::create_with_backend(root.join("database"), schema, backend).unwrap();
    let mut ops = Vec::new();
    for n in 0..ROWS {
        ops.push(Mutation::Insert {
            entity: "Order".into(),
            row: json!({
                "order_no": format!("O{n:05}"),
                "customer_id": format!("C{:03}", n % 50),
                "status": if n % 3 == 0 { "cancelled" } else { "paid" },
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

fn read(db: &Database, where_clause: Value, limit: usize) -> (String, u64, Vec<Value>) {
    let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Order","where":where_clause,"select":["order_no"],
        "order_by":["order_no"],"limit":limit
    }}}}))
    .unwrap();
    let result = db.read(request).unwrap();
    let path = result.work["q"].access_path.to_string();
    let examined = result.work["q"].rows_examined;
    let rows = result.blocks["q"].clone();
    (path, examined, rows)
}

/// Warm one equality shape until the planner admits a layout, then ask the same
/// question as a single `in` request. It must use that layout, return the same
/// rows, and not scan the table.
#[test]
fn an_in_request_reuses_the_layout_learned_from_equality() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);
        let first = json!({"customer_id":{"value":"C000"}});
        let members = ["C000", "C001", "C002"];
        let grouped = json!({"customer_id":{"in":members}});

        // The honest baseline: what the three equality calls see (rows matched).
        let mut warm_path = String::new();
        for _ in 0..8 {
            let (path, _, _) = read(&db, first.clone(), 1000);
            warm_path = path;
        }
        assert!(
            warm_path.starts_with("learned"),
            "fixture must learn the equality shape, got {warm_path}"
        );

        let (equal_path, equal_examined, equal_rows) = read(&db, first.clone(), 1000);
        assert!(
            equal_path.starts_with("learned"),
            "the warmed shape is served by the layout, got {equal_path}"
        );

        let (in_path, in_examined, in_rows) = read(&db, grouped, 1000);
        assert!(
            in_path.starts_with("learned"),
            "an `in` over a finite key set must use the same layout, not fall back to a scan; got {in_path}"
        );
        assert_eq!(
            in_examined,
            equal_examined * members.len() as u64,
            "the layout is probed once per member, so its work scales with the member count"
        );
        assert!(
            in_examined < ROWS as u64,
            "the whole point: fewer rows than the table, got {in_examined} of {ROWS}"
        );

        // Row-for-row agreement with the union of the separate calls.
        let mut expected: Vec<Value> = Vec::new();
        for customer in members {
            let (_, _, rows) = read(&db, json!({"customer_id":{"value":customer}}), 1000);
            expected.extend(rows.into_iter().map(|row| row["order_no"].clone()));
        }
        expected.sort_by(|a, b| a.as_str().unwrap().cmp(b.as_str().unwrap()));
        let got: Vec<Value> = in_rows.iter().map(|row| row["order_no"].clone()).collect();
        assert_eq!(got, expected, "one request returns exactly the union");
        assert!(!got.is_empty() && got.len() < ROWS as usize, "fixture sanity");

        let _ = equal_rows;
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// The other half: a predicate that names no bucket must not become a key. A
/// range or an inequality on a warmed field has to keep scanning rather than
/// pretending the layout answers it.
#[test]
fn range_and_inequality_never_claim_the_learned_layout() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);
        let first = json!({"customer_id":{"value":"C000"}});
        for _ in 0..8 {
            read(&db, first.clone(), 1000);
        }

        let (path, examined, _) = read(&db, json!({"customer_id":{"ne":"C000"}}), 1000);
        assert!(!path.starts_with("learned"), "an inequality names no bucket, got {path}");
        assert_eq!(examined, ROWS as u64, "it must still see every row to answer");

        let (path, examined, _) = read(&db, json!({"total_cents":{"gt":1398}}), 1000);
        assert!(!path.starts_with("learned"), "a range names no bucket, got {path}");
        assert_eq!(examined, ROWS as u64);

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
