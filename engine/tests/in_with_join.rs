//! #1441: `in` on a parent block must still feed a join.
//!
//! `docs/7_INTERFACE.md`'s flagship shape is one request: a parent block selects
//! customers, a child block joins their orders. Adding a disjunction to the
//! parent is the obvious next sentence -- "the orders of these three customers"
//! -- so the combination has to work.
//!
//! The risk is not the predicate pass; it is `layouts::parent_predicates`, which
//! renders a parent block's predicates into a layout identity and calls
//! `Binding::resolve`. That call refuses `in` on purpose (it names no single
//! value). If the refusal propagates out of pattern construction, a request that
//! merely *could* use a layout identity would fail outright -- the filter would
//! be correct and the request would still be rejected.
use flashdb_engine::model::{Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn setup(backend: StorageBackend) -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-injoin-{}-{}",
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
        "Customer":{"fields":{"customer_id":{"type":"text"},"segment":{"type":"text"}},
                    "unique":{"customer_id":["customer_id"]}},
        "Order":{"fields":{
            "order_no":{"type":"text"},
            "customer_id":{"type":"text"},
            "status":{"type":"text"},
            "created_at":{"type":"integer"}
        },"unique":{"order_no":["order_no"]}}
    }}))
    .unwrap();
    let mut db = Database::create_with_backend(root.join("database"), schema, backend).unwrap();
    let mut ops = Vec::new();
    for n in 0..30 {
        ops.push(Mutation::Insert {
            entity: "Customer".into(),
            row: json!({"customer_id": format!("C{n:03}"),
                        "segment": if n % 2 == 0 { "main" } else { "alt" }})
                .as_object()
                .unwrap()
                .clone(),
        });
    }
    for n in 0..300 {
        ops.push(Mutation::Insert {
            entity: "Order".into(),
            row: json!({
                "order_no": format!("O{n:04}"),
                "customer_id": format!("C{:03}", n % 30),
                "status": if n % 4 == 0 { "cancelled" } else { "paid" },
                "created_at": 1_760_000_000 + n
            })
            .as_object()
            .unwrap()
            .clone(),
        });
    }
    db.atomic(&ops).unwrap();
    (root, db)
}

fn run(db: &Database, parent_where: Value) -> (Vec<Value>, Value) {
    let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{
        "c":{"find":{"entity":"Customer","where":parent_where,
                     "select":["customer_id"],"order_by":["customer_id"],"limit":10}},
        "o":{"needs":["c"],"find":{
            "entity":"Order",
            "join":{"from":"c","on":{"customer_id":"customer_id"}},
            "select":["order_no","customer_id","status"],
            "order_by":["order_no"],"limit":1000}}
    }}))
    .unwrap();
    let result = db.read(request).unwrap();
    let work = json!({
        "rows_matched": result.work["o"].rows_matched,
        "access_path": result.work["o"].access_path,
    });
    (result.blocks["o"].clone(), work)
}

