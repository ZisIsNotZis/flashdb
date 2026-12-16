//! #1809: a program-internal `read_many` must be served by the same access path
//! a read block would use.
//!
//! Before this, `read_many` went through `ReadPlan::execute`, whose candidate
//! hook is the empty closure, so it always scanned -- even on an instance whose
//! read blocks were already served from a learned layout. That is a defect in the
//! request *shape*, not an extension: a caller who expresses the same question as
//! `read_many` lost everything an earlier read block had taught.
//!
//! The observable is the physical counter, because `AtomicExecution` carries no
//! per-block work (there is no `work` field for a program). The test therefore
//! sends the same program twice: once alone, once with a `returning` block, and
//! checks (a) the program-only call increments a learned-path counter on its own,
//! and (b) the rows are exactly the ones arithmetic gives.
use flashdb_engine::model::{Database, Mutation, Schema};
use flashdb_engine::program::AtomicInput;
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const ROWS: i64 = 400;

fn setup(backend: StorageBackend) -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-proglearn-{}-{}",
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
        },"unique":{"order_no":["order_no"]}},
        "Counter":{"fields":{"name":{"type":"text"},"n":{"type":"integer"}},
                   "unique":{"by_name":["name"]}}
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
                "status": if n % 3 == 0 { "cancelled" } else { "paid" }
            })
            .as_object()
            .unwrap()
            .clone(),
        });
    }
    db.atomic(&ops).unwrap();
    (root, db)
}

fn read_block(db: &Database, customer: &str) -> String {
    let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Order",
        "where":{"customer_id":{"value":customer}},
        "select":["order_no"],"order_by":["order_no"],"limit":1000
    }}}}))
    .unwrap();
    db.read(request).unwrap().work["q"].access_path.to_string()
}

/// The program under test: one `read_many` on a warmed predicate, optionally
/// with a `returning` block for the same question.
fn program(customer: &str, with_returning: bool) -> AtomicInput {
    let mut program: flashdb_engine::program::AtomicProgram = serde_json::from_value(json!({
        "params": {"c": customer},
        "steps": [{"op":"read_many","entity":"Order",
                   "where":{"customer_id":{"param":"c"}},
                   "select":["order_no"],"order_by":["order_no"],
                   "max_rows":1000,"bind":"rows"}]
    }))
    .unwrap();
    if with_returning {
        program.returning = Some(
            serde_json::from_value(json!({"rows":{"find":{
                "entity":"Order","where":{"customer_id":{"param":"c"}},
                "select":["order_no"],"order_by":["order_no"],"limit":1000
            }}}))
            .unwrap(),
        );
    }
    AtomicInput::Program(program)
}

fn learned_reads(db: &Database) -> u64 {
    let stats = db.physical_stats().expect("btree backend exposes physical stats");
    stats.covering_reads + stats.secondary_reads + stats.ordered_reads
}

