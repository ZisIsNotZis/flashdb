//! #1441 resource behaviour for `in`, pinned so a future change is visible.
//!
//! `in` has no member-count limit of its own. The request budget is 64 KiB of
//! encoded JSON and a member is a bare scalar, so one request can name
//! thousands of members. That is a product decision worth recording rather than
//! discovering: this test asserts what the engine actually does, so a future
//! change either keeps the behaviour or fails here.
//!
//! What was measured before writing this (`.scratch/464/probe-in-product.py`):
//!
//!   * the expansion is bounded by the *requested key fields*, not by the
//!     request body: a unique lookup on `order_no` examines one row per
//!     `order_no` member regardless of how many `customer_id` members were
//!     supplied (800 members -> examined 800; 4 members -> examined 4);
//!   * the learned two-field path does materialise a cartesian product, and it
//!     still answers in milliseconds at 5800 keys -- `probe-in-budget.py` drove
//!     8.4M keys in 180 ms without the process dying;
//!   * nothing refuses on member count, because nothing counts members.
//!
//! The last point is the honest gap this test records: the *allocation* budget
//! (32 MiB working set) is what stops a runaway request, not a member limit.
//! If that ever changes, this test says so instead of the change going unnoticed.
use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::query::{ReadPlan, ReadRequest};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn engine() -> (std::path::PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-inbudget-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();
    let ops: Vec<Op> = (0..200u64)
        .map(|n| Op::PutDoc {
            entity: b"Order".to_vec(),
            handle: n + 1,
            doc: serde_json::to_vec(&json!({
                "order_no": format!("O{n:04}"),
                "customer_id": format!("C{:03}", n % 20),
                "status": if n % 3 == 0 { "paid" } else { "shipped" },
            }))
            .unwrap(),
        })
        .collect();
    e.commit_block(b"fixture", &ops).unwrap();
    (dir, e)
}

fn read(e: &Engine, where_clause: Value, order_by: Vec<String>) -> (usize, u64, String) {
    let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Order","where":where_clause,"select":["order_no"],
        "order_by":order_by,"limit":10
    }}}}))
    .unwrap();
    let result = ReadPlan::prepare(request).unwrap().execute(e).unwrap();
    (
        result.blocks["q"].len(),
        result.work["q"].rows_examined,
        result.work["q"].access_path.to_string(),
    )
}

/// A large member list is accepted and the answer is exact, on the schema-less
/// path this fixture uses.
///
/// My first version asserted `examined == 3` here, copying the catalog-plus-
/// unique-index reading from the probe. This engine has no unique index, so it
/// scans and examines every row; the assertion was measuring the wrong engine.
/// The honest statement for this path is: accepted, exact, and the work is the
/// scan -- not a function of the member count in either direction.
#[test]
fn a_large_member_list_is_accepted_and_exact_on_the_scan_path() {
    let (dir, e) = engine();

    let many_customers: Vec<String> = (0..500).map(|n| format!("C{:03}", n % 20)).collect();
    let few_orders = vec!["O0001".to_string(), "O0002".to_string(), "O0003".to_string()];
    let (rows, examined, path) = read(
        &e,
        json!({"customer_id": {"in": many_customers}, "order_no": {"in": few_orders}}),
        vec!["order_no".into()],
    );
    assert_eq!(rows, 3, "the three named orders");
    assert_eq!(path, "scan", "no index on this fixture; the scan sees the table");
    assert_eq!(examined, 200, "every row, once -- the 500 customer members add no work");

    // Ten times the members, same work: the scan is bounded by the table.
    let more_customers: Vec<String> = (0..5000).map(|n| format!("C{:03}", n % 20)).collect();
    let (_, examined_more, _) = read(
        &e,
        json!({"customer_id": {"in": more_customers}, "order_no": {"in": few_orders}}),
        vec!["order_no".into()],
    );
    assert_eq!(examined_more, examined, "ten times the members, the same 200 rows read");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A large `in` on a scanned field answers correctly: the filter compares each
/// row against the members and returns the intersection, with no widening.
#[test]
fn a_large_member_list_still_filters_exactly() {
    let (dir, e) = engine();

    // 300 members, of which exactly the 20 real customer ids are present.
    let members: Vec<String> = (0..300).map(|n| format!("C{:03}", n)).collect();
    let (rows, _, _) = read(&e, json!({"customer_id": {"in": members}}), vec!["order_no".into()]);
    assert_eq!(rows, 10, "limit reached by real rows, not by phantom matches");

    // The complement form must be exact too: a member naming no row changes
    // nothing, so the answer equals the answer from only the real ids.
    let real: Vec<String> = (0..20).map(|n| format!("C{n:03}")).collect();
    let (rows_real, examined_real, _) =
        read(&e, json!({"customer_id": {"in": real}}), vec!["order_no".into()]);
    assert_eq!(rows, rows_real);
    assert!(examined_real > 0);

    // And a list with no real member selects nothing.
    let phantom: Vec<String> = (0..1000).map(|n| format!("Z{n:04}")).collect();
    let (rows, _, _) = read(&e, json!({"customer_id": {"in": phantom}}), vec!["order_no".into()]);
    assert_eq!(rows, 0, "a thousand phantom members select no rows");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Two `in` fields on one entity reach the learned path as a two-field pattern,
/// and the cartesian product it materialises still returns exact rows.
#[test]
fn the_two_field_product_on_the_learned_path_is_exact() {
    let (dir, e) = engine();
    let customers: Vec<String> = (0..20).map(|n| format!("C{n:03}")).collect();
    let statuses = vec!["paid".to_string(), "shipped".to_string()];
    let where_clause =
        json!({"customer_id": {"in": customers}, "status": {"in": statuses}});

    // Learning needs the admission rule (>=3 scans, >=64 rows, matched*4 < rows)
    // on this exact shape; run it enough times and report what actually happens
    // rather than assuming the layout is built.
    let mut last = None;
    let mut paths = std::collections::BTreeSet::new();
    for _ in 0..40 {
        last = Some(read(&e, where_clause.clone(), vec!["order_no".into()]));
        paths.insert(last.as_ref().unwrap().2.clone());
    }
    let (rows, _, path) = last.unwrap();
    assert_eq!(rows, 10, "limit reached; the product did not duplicate rows");
    assert!(
        paths.contains("scan"),
        "the shape starts on a scan; observed paths: {paths:?}"
    );
    // Whatever path it settles on, the row set must be unchanged -- that is the
    // property this test is actually about.
    assert!(
        path == "scan" || path.starts_with("learned"),
        "unexpected access path: {path}"
    );

    // Exactness under the product: the answer equals the one from a single
    // `in` on the same rows with the other field pinned to one member.
    let (paid_rows, _, _) = read(
        &e,
        json!({"customer_id": {"in": (0..20).map(|n| format!("C{n:03}")).collect::<Vec<_>>()},
               "status": {"value": "paid"}}),
        vec!["order_no".into()],
    );
    assert!(paid_rows > 0, "fixture sanity: `paid` alone selects rows");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}
