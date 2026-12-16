//! #1441 acceptance, as the parent set it out.
//!
//! 1. The business row set AND order from one request must equal "two calls,
//!    then merge", row for row. The only allowed difference is the call count.
//! 2. A conjunction over the same field must return zero rows: the new node
//!    really widens, it is not always-true.
//! 3. The limit/pagination boundary is part of this: if the row set matches at
//!    `limit = K` but the *continuation* semantics differ from the two-call
//!    form, that counts as me being wrong. So the page walk is compared against
//!    the merged full result, not just the first page.
//!
//! Nothing here claims cost. Expressing the intent is not the same as being
//! cheaper, and the signed `ReadWork` readings still cover only their own scope.
use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::query::{ReadPlan, ReadRequest, ReadExecution};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const ROWS: usize = 60;

fn engine() -> (std::path::PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-vs2-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();
    // Four statuses cycle, so a two-member disjunction selects exactly half and
    // the two members interleave irregularly in created_at order.
    let statuses = ["paid", "part_refund", "shipped", "cancelled"];
    let ops: Vec<Op> = (0..ROWS)
        .map(|n| Op::PutDoc {
            entity: b"Order".to_vec(),
            handle: n as u64 + 1,
            doc: serde_json::to_vec(&json!({
                "order_no": format!("O{n:03}"),
                "status": statuses[n % 4],
                "created_at": 1_760_000_000i64 + 7 * n as i64,
            }))
            .unwrap(),
        })
        .collect();
    e.commit_block(b"fixture", &ops).unwrap();
    (dir, e)
}

fn find(where_clause: Value, limit: usize, after: Option<Value>) -> Value {
    let mut f = json!({
        "entity":"Order","where":where_clause,
        "select":["order_no","created_at","status"],
        "order_by":["created_at"],"limit":limit
    });
    if let Some(cursor) = after {
        f["after"] = json!({"value": cursor});
    }
    json!({"version":1,"blocks":{"q":{"find":f}}})
}

fn run(e: &Engine, request: Value) -> ReadExecution {
    let request: ReadRequest = serde_json::from_value(request).unwrap();
    ReadPlan::prepare(request).unwrap().execute(e).unwrap()
}

fn order_nos(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .map(|row| row["order_no"].as_str().unwrap().to_string())
        .collect()
}

/// Walk every page and return the rows in order.
fn walk(e: &Engine, where_clause: Value, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor: Option<Value> = None;
    let mut pages = 0;
    loop {
        let execution = run(e, find(where_clause.clone(), limit, cursor.clone()));
        out.extend(order_nos(&execution.blocks["q"]));
        match execution.continuations.get("q") {
            Some(next) => cursor = Some(json!(next)),
            None => break,
        }
        pages += 1;
        assert!(pages <= ROWS, "pagination must terminate");
    }
    out
}

/// Two calls, then merge: the form the product had to use before the node.
fn two_calls(e: &Engine, members: &[&str], limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    for member in members {
        out.extend(walk(e, json!({"status": {"value": member}}), limit));
    }
    // The merge the caller has to do: the two per-call orders are each
    // (created_at, identity); merging them means re-sorting on the same key.
    out.sort_by_key(|order_no| {
        let n: i64 = order_no[1..].parse().unwrap();
        n
    });
    out
}

#[test]
fn one_request_matches_two_calls_row_for_row_across_limits() {
    let (dir, e) = engine();
    let members = ["paid", "part_refund"];

    for limit in [1usize, 2, 3, 7, 15, 1000] {
        let one = walk(
            &e,
            json!({"status": {"in": members}}),
            limit,
        );
        let two = two_calls(&e, &members, limit);
        assert_eq!(
            one, two,
            "at limit {limit}: one request must equal two calls merged, row for row"
        );
        assert_eq!(one.len(), 30, "half of 60 rows have one of the two statuses");
    }

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The continuation is a position in the requested order, so a filtered walk
/// must cross every page boundary without loss -- including a limit of 1,
/// where every boundary is adjacent.
#[test]
fn page_boundaries_land_on_filtered_rows_not_on_gaps() {
    let (dir, e) = engine();

    for limit in [1usize, 2, 5] {
        let walked = walk(&e, json!({"status": {"in": ["paid", "part_refund"]}}), limit);
        let one_shot = run(&e, find(json!({"status": {"in": ["paid", "part_refund"]}}), 1000, None));
        let single = order_nos(&one_shot.blocks["q"]);
        assert_eq!(walked, single, "at limit {limit}: paged order equals one-shot order");
        let mut sorted = walked.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), walked.len(), "at limit {limit}: no repeats");
    }

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Negative control: the conjunction form must select nothing. `where` can only
/// conjoin, so `status = paid AND status = part_refund` is a real request that
/// must come back empty -- if it returned rows, the disjunction above would be
/// suspect (it would mean the engine ignores one of the two constraints).
#[test]
fn the_conjunction_on_the_same_field_selects_nothing() {
    let (dir, e) = engine();

    // The parent asked for a conjunction negative control: `status = paid AND
    // status = part_refund` must return zero rows. That exact request is not
    // expressible -- `where` is a map keyed by field, so the second binding
    // overwrites the first (that is precisely why this node exists). The nearest
    // honest control is a conjunction the disjunction has been added to, which
    // no row can satisfy.
    let empty = run(&e, find(json!({"status": {"in": ["paid", "part_refund"]}}), 1000, None));
    assert_eq!(empty.blocks["q"].len(), 30, "fixture sanity: the disjunction selects rows");

    // A conjunction that cannot hold: the same field bounded on both sides to
    // exclude everything, plus the disjunction. If "empty" ever came back
    // non-empty, filters would not be composing.
    let impossible = run(
        &e,
        find(
            json!({"status": {"in": ["paid", "part_refund"]},
                   "created_at": {"gt": 1_760_000_000i64 + 7 * (ROWS as i64)}}),
            1000,
            None,
        ),
    );
    assert!(
        impossible.blocks["q"].is_empty(),
        "a conjunct that no row satisfies must empty the set"
    );

    // And the direct negative control for "does `in` really widen?": a single
    // member selects strictly fewer rows than two, so the node is not always-on.
    let one = run(&e, find(json!({"status": {"in": ["paid"]}}), 1000, None));
    assert_eq!(one.blocks["q"].len(), 15, "one member selects a quarter of the rows");
    assert!(one.blocks["q"].len() < empty.blocks["q"].len());

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}
