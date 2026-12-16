//! #1441: paging a set selected by `in` must have no gaps and no repeats.
//!
//! The range slice has this test for `gte` (`range_predicates.rs`, 26 rows over
//! 9 pages). A disjunction is a filter too, so a page cursor walking its result
//! must behave the same way: every matching row appears exactly once, page
//! boundaries never drop or duplicate a row, and the last page reports no
//! continuation.
//!
//! What can genuinely go wrong here is subtler than "the filter is wrong":
//! the cursor is a (sort values, identity) position, and a filtered set has
//! gaps in identity space. If any layer assumed contiguous handles, a page
//! boundary landing in a gap would skip rows -- a filter that answers correctly
//! for one page and loses rows across pages.
use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::query::{ReadPlan, ReadRequest};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const ROWS: usize = 40;
const PAGE: usize = 3;

fn engine() -> (std::path::PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-inpage-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();
    // Four customers cycle; three of them are selected, so matches are
    // interleaved with non-matches in identity order -- exactly the gaps that a
    // contiguous-handle assumption would trip over.
    let customers = ["C0", "C1", "C2", "C3"];
    let ops: Vec<Op> = (0..ROWS)
        .map(|n| Op::PutDoc {
            entity: b"Order".to_vec(),
            handle: n as u64 + 1,
            doc: serde_json::to_vec(&json!({
                "order_no": format!("O{n:03}"),
                "customer_id": customers[n % 4],
                "created_at": 1_760_000_000i64 + 7 * n as i64,
            }))
            .unwrap(),
        })
        .collect();
    e.commit_block(b"fixture", &ops).unwrap();
    (dir, e)
}

fn request(after: Option<Value>) -> ReadRequest {
    let mut find = json!({
        "entity":"Order",
        "where":{"customer_id":{"in":["C0","C1","C2"]}},
        "select":["order_no","created_at"],
        "order_by":["created_at"],
        "limit":PAGE
    });
    if let Some(cursor) = after {
        find["after"] = json!({"value": cursor});
    }
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":find}}})).unwrap()
}

#[test]
fn paging_a_disjunction_selected_set_has_no_gaps_or_repeats() {
    let (dir, e) = engine();

    let all: Vec<Value> = ReadPlan::prepare(request(None))
        .unwrap()
        .execute(&e)
        .unwrap()
        .blocks
        .remove("q")
        .unwrap();
    assert_eq!(all.len(), PAGE, "fixture sanity: the first page is full");

    let mut seen: Vec<String> = Vec::new();
    let mut cursor: Option<Value> = None;
    let mut pages = 0;
    loop {
        let plan = ReadPlan::prepare(request(cursor.clone())).unwrap();
        let execution = plan.execute(&e).unwrap();
        let mut rows = execution.blocks["q"].clone();
        pages += 1;
        for row in &rows {
            seen.push(row["order_no"].as_str().unwrap().to_string());
        }
        match execution.continuations.get("q") {
            Some(next) => {
                cursor = Some(json!(next));
                assert!(!rows.is_empty(), "a continuation implies at least one more row");
            }
            None => {
                rows.clear();
                break;
            }
        }
        assert!(pages <= ROWS, "pagination must terminate");
    }

    // 30 of the 40 rows belong to C0/C1/C2.
    assert_eq!(seen.len(), 30, "every matching row appears exactly once");
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 30, "no row repeats across pages");
    assert_eq!(pages, 10, "30 rows at 3 per page");

    // And the union is exactly the set the one-shot read returns when the page
    // size is large enough to hold it.
    let one_shot: Vec<Value> = ReadPlan::prepare(
        serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
            "entity":"Order",
            "where":{"customer_id":{"in":["C0","C1","C2"]}},
            "select":["order_no","created_at"],
            "order_by":["created_at"],
            "limit":1000
        }}}})).unwrap(),
    )
    .unwrap()
    .execute(&e)
    .unwrap()
    .blocks
    .remove("q")
    .unwrap();
    assert_eq!(one_shot.len(), 30);
    let expected: Vec<String> = one_shot
        .iter()
        .map(|row| row["order_no"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(seen, expected, "paged order equals the one-shot order");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `!=` paging has the same shape and must hold it too.
#[test]
fn paging_an_inequality_selected_set_has_no_gaps_or_repeats() {
    let (dir, e) = engine();

    let mut seen: Vec<String> = Vec::new();
    let mut cursor: Option<Value> = None;
    let mut pages = 0;
    loop {
        let mut find = json!({
            "entity":"Order",
            "where":{"customer_id":{"ne":"C3"}},
            "select":["order_no","created_at"],
            "order_by":["created_at"],
            "limit":PAGE
        });
        if let Some(c) = cursor.clone() {
            find["after"] = json!({"value": c});
        }
        let request: ReadRequest =
            serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":find}}})).unwrap();
        let execution = ReadPlan::prepare(request).unwrap().execute(&e).unwrap();
        pages += 1;
        for row in &execution.blocks["q"] {
            seen.push(row["order_no"].as_str().unwrap().to_string());
        }
        match execution.continuations.get("q") {
            Some(next) => cursor = Some(json!(next)),
            None => break,
        }
        assert!(pages <= ROWS);
    }

    assert_eq!(seen.len(), 30, "all rows except C3's, once each");
    assert!(seen.iter().all(|n| !n.is_empty()));
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 30, "no repeats");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}