/// The flagship shape with a disjunction on the parent: it must run, join, and
/// return exactly the children of the two named customers.
#[test]
fn an_in_parent_block_still_feeds_a_join() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);

        let (rows, work) = run(&db, json!({"customer_id":{"in":["C001","C002"]}}));
        assert_eq!(work["rows_matched"], 20, "two customers x ten orders each");
        assert_eq!(rows.len(), 20);
        assert!(
            rows.iter().all(|r| r["customer_id"] == "C001" || r["customer_id"] == "C002"),
            "the join only returns children of the named parents"
        );

        // The single-value form must agree with the union of the separate calls,
        // so `in` is not changing the join's meaning.
        let mut expected: Vec<Value> = Vec::new();
        for customer in ["C001", "C002"] {
            let (rows, _) = run(&db, json!({"customer_id":{"value":customer}}));
            expected.extend(rows.into_iter().map(|r| r["order_no"].clone()));
        }
        expected.sort_by(|a, b| a.as_str().unwrap().cmp(b.as_str().unwrap()));
        let got: Vec<Value> = rows.iter().map(|r| r["order_no"].clone()).collect();
        assert_eq!(got, expected, "one request equals the two-call union");

        // A filter the parent cannot key (an inequality) must behave the same
        // way: correct rows, no refusal. The parent block's own limit is part of
        // the requested semantics (7_INTERFACE.md), so 10 parents feed the join
        // -- my first version of this assertion expected all 29 and was simply
        // wrong about which number the contract promises.
        let (rows, work) = run(&db, json!({"customer_id":{"ne":"C000"}}));
        assert_eq!(work["rows_matched"], 10 * 10, "the 10 parents the block asked for");
        assert_eq!(rows.len(), 100);
        assert!(
            rows.iter().all(|r| r["customer_id"] != "C000"),
            "the excluded customer contributes no child rows"
        );

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// #1281 x #1441: two tenants, one request, each with its own `in` parent.
/// Both blocks name the same entity, field and join, and differ only in the
/// member VALUES -- exactly the shape #1281 showed can share one disk layout
/// identity, because the identity does not render parent values by default.
/// The rows must still be each tenant's own: correct rows under a shared layout
/// is the signed behaviour; mixed rows would be a leak.
#[test]
fn two_tenants_with_disjoint_in_parents_never_mix_rows() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);
        let left = ["C001", "C002"];
        let right = ["C020", "C021"];
        let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{
            "l":{"find":{"entity":"Customer","where":{"customer_id":{"in":left}},
                         "select":["customer_id"],"order_by":["customer_id"],"limit":10}},
            "r":{"find":{"entity":"Customer","where":{"customer_id":{"in":right}},
                         "select":["customer_id"],"order_by":["customer_id"],"limit":10}},
            "lc":{"needs":["l"],"find":{"entity":"Order",
                "join":{"from":"l","on":{"customer_id":"customer_id"}},
                "select":["order_no","customer_id"],"order_by":["order_no"],"limit":1000}},
            "rc":{"needs":["r"],"find":{"entity":"Order",
                "join":{"from":"r","on":{"customer_id":"customer_id"}},
                "select":["order_no","customer_id"],"order_by":["order_no"],"limit":1000}}
        }}))
        .unwrap();

        // Repeat: a repeated request is when a persisted layout is actually used.
        let mut shapes = Vec::new();
        for _ in 0..5 {
            let result = db.read(request.clone()).unwrap();
            let lc: Vec<String> = result.blocks["lc"].iter()
                .map(|r| r["customer_id"].as_str().unwrap().to_string()).collect();
            let rc: Vec<String> = result.blocks["rc"].iter()
                .map(|r| r["customer_id"].as_str().unwrap().to_string()).collect();
            assert!(!lc.is_empty() && !rc.is_empty(), "fixture sanity: both tenants find rows");
            assert!(lc.iter().all(|c| left.contains(&c.as_str())),
                    "the left tenant saw {lc:?}, outside its members");
            assert!(rc.iter().all(|c| right.contains(&c.as_str())),
                    "the right tenant saw {rc:?}, outside its members");
            let mut shape = (lc.clone(), rc.clone());
            shape.0.sort();
            shape.1.sort();
            shapes.push(shape);
        }
        assert!(shapes.iter().all(|s| s == &shapes[0]),
                "the same request returned different rows across repeats");

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// The parent filter is not silently ignored: a disjunction naming a customer
/// with no orders yields an empty join, not every child row.
#[test]
fn an_in_parent_that_matches_nothing_yields_no_children() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);
        let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{
            "c":{"find":{"entity":"Customer","where":{"customer_id":{"in":["NOPE"]}},
                         "select":["customer_id"],"order_by":["customer_id"],"limit":10}},
            "o":{"needs":["c"],"find":{
                "entity":"Order",
                "join":{"from":"c","on":{"customer_id":"customer_id"}},
                "select":["order_no"],"order_by":["order_no"],"limit":1000}}
        }}))
        .unwrap();
        let result = db.read(request).unwrap();
        assert!(result.blocks["o"].is_empty(), "no matching parent, no child rows");
        assert_eq!(result.work["o"].access_path, "empty_dependency");

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
