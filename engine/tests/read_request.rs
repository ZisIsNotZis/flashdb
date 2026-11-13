use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::query::{ReadPlan, ReadRequest};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn request() -> Value {
    json!({"version":1,"params":{"customer":"C42"},"blocks":{
        "orders":{"find":{"entity":"Order","where":{"customer_id":{"param":"customer"}},
            "select":["order_no","status"],"order_by":["order_no"],"limit":100}},
        "movements":{"needs":["orders"],"find":{"entity":"StockMovement",
            "join":{"from":"orders","on":{"order_no":"order_no"}},
            "select":["order_no","movement_no","sku","loc"],"order_by":["order_no","movement_no"],"limit":1000}},
        "stock":{"needs":["movements"],"find":{"entity":"Stock",
            "join":{"from":"movements","on":{"sku":"sku","loc":"loc"}},
            "select":["sku","loc","on_hand"],"order_by":["sku","loc"],"limit":1000}}
    }})
}

#[test]
fn whole_request_resolves_multihop_and_composite_relationships() {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-read-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();
    let rows = [
        (
            "Order",
            json!({"order_no":"O2","customer_id":"C42","status":"open"}),
        ),
        (
            "Order",
            json!({"order_no":"O1","customer_id":"C42","status":"open"}),
        ),
        (
            "Order",
            json!({"order_no":"O3","customer_id":"other","status":"open"}),
        ),
        (
            "StockMovement",
            json!({"order_no":"O1","movement_no":"M1","sku":"A","loc":"X"}),
        ),
        (
            "StockMovement",
            json!({"order_no":"O2","movement_no":"M2","sku":"B","loc":"Y"}),
        ),
        (
            "StockMovement",
            json!({"order_no":"O3","movement_no":"M3","sku":"A","loc":"Y"}),
        ),
        ("Stock", json!({"sku":"A","loc":"X","on_hand":2})),
        ("Stock", json!({"sku":"B","loc":"Y","on_hand":10})),
        ("Stock", json!({"sku":"A","loc":"Y","on_hand":90})),
        ("Stock", json!({"sku":"B","loc":"X","on_hand":80})),
    ];
    let ops: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(i, (entity, row))| Op::PutDoc {
            entity: entity.as_bytes().to_vec(),
            handle: i as u64 + 1,
            doc: serde_json::to_vec(row).unwrap(),
        })
        .collect();
    e.commit_block(b"fixture", &ops).unwrap();
    let parsed: ReadRequest = serde_json::from_value(request()).unwrap();
    let plan = ReadPlan::prepare(parsed).unwrap();
    let first = plan.execute(&e).unwrap();
    assert_eq!(first.blocks["orders"][0]["order_no"], "O1");
    assert_eq!(first.blocks["movements"].len(), 2);
    assert_eq!(
        first.blocks["stock"],
        vec![
            json!({"sku":"A","loc":"X","on_hand":2}),
            json!({"sku":"B","loc":"Y","on_hand":10})
        ]
    );
    assert_eq!(e.csn(), 1, "reads never commit");
    e.maybe_checkpoint(1).unwrap();
    drop(e);
    let e = Engine::open_discover(&dir).unwrap();
    assert_eq!(
        plan.execute(&e).unwrap().blocks,
        first.blocks,
        "physical publication/reopen preserves logical results"
    );
    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn graph_and_bindings_fail_before_execution() {
    let mut missing = request();
    missing["params"] = json!({});
    assert!(ReadPlan::prepare(serde_json::from_value(missing).unwrap()).is_err());
    let mut cycle = request();
    cycle["blocks"]["orders"]["needs"] = json!(["stock"]);
    assert!(ReadPlan::prepare(serde_json::from_value(cycle).unwrap()).is_err());
    let mut unprojected = request();
    unprojected["blocks"]["orders"]["find"]["select"] = json!(["status"]);
    assert!(ReadPlan::prepare(serde_json::from_value(unprojected).unwrap()).is_err());
    let mut unknown = request();
    unknown["blocks"]["orders"]["find"]["page_size"] = json!(4096);
    assert!(serde_json::from_value::<ReadRequest>(unknown).is_err());
}

#[test]
fn empty_parent_skips_dependent_scans() {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-empty-read-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let e = Engine::create(dir.join("data.wal")).unwrap();
    let plan = ReadPlan::prepare(serde_json::from_value(request()).unwrap()).unwrap();
    let result = plan.execute(&e).unwrap();
    assert!(result.blocks.values().all(Vec::is_empty));
    assert_eq!(result.work["movements"].rows_examined, 0);
    assert_eq!(result.work["stock"].rows_examined, 0);
    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}
