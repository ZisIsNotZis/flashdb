//! #1441: `_ref` keeps membership and inequality, but not ranges.
//!
//! A comment in `query.rs` claims `{"_ref": {"in": [3, 7, 11]}}` is a real
//! request, while a range on `_ref` is refused because a row identity has no
//! meaningful order. That claim was written, not tested. This holds it:
//!
//!   * `_ref in [...]` returns exactly those rows;
//!   * `_ref ne X` returns the complement;
//!   * `_ref gt X` is still refused (identity is not a range);
//!   * `_ref in [...]` composes with a normal predicate like any other filter.
use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::model::{Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const ROWS: u64 = 12;

fn engine() -> (std::path::PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-refinv-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    let mut e = Engine::create(dir.join("data.wal")).unwrap();
    let statuses = ["paid", "shipped", "cancelled"];
    let ops: Vec<Op> = (0..ROWS)
        .map(|n| Op::PutDoc {
            entity: b"Order".to_vec(),
            handle: n + 1,
            doc: serde_json::to_vec(&json!({
                "order_no": format!("O{n:03}"),
                "status": statuses[(n as usize) % 3],
            }))
            .unwrap(),
        })
        .collect();
    e.commit_block(b"fixture", &ops).unwrap();
    (dir, e)
}

fn query(where_clause: Value) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Order","where":where_clause,"select":["order_no","_ref"],
        "order_by":["_ref"],"limit":100}}}}))
    .unwrap()
}

fn refs(e: &Engine, where_clause: Value) -> Vec<u64> {
    flashdb_engine::query::ReadPlan::prepare(query(where_clause))
        .unwrap()
        .execute(e)
        .unwrap()
        .blocks
        .remove("q")
        .unwrap()
        .iter()
        .map(|row| row["_ref"].as_u64().unwrap())
        .collect()
}

#[test]
fn ref_membership_and_inequality_work_while_a_ref_range_is_refused() {
    let (dir, e) = engine();

    let all = refs(&e, json!({}));
    assert_eq!(all.len(), ROWS as usize, "fixture sanity");
    assert_eq!(all, (1..=ROWS).collect::<Vec<_>>(), "ordered by identity");

    // Membership: exactly the named rows, in order.
    let picked = vec![3u64, 7, 11];
    assert_eq!(refs(&e, json!({"_ref":{"in":[3, 7, 11]}})), picked);

    // Inequality: the complement.
    let not_one = refs(&e, json!({"_ref":{"ne":1}}));
    assert_eq!(not_one, (2..=ROWS).collect::<Vec<_>>());

    // A range on identity is still refused: it has no business meaning.
    let err = flashdb_engine::query::ReadPlan::prepare(query(json!({"_ref":{"gt":5}})));
    assert!(
        err.is_err(),
        "a range on a row identity must stay refused"
    );

    // Membership composes with an ordinary predicate: cancelled rows are
    // handles 3, 6, 9, 12, so of [2, 3, 9] only 2 survives.
    let composed = refs(
        &e,
        json!({"_ref":{"in":[2, 3, 9]}, "status":{"ne":"cancelled"}}),
    );
    assert_eq!(composed, vec![2], "the row-identity filter composes, not short-circuits");

    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The catalog path must agree: `_ref` is an integer field there, so a
/// membership list is type-checked like any integer and a string member is
/// refused rather than silently matching nothing.
#[test]
fn ref_membership_is_type_checked_on_a_catalog_instance() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let root = loop {
            let path = std::env::temp_dir().join(format!(
                "flashdb-refcat-{}-{}",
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
                "status":{"type":"text"}
            },"unique":{"order_no":["order_no"]}}
        }}))
        .unwrap();
        let mut db =
            Database::create_with_backend(root.join("database"), schema, backend).unwrap();
        let mut ops = Vec::new();
        for n in 0..20u64 {
            ops.push(Mutation::Insert {
                entity: "Order".into(),
                row: json!({"order_no": format!("O{n:03}"),
                            "status": if n % 2 == 0 { "paid" } else { "cancelled" }})
                    .as_object()
                    .unwrap()
                    .clone(),
            });
        }
        db.atomic(&ops).unwrap();

        let read = |where_clause: Value| -> Result<Vec<u64>, String> {
            let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{
                "q":{"find":{"entity":"Order","where":where_clause,
                             "select":["order_no","_ref"],"order_by":["_ref"],"limit":100}}}}))
            .unwrap();
            db.read(request)
                .map(|r| r.blocks["q"].iter().map(|row| row["_ref"].as_u64().unwrap()).collect())
                .map_err(|e| e.to_string())
        };

        let got = read(json!({"_ref":{"in":[2, 4, 6]}})).unwrap();
        assert_eq!(got, vec![2, 4, 6], "catalog path resolves _ref membership");

        let err = read(json!({"_ref":{"in":["three"]}})).unwrap_err();
        assert!(
            err.contains("differs from its schema field"),
            "a text member on an integer identity is refused, got: {err}"
        );

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
