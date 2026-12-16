//! #1441: `in` members bound through `params`, the shape real callers use.
//!
//! Every documented example passes values through `params`
//! (`examples/order-summary.json` does), so "these three customers" in practice
//! arrives as `{"in": [{"param":"c1"},{"param":"c2"},{"param":"c3"}]}`, not as
//! three inline literals. The literal form was tested first; this holds the
//! parameterized form to the same answers.
//!
//! The failure this guards is specific to untagged deserialization: `Binding` and
//! `Bound` are both `#[serde(untagged)]`, so a member that is an object must be
//! read as a parameter and not mistaken for anything else -- and an unbound
//! parameter must be refused before any row is read, not treated as "matches
//! nothing".
use flashdb_engine::model::{Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn setup(backend: StorageBackend) -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-inparam-{}-{}",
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
            "status":{"type":"text"},
            "total_cents":{"type":"integer"}
        },"unique":{"order_no":["order_no"]}}
    }}))
    .unwrap();
    let mut db = Database::create_with_backend(root.join("database"), schema, backend).unwrap();
    let mut ops = Vec::new();
    for n in 0..100 {
        ops.push(Mutation::Insert {
            entity: "Order".into(),
            row: json!({
                "order_no": format!("O{n:04}"),
                "customer_id": format!("C{:02}", n % 10),
                "status": if n % 3 == 0 { "cancelled" } else { "paid" },
                "total_cents": 1000 + n
            })
            .as_object()
            .unwrap()
            .clone(),
        });
    }
    db.atomic(&ops).unwrap();
    (root, db)
}

fn read(db: &Database, request: Value) -> Result<(Vec<Value>, String), String> {
    let request: ReadRequest = serde_json::from_value(request).map_err(|e| e.to_string())?;
    match db.read(request) {
        Ok(result) => {
            let path = result.work["q"].access_path.to_string();
            Ok((result.blocks["q"].clone(), path))
        }
        Err(error) => Err(error.to_string()),
    }
}

fn query(where_clause: Value) -> Value {
    json!({"version":1,"params":{
        "c1":"C01","c2":"C02","c3":"C03","s":"cancelled"
    },"blocks":{"q":{"find":{
        "entity":"Order","where":where_clause,"select":["order_no","customer_id","status"],
        "order_by":["order_no"],"limit":1000}}}})
}

/// Parameterized members give the same rows as inline literals.
#[test]
fn in_members_bound_through_params_match_the_literal_form() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);

        let (via_params, _) = read(
            &db,
            query(json!({"customer_id":{"in":[
                {"param":"c1"},{"param":"c2"},{"param":"c3"}]}})),
        )
        .unwrap();
        let (via_literals, _) = read(
            &db,
            query(json!({"customer_id":{"in":["C01","C02","C03"]}})),
        )
        .unwrap();

        assert_eq!(via_params.len(), 30, "three customers x ten orders");
        assert_eq!(via_params, via_literals, "a param member resolves to its value");

        // And `ne` through a param, the other new form.
        let (not_cancelled, _) =
            read(&db, query(json!({"status":{"ne":{"param":"s"}}}))).unwrap();
        assert!(not_cancelled.iter().all(|r| r["status"] != "cancelled"));
        assert_eq!(not_cancelled.len(), 66, "100 orders, every third cancelled");
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// An unbound parameter is refused before any row is read. Treating it as
/// "matches nothing" would turn a caller bug into a plausible empty answer --
/// the same family as #1433, where a filter silently stopped filtering.
#[test]
fn an_unbound_member_is_refused_rather_than_matching_nothing() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);

        let err = read(
            &db,
            query(json!({"customer_id":{"in":[{"param":"c1"},{"param":"missing"}]}})),
        )
        .unwrap_err();
        assert!(
            err.contains("unbound parameter missing"),
            "expected an explicit refusal, got: {err}"
        );

        let err = read(&db, query(json!({"status":{"ne":{"param":"absent"}}}))).unwrap_err();
        assert!(err.contains("unbound parameter absent"), "got: {err}");

        // The same request with the parameter supplied must still work, so the
        // refusal above is about the binding, not about the shape.
        let (rows, _) = read(
            &db,
            query(json!({"customer_id":{"in":[{"param":"c1"}]}})),
        )
        .unwrap();
        assert_eq!(rows.len(), 10);

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// A parameterized member keeps its type from the parameter, so on a catalog
/// instance a mistyped value is refused exactly as an inline one is.
#[test]
fn a_param_member_is_type_checked_like_an_inline_one() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);

        let request = json!({"version":1,"params":{"bad":0},"blocks":{"q":{"find":{
            "entity":"Order","where":{"status":{"in":[{"param":"bad"}]}},
            "select":["order_no"],"order_by":["order_no"],"limit":1000}}}});
        let err = read(&db, request).unwrap_err();
        assert!(
            err.contains("differs from its schema field"),
            "a mistyped param member must be refused, got: {err}"
        );

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
