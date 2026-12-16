//! #1441: `!=` and "one of these" are one sentence each, and neither may widen.
//!
//! `!=` is the widening direction. Equality against a crossed kind answers "no"
//! for every row (`atom(a) == atom(b)` is false); inverting that comparison
//! naively answers "yes" for every row, which turns a filter into no filter --
//! #1433's failure arriving from the other side. So the kind check runs before
//! the inversion, and `status != 0` on a text field must select zero rows.
//!
//! The disjunction is shaped as one field's value set, not as clause OR clause.
//! Every member is an assertion about the same row's same value, so a member
//! that is not comparable is false for that row and cannot delete a sibling
//! member's chance. A cross-field disjunction could not make that promise on
//! the schema-less path.
//!
//! The product claim is the third test: the business question "the orders of
//! these three customers that are not cancelled" is one request, and it must
//! return exactly what the two-call form returns, row for row.
use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::query::{ReadPlan, ReadRequest};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const ROWS: usize = 24;

fn engine() -> (std::path::PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-predany-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();
    let statuses = ["shipped", "delivered", "paid", "cancelled"];
    let ops: Vec<Op> = (0..ROWS)
        .map(|n| Op::PutDoc {
            entity: b"Order".to_vec(),
            handle: n as u64 + 1,
            doc: serde_json::to_vec(&json!({
                "order_no": format!("O{n:03}"),
                "customer_id": format!("C{:02}", n % 6),
                "status": statuses[n % 4],
                "total_cents": 1000 + n as i64,
            }))
            .unwrap(),
        })
        .collect();
    e.commit_block(b"fixture", &ops).unwrap();
    (dir, e)
}

fn request(where_clause: Value) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Order",
        "where":where_clause,
        "select":["order_no"],
        "order_by":["order_no"],
        "limit":100
    }}}}))
    .unwrap()
}

fn order_nos(e: &Engine, where_clause: Value) -> Vec<String> {
    ReadPlan::prepare(request(where_clause))
        .unwrap()
        .execute(e)
        .unwrap()
        .blocks
        .remove("q")
        .unwrap()
        .iter()
        .map(|row| row["order_no"].as_str().unwrap().to_string())
        .collect()
}

