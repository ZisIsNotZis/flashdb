//! #1858: the measurement switch that separates "learning did not pay" from
//! "learning never got reused".
//!
//! `configure_learning_use(false)` must stop a ready representation from
//! *serving* while leaving observation and building alone. Without a test, a
//! switch that silently does nothing would make the arm that is supposed to
//! pay-for-nothing look identical to the one that serves -- and the whole
//! three-arm comparison in `.scratch/1858/` would rest on a no-op.
//!
//! The observable is the same one the slice uses: `indexed_reads` must not move
//! once serving is off, and `rows_examined` must rise back to a scan. The
//! reverse direction is asserted too, so "never serve anything" is red as well.
use flashdb_engine::model::{Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const ROWS: i64 = 600;

fn setup() -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-learnuse-{}-{}",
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
            "status":{"type":"text"}
        },"unique":{"order_no":["order_no"]}}
    }}))
    .unwrap();
    let mut db = Database::create_with_backend(root.join("database"), schema, StorageBackend::Btree)
        .unwrap();
    let mut ops = Vec::new();
    for n in 0..ROWS {
        ops.push(Mutation::Insert {
            entity: "Order".into(),
            row: json!({
                "order_no": format!("O{n:05}"),
                // 20 customers, 30 rows each: a selective predicate whose answer
                // fits well inside the contract's max_rows.
                "customer_id": format!("C{:03}", n % 20),
                "status": "paid"
            })
            .as_object()
            .unwrap()
            .clone(),
        });
    }
    db.atomic(&ops).unwrap();
    (root, db)
}

fn read(db: &Database, customer: &str) -> flashdb_engine::query::ReadExecution {
    let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Order",
        "where":{"customer_id":{"value":customer}},
        "select":["order_no"],"order_by":["order_no"],"limit":1000
    }}}}))
    .unwrap();
    db.read(request).unwrap()
}

fn counters(db: &Database) -> (u64, u64) {
    let physical = db.physical_stats().expect("btree backend reports physical stats");
    let adaptation = db.adaptation_stats();
    (physical.rows_examined, adaptation.indexed_reads)
}

/// Warm one predicate until the RAM layer answers from a representation, then
/// check that both directions of the switch are observable.
#[test]
fn serving_can_be_turned_off_without_turning_learning_off() {
    let (_root, db) = setup();
    let mut path = String::new();
    for _ in 0..6 {
        path = read(&db, "C007").work["q"].access_path.to_string();
    }
    assert_eq!(
        path, "learned_secondary",
        "the fixture must actually teach the layer before the switch means anything"
    );
    assert!(
        db.adaptation_stats().representations > 0,
        "a representation must be ready, or there is nothing to stop serving"
    );

    // Serving on: a hit that examines only the answer's rows.
    let (examined_before, indexed_before) = counters(&db);
    let warm = read(&db, "C007");
    let (examined_after_hit, indexed_after_hit) = counters(&db);
    assert_eq!(warm.work["q"].access_path, "learned_secondary");
    assert!(
        indexed_after_hit > indexed_before,
        "a served read must increment indexed_reads"
    );

    // Serving off: same predicate, same ready representation, no hit.
    db.configure_learning_use(false);
    let cold = read(&db, "C007");
    let (examined_after_miss, indexed_after_miss) = counters(&db);
    assert_eq!(
        cold.work["q"].access_path, "scan",
        "with serving off the ladder must fall through to a scan"
    );
    assert_eq!(
        indexed_after_miss, indexed_after_hit,
        "with serving off indexed_reads must not move"
    );
    assert!(
        examined_after_miss - examined_after_hit > examined_after_hit - examined_before,
        "a scan must examine materially more rows than a served read"
    );
    // The rows are the same either way: this switch changes cost, not answers.
    let served = read(&db, "C007").work["q"].rows_returned;
    db.configure_learning_use(true);
    let again = read(&db, "C007");
    // Which learned layer answers depends on what got built while serving was
    // off -- a disk layout is built from the same observations, and it is
    // consulted before the RAM representation. Asserting `learned_secondary`
    // here failed with `learned_covering`, which is the correct answer to a
    // narrower question than this test asks. What this test must show is that
    // turning serving back on still finds *a* learned path, i.e. that the
    // switch stopped serving without discarding what was learned.
    assert!(
        again.work["q"].access_path.starts_with("learned"),
        "turning serving back on must reach a learned path, got {}",
        again.work["q"].access_path
    );
    assert_eq!(served, again.work["q"].rows_returned);
    assert!(db.physical_stats().unwrap().rows_examined > 0);
}
