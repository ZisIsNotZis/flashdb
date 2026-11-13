use flashdb_engine::model::{AtomicOutcome, Database, Schema};
use flashdb_engine::program::AtomicInput;
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "flashdb-stateful-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}
fn setup(backend: StorageBackend) -> (std::path::PathBuf, Database) {
    let path = path();
    let schema: Schema = serde_json::from_str(include_str!(
        "../../examples/server-priced-order-schema.json"
    ))
    .unwrap();
    let mut db = Database::create_with_backend(&path, schema, backend).unwrap();
    let seed =
        serde_json::from_str(include_str!("../../examples/server-priced-order-seed.json")).unwrap();
    db.execute_input(&seed).unwrap();
    (path, db)
}
fn program() -> Value {
    serde_json::from_str(include_str!("../../examples/server-priced-order.json")).unwrap()
}
fn input(value: Value) -> AtomicInput {
    serde_json::from_value(value).unwrap()
}
fn cancel() -> Value {
    serde_json::from_str(include_str!("../../examples/cancel-priced-order.json")).unwrap()
}

#[test]
fn cancel_uses_complete_stored_lines_and_restores_repeated_stock_keys_atomically() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        db.execute_input(&input(program())).unwrap();
        let revision = db.revision();
        let result = db.execute_input(&input(cancel())).unwrap();
        assert!(matches!(result.main, AtomicOutcome::Committed { .. }));
        assert_eq!(db.revision(), revision + 1);
        let returned = result.returned.unwrap();
        assert!(returned["order"].is_empty());
        assert!(returned["lines"].is_empty());
        assert_eq!(
            returned["products"],
            vec![json!({"sku":"A","stock":10}), json!({"sku":"B","stock":20})]
        );
        drop(db);
        let mut db = Database::open(&path).unwrap();
        assert!(rows(&db, "Order", json!(["order_no"])).is_empty());
        assert!(rows(&db, "Line", json!(["sku"])).is_empty());
        assert_eq!(
            db.execute_input(&input(cancel())).unwrap().main,
            AtomicOutcome::ConditionFailed
        );
        // Reverse references and unique entries were removed with their rows.
        db.execute_input(&input(program())).unwrap();
        db.execute_input(&input(cancel())).unwrap();
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn complete_set_bound_failure_discards_earlier_writes_and_never_takes_fallback() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        db.execute_input(&input(program())).unwrap();
        let revision = db.revision();
        let mut request = cancel();
        request["steps"][1]["max_rows"] = json!(2);
        request["steps"].as_array_mut().unwrap().insert(0,json!({"op":"adjust_one","entity":"Product","where":{"sku":{"value":"A"}},"field":"stock","delta":{"value":100}}));
        request["on_condition_miss"] = program()["on_condition_miss"].clone();
        let error = db.execute_input(&input(request)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("max_rows"));
        assert_eq!(db.revision(), revision);
        assert_eq!(
            rows(&db, "Product", json!(["stock"])),
            vec![json!({"stock":7}), json!({"stock":17})]
        );
        assert_eq!(rows(&db, "Line", json!(["sku"])).len(), 3);
        assert!(rows(&db, "Rejected", json!(["order_no"])).is_empty());
        db.execute_input(&input(cancel())).unwrap();
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn stored_set_sees_staged_insert_replace_delete_without_publishing_a_partial_order() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let mut combined = program();
        let cancellation = cancel();
        combined["steps"]
            .as_array_mut()
            .unwrap()
            .extend(cancellation["steps"].as_array().unwrap().clone());
        combined["returning"] = cancellation["returning"].clone();
        let revision = db.revision();
        let result = db.execute_input(&input(combined)).unwrap();
        assert!(matches!(result.main, AtomicOutcome::Unchanged { .. }));
        assert_eq!(db.revision(), revision);
        assert_eq!(
            result.returned.unwrap()["products"],
            vec![json!({"sku":"A","stock":10}), json!({"sku":"B","stock":20})]
        );
        // Scan the same overlay after a replacement and a deletion. The old
        // version must neither survive nor duplicate the replacement.
        let request = input(json!({"steps":[
            {"op":"replace_one","entity":"Product","where":{"sku":{"value":"A"}},"row":{"sku":{"value":"A"},"price":{"value":125},"stock":{"value":42}}},
            {"op":"delete_one","entity":"Product","where":{"sku":{"value":"B"}}},
            {"op":"read_many","entity":"Product","select":["_ref","stock"],"order_by":["stock"],"max_rows":1,"bind":"products"},
            {"op":"for_each","source":{"var":"products"},"steps":[{"op":"adjust","entity":"Product","reference":{"item":"/_ref"},"field":"stock","delta":{"item":"/stock"}}]}
        ]}));
        db.execute_input(&request).unwrap();
        assert_eq!(
            rows(&db, "Product", json!(["sku", "stock"])),
            vec![json!({"sku":"A","stock":84})]
        );
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn cancellation_missing_product_or_overflow_rolls_back_prior_line_effects() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        for overflow in [false, true] {
            let (path, mut db) = setup(backend);
            db.execute_input(&input(program())).unwrap();
            let change = if overflow {
                json!({"op":"replace_one","entity":"Product","where":{"sku":{"value":"B"}},"row":{"sku":{"value":"B"},"price":{"value":240},"stock":{"value":i64::MAX}}})
            } else {
                json!({"op":"delete_one","entity":"Product","where":{"sku":{"value":"B"}}})
            };
            db.execute_input(&input(json!({"steps":[change]}))).unwrap();
            let revision = db.revision();
            let outcome = db.execute_input(&input(cancel()));
            if overflow {
                assert!(outcome.unwrap_err().to_string().contains("overflow"));
            } else {
                assert_eq!(outcome.unwrap().main, AtomicOutcome::ConditionFailed);
            }
            assert_eq!(db.revision(), revision);
            assert_eq!(
                rows(&db, "Product", json!(["sku", "stock"]))[0],
                json!({"sku":"A","stock":7})
            );
            assert_eq!(rows(&db, "Line", json!(["sku"])).len(), 3);
            assert_eq!(
                rows(&db, "Order", json!(["total"])),
                vec![json!({"total":1095})]
            );
            drop(db);
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
fn rows(db: &Database, entity: &str, select: Value) -> Vec<Value> {
    let request:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":entity,"select":select,"order_by":["_ref"],"limit":1000}}}})).unwrap();
    db.read(request).unwrap().blocks.remove("q").unwrap()
}

#[test]
fn stored_prices_repeated_stock_keys_inserted_identity_and_total_are_one_intent() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let before = db.revision();
        let execution = db.execute_input(&input(program())).unwrap();
        assert!(matches!(execution.main, AtomicOutcome::Committed { .. }));
        assert_eq!(db.revision(), before + 1);
        let returned = execution.returned.unwrap();
        assert_eq!(returned["order"][0]["total"], 1095);
        assert_eq!(
            returned["lines"],
            vec![
                json!({"line_no":0,"sku":"A","qty":2,"unit_price":125,"total":250}),
                json!({"line_no":1,"sku":"B","qty":3,"unit_price":240,"total":720}),
                json!({"line_no":2,"sku":"A","qty":1,"unit_price":125,"total":125})
            ]
        );
        assert_eq!(
            rows(&db, "Product", json!(["sku", "stock"])),
            vec![json!({"sku":"A","stock":7}), json!({"sku":"B","stock":17})]
        );
        let order_reference = returned["order"][0]["_ref"].clone();
        assert!(rows(&db, "Line", json!(["order_ref"]))
            .iter()
            .all(|row| row["order_ref"] == order_reference));
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(
            rows(&db, "Order", json!(["total"])),
            vec![json!({"total":1095})]
        );
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn condition_failure_discards_all_private_writes_and_fallback_reads_original_state() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let mut request = program();
        request["params"]["lines"][1]["qty"] = json!(100);
        let before = db.revision();
        let result = db.execute_input(&input(request)).unwrap();
        assert_eq!(result.main, AtomicOutcome::ConditionFailed);
        assert!(matches!(
            result.on_condition_miss,
            Some(AtomicOutcome::Committed { .. })
        ));
        assert_eq!(db.revision(), before + 1);
        assert!(rows(&db, "Order", json!(["order_no"])).is_empty());
        assert!(rows(&db, "Line", json!(["sku"])).is_empty());
        assert_eq!(
            rows(&db, "Rejected", json!(["stock_seen"])),
            vec![json!({"stock_seen":10})]
        );
        assert_eq!(
            rows(&db, "Product", json!(["stock"])),
            vec![json!({"stock":10}), json!({"stock":20})]
        );
        // A fresh successful intent remains usable after the expected miss.
        db.execute_input(&input(program())).unwrap();
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn arithmetic_and_ambiguous_selector_errors_publish_nothing_and_never_take_fallback() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let mut request = program();
        request["steps"][2]["steps"][1]["value"] =
            json!({"multiply":[{"value":i64::MAX},{"value":2}]});
        let before = db.revision();
        let error = db.execute_input(&input(request)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("overflow"));
        assert_eq!(db.revision(), before);
        assert!(rows(&db, "Order", json!(["total"])).is_empty());
        assert!(rows(&db, "Rejected", json!(["order_no"])).is_empty());
        // Two staged rows may temporarily share a key, but a read_one then
        // cannot silently choose one before the final-net constraint check.
        let request = input(json!({"steps":[
            {"op":"insert","entity":"Order","row":{"order_no":{"value":"same"},"total":{"value":1}}},
            {"op":"insert","entity":"Order","row":{"order_no":{"value":"same"},"total":{"value":2}}},
            {"op":"read_one","entity":"Order","where":{"order_no":{"value":"same"}},"select":["total"],"bind":"ambiguous"}
        ]}));
        assert!(db
            .execute_input(&request)
            .unwrap_err()
            .to_string()
            .contains("ambiguous"));
        assert_eq!(db.revision(), before);
        assert!(matches!(
            db.execute_input(&input(program())).unwrap().main,
            AtomicOutcome::Committed { .. }
        ));
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn ready_programs_share_durability_but_keep_individual_final_net_constraints() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let mut second = program();
        second["params"]["order_no"] = json!("O-2");
        let result = db
            .execute_inputs(&[input(program()), input(program()), input(second)])
            .unwrap();
        assert_eq!(result.requests.len(), 3);
        assert_eq!(result.durability_groups, 1);
        assert!(matches!(
            result.requests[0].main,
            AtomicOutcome::Committed { .. }
        ));
        assert!(matches!(
            result.requests[1].main,
            AtomicOutcome::ConstraintViolation { .. }
        ));
        assert!(result.requests[1].on_condition_miss.is_none());
        assert!(matches!(
            result.requests[2].main,
            AtomicOutcome::Committed { .. }
        ));
        assert_eq!(rows(&db, "Order", json!(["order_no"])).len(), 2);
        assert_eq!(
            rows(&db, "Product", json!(["stock"])),
            vec![json!({"stock":4}), json!({"stock":14})]
        );
        drop(db);
        let db = Database::open(&path).unwrap();
        assert_eq!(rows(&db, "Line", json!(["sku"])).len(), 6);
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn batch_preflight_validates_later_program_shapes_before_any_request_commits() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let mut broken = program();
        broken["on_condition_miss"][1]["entity"] = json!("Unknown");
        let before = db.revision();
        let failure = db
            .execute_inputs(&[input(program()), input(broken)])
            .unwrap_err();
        assert!(failure.durable.is_empty());
        assert_eq!(failure.unacknowledged_from, 0);
        assert!(!failure.requires_reopen);
        assert_eq!(db.revision(), before);
        assert!(rows(&db, "Order", json!(["total"])).is_empty());
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn one_row_identity_selectors_see_private_inserts_and_check_every_remaining_predicate() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (path, mut db) = setup(backend);
        let program = |expected| {
            input(json!({"steps":[
                {"op":"insert","entity":"Order","row":{"order_no":{"value":"bound"},"total":{"value":7}},"bind":"identity"},
                {"op":"read_one","entity":"Order","where":{"_ref":{"var":"identity"},"order_no":{"value":expected}},"select":["total","_ref"],"bind":"found"},
                {"op":"adjust_one","entity":"Order","where":{"_ref":{"var":"found","path":"/_ref"}},"field":"total","delta":{"var":"found","path":"/total"}}
            ]}))
        };
        let revision = db.revision();
        assert_eq!(
            db.execute_input(&program("different")).unwrap().main,
            AtomicOutcome::ConditionFailed
        );
        assert_eq!(db.revision(), revision);
        assert!(rows(&db, "Order", json!(["total"])).is_empty());
        assert!(matches!(
            db.execute_input(&program("bound")).unwrap().main,
            AtomicOutcome::Committed { .. }
        ));
        assert_eq!(
            rows(&db, "Order", json!(["total"])),
            vec![json!({"total":14})]
        );
        drop(db);
        std::fs::remove_dir_all(path).unwrap();
    }
}