/// The plain case: `!=` selects what equality does not, on the same field.
#[test]
fn not_equal_selects_the_complement_of_equality() {
    let (dir, e) = engine();

    let cancelled = order_nos(&e, json!({"status":{"value":"cancelled"}}));
    let not_cancelled = order_nos(&e, json!({"status":{"ne":"cancelled"}}));
    assert_eq!(cancelled.len(), ROWS / 4, "fixture sanity: a quarter is cancelled");
    assert_eq!(cancelled.len() + not_cancelled.len(), ROWS, "the two are a partition");
    assert!(
        cancelled.iter().all(|row| !not_cancelled.contains(row)),
        "the halves do not overlap"
    );

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The widening mirror. Without the pre-inversion kind check this returns all
/// 24 rows: every text value is `!= 0` because the cross-kind comparison is
/// false and the negation flips it true.
#[test]
fn not_equal_across_kinds_selects_no_rows() {
    let (dir, e) = engine();

    let all = order_nos(&e, json!({}));
    assert_eq!(all.len(), ROWS, "fixture sanity: the table is non-empty");

    let widened = order_nos(&e, json!({"status":{"ne":0}}));
    assert!(
        widened.is_empty(),
        "a text field != 0 names no row; got {} of {}",
        widened.len(),
        ROWS
    );

    // The mirror: an integer field != a text bound.
    let mirrored = order_nos(&e, json!({"total_cents":{"ne":"zzz"}}));
    assert!(
        mirrored.is_empty(),
        "an integer field != a text bound names no row; got {} of {}",
        mirrored.len(),
        ROWS
    );

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A disjunction over one field, and its control: the union of the separate
/// equality calls, with no row gained and none lost.
#[test]
fn any_of_selects_exactly_the_union_of_its_members() {
    let (dir, e) = engine();

    let paid = order_nos(&e, json!({"status":{"value":"paid"}}));
    let shipped = order_nos(&e, json!({"status":{"value":"shipped"}}));
    let both = order_nos(&e, json!({"status":{"in":["paid","shipped"]}}));

    let mut expected: Vec<String> = paid.iter().chain(&shipped).cloned().collect();
    expected.sort();
    assert!(!expected.is_empty(), "fixture sanity: both members match rows");
    assert_eq!(both, expected, "one request returns the union, row for row");

    // A member from another kind is false for this row and cannot delete a
    // sibling's chance: adding it must not change the answer.
    let with_junk = order_nos(&e, json!({"status":{"in":["paid","shipped",0]}}));
    assert_eq!(with_junk, both, "an incomparable member changes nothing");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A disjunction that only names incomparable members selects nothing. The
/// empty-set answer must come from the comparisons, not from an early exit.
#[test]
fn any_of_with_no_comparable_member_selects_no_rows() {
    let (dir, e) = engine();

    let none = order_nos(&e, json!({"status":{"in":[0, true]}}));
    assert!(
        none.is_empty(),
        "a text field in [0, true] names no row; got {} of {}",
        none.len(),
        ROWS
    );

    // But an honest member still works in the same list, so the empty answer
    // above is not "every disjunction is empty".
    let one = order_nos(&e, json!({"status":{"in":[0, "paid"]}}));
    assert!(!one.is_empty(), "the honest member still selects rows");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The product claim: "the orders of these three customers that are not
/// cancelled" is one request. It must agree with the two-call form row for row,
/// so the new syntax buys fewer calls, not different answers.
#[test]
fn one_request_agrees_with_two_calls() {
    let (dir, e) = engine();
    let customers = ["C00", "C01", "C02"];

    let mut expected: Vec<String> = Vec::new();
    for customer in customers {
        let rows = order_nos(
            &e,
            json!({"customer_id":{"value":customer},"status":{"ne":"cancelled"}}),
        );
        expected.extend(rows);
    }
    expected.sort();
    assert!(!expected.is_empty(), "fixture sanity: the two-call form finds rows");
    // 24 rows over 6 customers is 4 each; C00 0 cancellations, C01 2, C02 0.
    assert_eq!(expected.len(), 10, "three customers x four orders, minus two cancellations");

    let members: Vec<Value> = customers.iter().map(|c| json!(c)).collect();
    let one = order_nos(
        &e,
        json!({"customer_id":{"in":members},"status":{"ne":"cancelled"}}),
    );
    assert_eq!(one, expected, "one request equals three calls, row for row");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `in` over a field that identifies rows returns exactly the named ones, and a
/// member naming no row contributes nothing.
///
/// #1441 widened the unique-candidate gate from "exactly one value" to "a
/// finite set", so an index lookup now runs once per member. Path selection is
/// checked on a catalog instance (`.scratch/464/probe-unique-in.py`: `unique`,
/// 1 examined per real member, 0 for an absent one); this fixture is
/// schema-less and writes no unique index, so it can only hold the row set --
/// which is the part that must be right on every path.
#[test]
fn in_on_a_unique_field_uses_the_index_and_returns_only_named_rows() {
    let (dir, e) = engine();

    let names: Vec<String> = order_nos(&e, json!({}));
    let picked: Vec<String> = vec![names[2].clone(), names[5].clone()];

    let single = order_nos(&e, json!({"order_no":{"value": picked[0]}}));
    assert_eq!(single.len(), 1, "fixture sanity: order_no is unique");

    let both = order_nos(&e, json!({"order_no":{"in": picked}}));
    assert_eq!(both, picked, "one request returns exactly the named rows, in order");

    // A member naming no row contributes nothing: no widening, and no error.
    let with_absent = order_nos(
        &e,
        json!({"order_no":{"in":[picked[0].clone(), "NO-SUCH-ORDER"]}}),
    );
    assert_eq!(with_absent, vec![picked[0].clone()], "an absent member adds nothing");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A filter form may not become a lookup key or a learned pattern: it names no
/// single value. Prepare must refuse it where one value is required (`after`),
/// and the learned pattern must not claim the column.
#[test]
fn filters_are_not_accepted_where_one_value_is_required() {
    let (dir, e) = engine();

    let mut cursor = request(json!({"status":{"ne":"cancelled"}}));
    // `after` is the same untagged binding type, so this really builds an
    // inequality there rather than an object literal that would fail anyway.
    cursor.blocks.get_mut("q").unwrap().find.after =
        Some(serde_json::from_value(json!({"ne":"cancelled"})).unwrap());
    assert!(
        ReadPlan::prepare(cursor).is_err(),
        "a cursor cannot be an inequality"
    );

    let empty: ReadRequest =
        serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
            "entity":"Order","where":{"status":{"in":[]}},
            "select":["order_no"],"order_by":["order_no"],"limit":10}}}}))
        .unwrap();
    assert!(
        ReadPlan::prepare(empty).is_err(),
        "an empty member list is a building bug, not a query that matches nothing"
    );

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}