/// The gate. Warm on a read block until the layout is serving, then run the
/// program-only form and require that it took a learned path too.
#[test]
fn a_program_read_many_is_served_by_the_learned_layout() {
    let (root, mut db) = setup(StorageBackend::Btree);
    let mut last = String::new();
    for _ in 0..8 {
        last = read_block(&db, "C000");
    }
    assert!(
        last.starts_with("learned"),
        "fixture must learn the equality shape first, got {last}"
    );
    let before = learned_reads(&db);

    // Program-internal read alone. Nothing else in this request can consult the
    // layout, so a counter increase here is the program read's own choice.
    db.execute_input(&program("C000", false)).unwrap();
    let after = learned_reads(&db);
    assert!(
        after > before,
        "a program-internal read_many must use the layout a read block just \
         learned; counters did not move ({before} -> {after})"
    );

    // And the rows are the rows, byte for byte, against arithmetic.
    let out = db.execute_input(&program("C000", true)).unwrap();
    let rows = out.returned.unwrap().remove("rows").unwrap();
    let expected: Vec<Value> = (0..ROWS)
        .filter(|n| n % 50 == 0)
        .map(|n| json!(format!("O{n:05}")))
        .collect();
    let got: Vec<Value> = rows.iter().map(|row| row["order_no"].clone()).collect();
    assert_eq!(got, expected, "the program read returns exactly the matching rows");

    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

/// The other direction: with learning off, the program read must not start
/// paying for a path it cannot get. Counters stay at zero and the rows are
/// unchanged, so the change did not move work into the unlearned case.
#[test]
fn with_learning_off_the_program_read_is_unchanged() {
    let (root, mut db) = setup(StorageBackend::Btree);
    db.configure_adaptation(false, 8 * 1024 * 1024);
    for _ in 0..8 {
        assert_eq!(read_block(&db, "C000"), "scan");
    }
    assert_eq!(learned_reads(&db), 0, "learning is off: no learned read may happen");
    db.execute_input(&program("C000", false)).unwrap();
    assert_eq!(
        learned_reads(&db),
        0,
        "a request shape change must not invent a learned path while learning is off"
    );

    let out = db.execute_input(&program("C000", true)).unwrap();
    let rows = out.returned.unwrap().remove("rows").unwrap();
    assert_eq!(rows.len(), (ROWS / 50) as usize, "same rows with learning off");
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

/// Ambiguity must still be an error, and must not become "take the first row":
/// the narrowed candidate set re-tests every row it is handed, and a second
/// match is still refused. `customer_id` is not unique, so C001 has eight rows.
#[test]
fn a_one_row_selector_still_refuses_an_ambiguous_predicate() {
    let (root, mut db) = setup(StorageBackend::Btree);
    for _ in 0..8 {
        read_block(&db, "C001");
    }
    let one: AtomicInput = serde_json::from_value(json!({
        "params": {"c": "C001"},
        "steps": [{"op":"read_one","entity":"Order",
                   "where":{"customer_id":{"param":"c"}},
                   "select":["order_no"],"bind":"one"}]
    }))
    .unwrap();
    let error = db.execute_input(&one).unwrap_err();
    assert!(
        error.to_string().contains("ambiguous"),
        "two matching rows must stay an error, got {error}"
    );
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

/// The safety gate this change depends on, and the shape that can fail if it is
/// removed: a candidate set is computed from STORED rows, and a row inserted
/// earlier in the same request is not stored yet. `read_many` therefore must not
/// take a candidate set for an entity carrying a staged overlay -- it has to fall
/// back to the overlay-aware scan.
///
/// `returning` block, which would be a different read through a different path.
///
/// The count is published by the program itself: `for_each` over the rows the
/// read bound, incremented into `total`, written into a `Counter` row. A later
/// request reads that row back, so the number asserted is the read's own output.
#[test]
fn a_program_read_counts_what_it_just_staged() {
    let (root, mut db) = setup(StorageBackend::Btree);
    for _ in 0..8 {
        read_block(&db, "C000");
    }
    assert!(learned_reads(&db) > 0, "fixture must have learned something");
    let index_before = learned_reads(&db);

    let staged: AtomicInput = serde_json::from_value(json!({
        "params": {"c": "C000"},
        "steps": [
            {"op":"set","name":"total","value":{"value":0}},
            {"op":"insert","entity":"Order","row":{
                "order_no":{"value":"O99999"},
                "customer_id":{"param":"c"},
                "status":{"value":"paid"}}},
            {"op":"read_many","entity":"Order",
             "where":{"customer_id":{"param":"c"}},
             "select":["order_no"],"order_by":["order_no"],
             "max_rows":1000,"bind":"rows"},
            {"op":"for_each","source":{"var":"rows"},"steps":[
                {"op":"set","name":"total",
                 "value":{"add":[{"var":"total"},{"value":1}]}}]},
            {"op":"insert","entity":"Counter","row":{
                "name":{"value":"staged"},"n":{"var":"total"}}}
        ]
    }))
    .unwrap();
    db.execute_input(&staged).unwrap();

    // The program's own count. 8 seeded C000 rows + the row it just inserted.
    // With the overlay gate removed this is 8 and a row the program inserted is
    // silently missing from its own read.
    let counted: AtomicInput = serde_json::from_value(json!({
        "params": {},
        "steps": [{"op":"read_one","entity":"Counter",
                   "where":{"name":{"value":"staged"}},
                   "select":["n"],"bind":"row"}],
        "returning": {"row": {"find": {
            "entity":"Counter","where":{"name":{"value":"staged"}},
            "select":["n"],"order_by":["n"],"limit":1}}}
    }))
    .unwrap();
    let out = db.execute_input(&counted).unwrap();
    let row = out.returned.unwrap().remove("row").unwrap();
    assert_eq!(
        row[0]["n"], json!(9),
        "the read must count the row this program staged, got {row:?}"
    );

    // And the other direction: a read with no staged overlay is still allowed to
    // take a learned candidate set -- a fix that simply never uses one fails here.
    let plain: AtomicInput = serde_json::from_value(json!({
        "params": {"c": "C000"},
        "steps": [{"op":"read_many","entity":"Order",
                   "where":{"customer_id":{"param":"c"}},
                   "select":["order_no"],"order_by":["order_no"],
                   "max_rows":1000,"bind":"rows"}]
    }))
    .unwrap();
    db.execute_input(&plain).unwrap();
    assert!(
        learned_reads(&db) > index_before,
        "a read with no overlay must still be allowed to use a learned candidate set"
    );

    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
