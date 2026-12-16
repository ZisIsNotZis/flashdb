//! The documented three-block shape, executed and asserted.
//!
//! `examples/order-summary.json` is the example `docs/7_INTERFACE.md` points at
//! for "one request expresses orders -> movements -> stock". Nothing ran it:
//! the other example files are `include_str!`-ed by tests, this one was not.
//! Its companion `order-summary-data.json` also never loads anywhere.
//!
//! So this test builds the same three-block graph from the same entity and
//! field names (Order / StockMovement / Stock, order_no / sku / loc) and
//! asserts what the document promises:
//!
//!   * three dependent blocks resolve in one request, in dependency order;
//!   * the middle block is a semijoin -- it returns movements of the selected
//!     orders only, and the grandchild follows the grandparent's scope;
//!   * a limit on the parent is part of the semantics, and the children follow.
//!
//! It exists because a predicate-layer change (#1441) is exactly the kind of
//! edit that can leave the flagship shape correct-looking and wrong.
use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::query::{ReadPlan, ReadRequest};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Same rows as `examples/order-summary-data.json`, with the handles the file
/// records. O3 belongs to another customer and must never appear.
fn engine() -> (std::path::PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-summary-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();

    let doc = |v: Value| serde_json::to_vec(&v).unwrap();
    let ops = vec![
        Op::PutDoc { entity: b"Order".to_vec(), handle: 1, doc: doc(json!({"order_no":"O2","customer_id":"C42","status":"open"})) },
        Op::PutDoc { entity: b"Order".to_vec(), handle: 2, doc: doc(json!({"order_no":"O1","customer_id":"C42","status":"open"})) },
        Op::PutDoc { entity: b"Order".to_vec(), handle: 3, doc: doc(json!({"order_no":"O3","customer_id":"other","status":"open"})) },
        Op::PutDoc { entity: b"StockMovement".to_vec(), handle: 4, doc: doc(json!({"order_no":"O1","movement_no":"M1","sku":"A","loc":"X"})) },
        Op::PutDoc { entity: b"StockMovement".to_vec(), handle: 5, doc: doc(json!({"order_no":"O2","movement_no":"M2","sku":"B","loc":"Y"})) },
        Op::PutDoc { entity: b"StockMovement".to_vec(), handle: 6, doc: doc(json!({"order_no":"O3","movement_no":"M3","sku":"A","loc":"Y"})) },
        Op::PutDoc { entity: b"StockMovement".to_vec(), handle: 7, doc: doc(json!({"order_no":"O1","movement_no":"M4","sku":"A","loc":"X"})) },
        Op::PutDoc { entity: b"Stock".to_vec(), handle: 8, doc: doc(json!({"sku":"A","loc":"X","on_hand":2})) },
        Op::PutDoc { entity: b"Stock".to_vec(), handle: 9, doc: doc(json!({"sku":"B","loc":"Y","on_hand":10})) },
        Op::PutDoc { entity: b"Stock".to_vec(), handle: 10, doc: doc(json!({"sku":"A","loc":"Y","on_hand":90})) },
        Op::PutDoc { entity: b"Stock".to_vec(), handle: 11, doc: doc(json!({"sku":"B","loc":"X","on_hand":80})) },
    ];
    e.commit_block(b"example", &ops).unwrap();
    (dir, e)
}

fn request(customer_limit: usize) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"params":{"customer":"C42"},"blocks":{
        "orders":{"find":{"entity":"Order","where":{"customer_id":{"param":"customer"}},
            "select":["order_no","status"],"order_by":["order_no"],"limit":customer_limit}},
        "movements":{"needs":["orders"],"find":{"entity":"StockMovement",
            "join":{"from":"orders","on":{"order_no":"order_no"}},
            "select":["order_no","movement_no","sku","loc"],
            "order_by":["order_no","movement_no"],"limit":1000}},
        "stock":{"needs":["movements"],"find":{"entity":"Stock",
            "join":{"from":"movements","on":{"sku":"sku","loc":"loc"}},
            "select":["sku","loc","on_hand"],"order_by":["sku","loc"],"limit":1000}}
    }}))
    .unwrap()
}

fn strings(rows: &[Value], field: &str) -> Vec<String> {
    rows.iter()
        .map(|row| {
            row[field]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| row[field].to_string())
        })
        .collect()
}

#[test]
fn the_documented_three_block_summary_returns_the_documented_scope() {
    let (dir, e) = engine();

    let result = ReadPlan::prepare(request(100)).unwrap().execute(&e).unwrap();
    let blocks = &result.blocks;

    // Parent: only C42's two orders, in order.
    assert_eq!(strings(&blocks["orders"], "order_no"), vec!["O1", "O2"]);

    // Child: semijoin on those orders. O3's movement is out of scope.
    //
    // Order follows the child's own `order_by` (order_no, then movement_no), so
    // both O1 movements come before O2's. My first version wrote the numbers in
    // movement order and failed -- the rows were right, my expectation was not.
    // Worth pinning: the blocks are ordered independently, not interleaved in
    // parent order, and nothing in the document says otherwise.
    assert_eq!(
        strings(&blocks["movements"], "movement_no"),
        vec!["M1", "M4", "M2"],
        "movements of the parent orders only, in the child's own order_by"
    );
    assert!(
        !strings(&blocks["movements"], "order_no").contains(&"O3".to_string()),
        "a movement of an unselected order must not appear"
    );

    // Grandchild: stock for the (sku, loc) pairs the movements touched,
    // which is (A,X) and (B,Y) -- not (A,Y) or (B,X).
    let stock: Vec<String> = blocks["stock"]
        .iter()
        .map(|row| format!("{}/{}", row["sku"].as_str().unwrap(), row["loc"].as_str().unwrap()))
        .collect();
    assert_eq!(stock, vec!["A/X", "B/Y"], "stock follows the movements' keys");
    assert_eq!(blocks["stock"][0]["on_hand"], 2);
    assert_eq!(blocks["stock"][1]["on_hand"], 10);

    // Dependency order is the requested one, and each block reports a path.
    for block in ["orders", "movements", "stock"] {
        assert!(result.work.contains_key(block));
    }

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A parent limit narrows the children: the document says parent limits are
/// part of the requested semantics.
#[test]
fn a_parent_limit_narrows_the_children_not_just_the_first_block() {
    let (dir, e) = engine();

    let result = ReadPlan::prepare(request(1)).unwrap().execute(&e).unwrap();
    assert_eq!(strings(&result.blocks["orders"], "order_no"), vec!["O1"]);
    assert_eq!(
        strings(&result.blocks["movements"], "movement_no"),
        vec!["M1", "M4"],
        "only O1's movements survive the narrowed parent"
    );
    let stock: Vec<String> = result.blocks["stock"]
        .iter()
        .map(|row| format!("{}/{}", row["sku"].as_str().unwrap(), row["loc"].as_str().unwrap()))
        .collect();
    assert_eq!(stock, vec!["A/X"], "and only the stock those movements touch");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}
