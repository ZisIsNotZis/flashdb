//! #1433: a range bound of a different kind must never widen the result.
//!
//! The schema-bearing path refuses a mistyped bound before reading a row. The
//! schema-less path (`ReadPlan`, used by `flashdb-query` and by
//! `Engine::open_discover` callers) cannot type-check a field, so it has to make
//! the *comparison* honest instead.
//!
//! The failure this guards: `Query.rs`'s comparison type derives `Ord` over
//! `Null < Bool < Integer < Text`, so `created_at < "zzz"` ordered every integer
//! row below every text and returned the whole table, and `status > 0` did the
//! same from the other side. A filter silently became "no filter" -- a
//! plausible-looking success, which is the same family as #1390 but wider:
//! under-inclusive became unbounded-inclusive.
//!
//! `Range::matches` promises, in its own doc comment, that "a bound of a
//! different kind never matches" and that "neither can widen the result set".
//! These tests hold that sentence, and hold that sorting still uses the
//! documented cross-kind order (null, then bool/integer/text) -- the fix must
//! not change `order_by`.
use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::query::{ReadPlan, ReadRequest};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const ROWS: i64 = 12;

fn engine() -> (std::path::PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-rangekind-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();
    let statuses = ["shipped", "delivered", "paid", "refunded", "cancelled"];
    let ops: Vec<Op> = (0..ROWS as usize)
        .map(|n| Op::PutDoc {
            entity: b"Order".to_vec(),
            handle: n as u64 + 1,
            doc: serde_json::to_vec(&json!({
                "order_no": format!("O{n:03}"),
                "created_at": 1_760_000_000i64 + 7 * n as i64,
                "status": statuses[n % 5],
            }))
            .unwrap(),
        })
        .collect();
    e.commit_block(b"fixture", &ops).unwrap();
    (dir, e)
}

fn request(where_clause: Value, order_by: Value) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Order",
        "where":where_clause,
        "select":["order_no"],
        "order_by":order_by,
        "limit":100
    }}}}))
    .unwrap()
}

fn column(e: &Engine, where_clause: Value, field: &str, order_by: Value) -> Vec<String> {
    let mut request = request(where_clause, order_by);
    request.blocks.get_mut("q").unwrap().find.select = vec![field.to_string()];
    ReadPlan::prepare(request)
        .unwrap()
        .execute(e)
        .unwrap()
        .blocks
        .remove("q")
        .unwrap()
        .iter()
        .map(|row| row[field].as_str().unwrap().to_string())
        .collect()
}

fn order_nos(e: &Engine, where_clause: Value, order_by: Value) -> Vec<String> {
    column(e, where_clause, "order_no", order_by)
}

/// The bug in one assertion: a text bound on an integer field returned all
/// twelve rows. It must return none -- a bound of another kind cannot be
/// satisfied by any row.
#[test]
fn a_text_bound_on_an_integer_field_selects_no_rows() {
    let (dir, e) = engine();

    let all = order_nos(&e, json!({}), json!(["created_at"]));
    assert_eq!(all.len(), ROWS as usize, "fixture sanity: the table is non-empty");

    let widened = order_nos(&e, json!({"created_at":{"lt":"zzz"}}), json!(["created_at"]));
    assert!(
        widened.is_empty(),
        "a text bound on an integer field must match nothing, got {} of {} rows",
        widened.len(),
        ROWS
    );

    // The mirror case, so the fix is not one-sided: `>` was already empty here,
    // but `text field > integer bound` returned everything.
    let mirrored = order_nos(&e, json!({"status":{"gt":0}}), json!(["status"]));
    assert!(
        mirrored.is_empty(),
        "an integer bound on a text field must match nothing, got {} of {} rows",
        mirrored.len(),
        ROWS
    );

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The honest controls must be untouched: a same-kind range still filters, so
/// the fix cannot be "always return nothing".
#[test]
fn same_kind_ranges_still_select_their_window() {
    let (dir, e) = engine();

    let recent = order_nos(
        &e,
        json!({"created_at":{"gte":1_760_000_000i64 + 7 * 8}}),
        json!(["created_at"]),
    );
    assert_eq!(recent, vec!["O008", "O009", "O010", "O011"]);

    let paid = order_nos(&e, json!({"status":{"gte":"paid"}}), json!(["status"]));
    assert_eq!(paid.len(), 7, "five literals cycle; >= 'paid' is not all of them");
    assert!(paid.len() < ROWS as usize);

    // A crossed-kind bound composed with an honest one must not resurrect rows:
    // the conjunction is empty, not "the honest half only".
    let composed = order_nos(
        &e,
        json!({"created_at":{"gte":1_760_000_000i64},"status":{"gt":0}}),
        json!(["created_at"]),
    );
    assert!(composed.is_empty(), "a never-matching conjunct empties the set");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Sorting must keep the documented cross-kind order. The fix belongs to
/// predicate evaluation only; `order_by` is a separate promise ("null first,
/// then bool/integer/text"), and this test exists so a later edit cannot quietly
/// change both at once.
///
/// #1441: the previous version sorted a column whose values were all text, so it
/// never crossed a single kind boundary -- the name claimed a property the
/// fixture could not exercise. This one writes genuinely mixed kinds into one
/// field (the schema-less `PutDoc` path accepts that), so a regression in
/// `Atom`'s derived order actually shows up.
#[test]
fn ordering_keeps_the_documented_cross_kind_order() {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-crosstype-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();
    let values = [
        json!("zebra"),
        json!(5),
        json!(null),
        json!(false),
        json!("apple"),
        json!(-3),
        json!(true),
    ];
    let ops: Vec<Op> = values
        .iter()
        .enumerate()
        .map(|(n, value)| Op::PutDoc {
            entity: b"Mixed".to_vec(),
            handle: n as u64 + 1,
            doc: serde_json::to_vec(&json!({
                "label": format!("r{n}"),
                "v": value,
            }))
            .unwrap(),
        })
        .collect();
    e.commit_block(b"mixed", &ops).unwrap();

    let mixed: flashdb_engine::query::ReadRequest =
        serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
            "entity":"Mixed","where":{},"select":["v"],"order_by":["v"],"limit":100
        }}}}))
        .unwrap();
    let rows = ReadPlan::prepare(mixed).unwrap().execute(&e).unwrap();
    let order: Vec<Value> = rows.blocks["q"].iter().map(|row| row["v"].clone()).collect();

    assert_eq!(
        order,
        vec![
            Value::Null,
            Value::Bool(false),
            Value::Bool(true),
            Value::from(-3),
            Value::from(5),
            Value::from("apple"),
            Value::from("zebra"),
        ],
        "null first, then bool, integer, text -- and this fixture really crosses all three"
    );

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}
