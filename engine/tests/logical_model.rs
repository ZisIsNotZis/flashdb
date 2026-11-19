use flashdb_engine::model::{AtomicOutcome, Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
fn path() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "flashdb-model-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}
fn schema(unique: bool) -> Schema {
    let mut schema = json!({"version":1,"entities":{
        "Stock":{"fields":{"sku":{"type":"text"},"loc":{"type":"text"},"on_hand":{"type":"integer"}}},
        "Order":{"fields":{"order_no":{"type":"text"}},"unique":{"order_no":["order_no"]}}
    }});
    if unique {
        schema["entities"]["Stock"]["unique"] = json!({"sku_loc":["sku","loc"]});
    }
    serde_json::from_value(schema).unwrap()
}
fn insert(entity: &str, row: Value) -> Mutation {
    Mutation::Insert {
        entity: entity.into(),
        row: row.as_object().unwrap().clone(),
    }
}
fn stocks(db: &Database) -> Vec<Value> {
    let request:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Stock","select":["_ref","sku","loc","on_hand"],"order_by":["sku","loc"],"limit":100
    }}}})).unwrap();
    db.read(request).unwrap().blocks.remove("q").unwrap()
}

#[test]
fn optional_constraints_change_semantics_only_when_declared() {
    for unique in [false, true] {
        let dir = path();
        let mut db = Database::create(&dir, schema(unique)).unwrap();
        let rows = [
            insert("Stock", json!({"sku":"A","loc":"X","on_hand":10})),
            insert("Stock", json!({"sku":"A","loc":"X","on_hand":20})),
        ];
        let outcome = db.atomic(&rows).unwrap();
        if unique {
            assert!(matches!(outcome, AtomicOutcome::ConstraintViolation { .. }));
            assert!(stocks(&db).is_empty());
        } else {
            assert!(matches!(outcome, AtomicOutcome::Committed { .. }));
            assert_eq!(stocks(&db).len(), 2);
        }
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn multiline_guard_failure_discards_every_entitys_staged_changes() {
    let dir = path();
    let mut db = Database::create(&dir, schema(true)).unwrap();
    db.atomic(&[
        insert("Stock", json!({"sku":"A","loc":"X","on_hand":10})),
        insert("Stock", json!({"sku":"B","loc":"Y","on_hand":3})),
    ])
    .unwrap();
    let before = stocks(&db);
    let a = before[0]["_ref"].as_u64().unwrap();
    let b = before[1]["_ref"].as_u64().unwrap();
    let revision = db.revision();
    let outcome = db
        .atomic(&[
            insert("Order", json!({"order_no":"O1"})),
            Mutation::Adjust {
                entity: "Stock".into(),
                reference: a,
                field: "on_hand".into(),
                delta: -2,
                after_at_least: Some(0),
            },
            Mutation::Adjust {
                entity: "Stock".into(),
                reference: b,
                field: "on_hand".into(),
                delta: -4,
                after_at_least: Some(0),
            },
        ])
        .unwrap();
    assert_eq!(outcome, AtomicOutcome::ConditionFailed);
    assert_eq!(db.revision(), revision);
    assert_eq!(stocks(&db), before);
    // If the failed block inserted its Order, this retry would violate uniqueness.
    assert!(matches!(
        db.atomic(&[insert("Order", json!({"order_no":"O1"}))])
            .unwrap(),
        AtomicOutcome::Committed { .. }
    ));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repeated_adjustments_share_projected_state_and_survive_reopen() {
    let dir = path();
    let mut db = Database::create(&dir, schema(true)).unwrap();
    db.atomic(&[insert("Stock", json!({"sku":"A","loc":"X","on_hand":10}))])
        .unwrap();
    let reference = stocks(&db)[0]["_ref"].as_u64().unwrap();
    let changes = [
        Mutation::Adjust {
            entity: "Stock".into(),
            reference,
            field: "on_hand".into(),
            delta: -3,
            after_at_least: Some(0),
        },
        Mutation::Adjust {
            entity: "Stock".into(),
            reference,
            field: "on_hand".into(),
            delta: -5,
            after_at_least: Some(0),
        },
    ];
    assert!(matches!(
        db.atomic(&changes).unwrap(),
        AtomicOutcome::Committed { .. }
    ));
    let before = stocks(&db);
    assert_eq!(before[0]["on_hand"], 2);
    db.checkpoint().unwrap();
    drop(db);
    let db = Database::open(&dir).unwrap();
    assert_eq!(db.schema(), &schema(true));
    assert_eq!(stocks(&db), before);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn schema_validation_and_single_writer_lease_precede_storage_mutation() {
    let dir = path();
    let mut db = Database::create(&dir, schema(true)).unwrap();
    assert!(Database::open(&dir).is_err(), "a second writer is refused");
    let revision = db.revision();
    assert!(db
        .atomic(&[insert(
            "Stock",
            json!({"sku":"A","loc":"X","on_hand":"wrong type"})
        )])
        .is_err());
    assert_eq!(db.revision(), revision);
    assert!(stocks(&db).is_empty());
    drop(db);
    let db = Database::open(&dir).unwrap();
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn logical_selectors_use_projected_rows_and_reject_ambiguous_matches() {
    let dir = path();
    let mut db = Database::create(&dir, schema(true)).unwrap();
    db.atomic(&[insert("Stock", json!({"sku":"A","loc":"X","on_hand":10}))])
        .unwrap();
    let one = |delta| {
        serde_json::from_value::<Mutation>(json!({"op":"adjust_one","entity":"Stock","where":{"sku":"A","loc":"X"},"field":"on_hand","delta":delta,"after_at_least":0})).unwrap()
    };
    db.atomic(&[one(-2), one(-3)]).unwrap();
    assert_eq!(stocks(&db)[0]["on_hand"], 5);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
    let dir = path();
    let mut db = Database::create(&dir, schema(false)).unwrap();
    db.atomic(&[
        insert("Stock", json!({"sku":"A","loc":"X","on_hand":10})),
        insert("Stock", json!({"sku":"A","loc":"X","on_hand":20})),
    ])
    .unwrap();
    let before = stocks(&db);
    assert!(db.atomic(&[one(-2)]).is_err());
    assert_eq!(stocks(&db), before);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

fn read_rows(db: &Database, entity: &str, select: Value, order: Value) -> Vec<Value> {
    let request: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":entity,"select":select,"order_by":order,"limit":100
    }}}}))
    .unwrap();
    db.read(request).unwrap().blocks.remove("q").unwrap()
}

#[test]
fn one_parameterized_order_call_commits_or_runs_only_its_condition_fallback() {
    use flashdb_engine::model::AtomicRequest;
    use flashdb_engine::program::AtomicProgram;
    let dir = path();
    let definition: Schema =
        serde_json::from_str(include_str!("../../examples/place-order-schema.json")).unwrap();
    let mut db = Database::create(&dir, definition).unwrap();
    let seed: AtomicRequest =
        serde_json::from_str(include_str!("../../examples/place-order-seed.json")).unwrap();
    db.execute_atomic(&seed).unwrap();
    let mut program: AtomicProgram =
        serde_json::from_str(include_str!("../../examples/place-order.json")).unwrap();
    let first = db.execute_atomic(&program.prepare().unwrap()).unwrap();
    assert!(matches!(first.main, AtomicOutcome::Committed { .. }));
    assert!(first.on_condition_miss.is_none());
    assert_eq!(stocks(&db)[0]["on_hand"], 8);
    assert_eq!(stocks(&db)[1]["on_hand"], 0);
    let order = read_rows(
        &db,
        "Order",
        json!(["order_no", "status", "lines"]),
        json!(["order_no"]),
    );
    assert_eq!(order[0]["lines"], program.params["lines"]);
    let movements = read_rows(
        &db,
        "StockMovement",
        json!(["order_no", "line_no", "sku", "delta"]),
        json!(["order_no", "line_no"]),
    );
    assert_eq!(movements.len(), 2);
    program.params.insert("order_no".into(), json!("O5"));
    let before = stocks(&db);
    let fallback = db.execute_atomic(&program.prepare().unwrap()).unwrap();
    assert_eq!(fallback.main, AtomicOutcome::ConditionFailed);
    assert!(matches!(
        fallback.on_condition_miss,
        Some(AtomicOutcome::Committed { .. })
    ));
    assert_eq!(stocks(&db), before);
    assert_eq!(
        read_rows(
            &db,
            "StockMovement",
            json!(["order_no", "line_no", "sku", "delta"]),
            json!(["order_no", "line_no"])
        ),
        movements
    );
    let orders = read_rows(
        &db,
        "Order",
        json!(["order_no", "status", "lines"]),
        json!(["order_no"]),
    );
    assert_eq!(orders[1]["status"], "backorder");
    // A true constraint failure has no condition fallback and rolls back stock.
    program.params.insert("order_no".into(), json!("O4"));
    program
        .params
        .insert("lines".into(), json!([{"sku":"A","loc":"X","qty":1}]));
    let failed = db.execute_atomic(&program.prepare().unwrap()).unwrap();
    assert!(matches!(
        failed.main,
        AtomicOutcome::ConstraintViolation { .. }
    ));
    assert!(failed.on_condition_miss.is_none());
    assert_eq!(stocks(&db), before);
    db.checkpoint().unwrap();
    drop(db);
    let db = Database::open(&dir).unwrap();
    assert_eq!(
        read_rows(
            &db,
            "Order",
            json!(["order_no", "status", "lines"]),
            json!(["order_no"])
        ),
        orders
    );
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn program_compilation_checks_references_quantities_and_expansion_work() {
    use flashdb_engine::program::AtomicProgram;
    let mut value: Value =
        serde_json::from_str(include_str!("../../examples/place-order.json")).unwrap();
    value["params"]["lines"][0]["qty"] = json!(0);
    assert!(serde_json::from_value::<AtomicProgram>(value)
        .unwrap()
        .prepare()
        .is_err());
    let mut value: Value =
        serde_json::from_str(include_str!("../../examples/place-order.json")).unwrap();
    value["params"].as_object_mut().unwrap().remove("order_no");
    assert!(serde_json::from_value::<AtomicProgram>(value)
        .unwrap()
        .prepare()
        .is_err());
    let mut inner = json!([]);
    for _ in 0..4 {
        inner = json!([{"op":"for_each","source":{"param":"many"},"steps":inner}]);
    }
    let value = json!({"params":{"many":vec![0;1000]},"steps":inner});
    let error = serde_json::from_value::<AtomicProgram>(value)
        .unwrap()
        .prepare()
        .unwrap_err();
    assert!(error.to_string().contains("work budget"));
}

#[test]
fn general_reads_reuse_complete_composite_candidate_keys() {
    use flashdb_engine::engine::Engine;
    use flashdb_engine::query::ReadPlan;
    let dir = path();
    let mut definition = schema(true);
    definition.entities.insert(
        "Source".into(),
        serde_json::from_value(json!({"fields":{"sku":{"type":"text"},"loc":{"type":"text"}}}))
            .unwrap(),
    );
    let mut db = Database::create(&dir, definition.clone()).unwrap();
    let mut rows = Vec::new();
    for i in 0..50 {
        for loc in ["X", "Y"] {
            rows.push(insert(
                "Stock",
                json!({"sku":format!("S{i:02}"),"loc":loc,"on_hand":10}),
            ));
        }
    }
    rows.push(insert("Source", json!({"sku":"S01","loc":"X"})));
    rows.push(insert("Source", json!({"sku":"S02","loc":"Y"})));
    db.atomic(&rows).unwrap();
    let request:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{
        "source":{"find":{"entity":"Source","select":["sku","loc"],"order_by":["sku","loc"],"limit":10}},
        "stock":{"needs":["source"],"find":{"entity":"Stock","join":{"from":"source","on":{"sku":"sku","loc":"loc"}},"select":["sku","loc","on_hand"],"order_by":["sku","loc"],"limit":10}}
    }})).unwrap();
    let indexed = db.read(request.clone()).unwrap();
    assert_eq!(indexed.blocks["stock"].len(), 2);
    assert_eq!(indexed.work["stock"].rows_examined, 2);
    assert_eq!(indexed.work["stock"].access_path, "unique");
    drop(db);
    // Keep the indexed side on the normal pager. The independent plain-scan
    // oracle explicitly uses the legacy raw reader instead of assuming the
    // normal instance contains a WAL. Both fixtures receive identical rows.
    let oracle_dir = dir.join("scan-oracle");
    let mut oracle = Database::create_with_backend(
        &oracle_dir,
        definition,
        flashdb_engine::storage::StorageBackend::Legacy,
    )
    .unwrap();
    oracle.atomic(&rows).unwrap();
    drop(oracle);
    let raw = Engine::open_discover(&oracle_dir).unwrap();
    let scanned = ReadPlan::prepare(request).unwrap().execute(&raw).unwrap();
    assert_eq!(indexed.blocks, scanned.blocks);
    assert_eq!(scanned.work["stock"].rows_examined, 100);
    drop(raw);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nullable_unique_predicates_do_not_claim_a_complete_single_row_probe() {
    let dir = path();
    let definition:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"code":{"type":"text","nullable":true},"n":{"type":"integer"}},"unique":{"code":["code"]}}}})).unwrap();
    let mut db = Database::create(&dir, definition).unwrap();
    db.atomic(&[
        insert("E", json!({"code":null,"n":1})),
        insert("E", json!({"code":null,"n":2})),
    ])
    .unwrap();
    let request:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","where":{"code":{"value":null}},"select":["code","n"],"order_by":["n"],"limit":10}}}})).unwrap();
    let result = db.read(request).unwrap();
    assert_eq!(result.blocks["q"].len(), 2);
    assert_eq!(result.work["q"].access_path, "scan");
    let request:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","where":{"n":{"value":"wrong type"}},"select":["n"],"order_by":["n"],"limit":10}}}})).unwrap();
    assert!(db.read(request).is_err());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ready_batches_preserve_sequential_results_with_bounded_durability_groups() {
    use flashdb_engine::model::AtomicRequest;
    let first = path();
    let second = path();
    let mut grouped = Database::create(&first, schema(true)).unwrap();
    let mut sequential = Database::create(&second, schema(true)).unwrap();
    let seed = [insert("Stock", json!({"sku":"A","loc":"X","on_hand":100}))];
    grouped.atomic(&seed).unwrap();
    sequential.atomic(&seed).unwrap();
    let request:AtomicRequest=serde_json::from_value(json!({"mutations":[{"op":"adjust_one","entity":"Stock","where":{"sku":"A","loc":"X"},"field":"on_hand","delta":-1,"after_at_least":0}],"returning":{"version":1,"blocks":{"stock":{"find":{"entity":"Stock","select":["on_hand"],"order_by":["on_hand"],"limit":10}}}}})).unwrap();
    let requests = vec![request; 40];
    let expected: Vec<_> = requests
        .iter()
        .map(|request| sequential.execute_atomic(request).unwrap())
        .collect();
    let result = grouped.execute_batch(&requests).unwrap();
    assert_eq!(result.requests, expected);
    assert_eq!(result.durability_groups, 3);
    assert_eq!(
        result.requests[0].returned.as_ref().unwrap()["stock"][0]["on_hand"],
        99
    );
    assert_eq!(
        result.requests[39].returned.as_ref().unwrap()["stock"][0]["on_hand"],
        60
    );
    assert_eq!(stocks(&grouped), stocks(&sequential));
    assert_eq!(stocks(&grouped)[0]["on_hand"], 60);
    grouped.checkpoint().unwrap();
    grouped.checkpoint().unwrap();
    drop(grouped);
    let reopened = Database::open(&first).unwrap();
    assert_eq!(stocks(&reopened), stocks(&sequential));
    drop(reopened);
    drop(sequential);
    std::fs::remove_dir_all(first).unwrap();
    std::fs::remove_dir_all(second).unwrap();
}

#[test]
fn batch_input_errors_are_rejected_before_any_commit_without_poisoning() {
    use flashdb_engine::model::AtomicRequest;
    let dir = path();
    let mut db = Database::create(&dir, schema(true)).unwrap();
    let revision = db.revision();
    let valid = AtomicRequest {
        mutations: vec![insert("Stock", json!({"sku":"A","loc":"X","on_hand":10}))],
        on_condition_miss: None,
        returning: None,
    };
    let bad = AtomicRequest {
        mutations: vec![insert(
            "Stock",
            json!({"sku":"B","loc":"Y","on_hand":"bad"}),
        )],
        on_condition_miss: None,
        returning: None,
    };
    let failure = db.execute_batch(&[valid, bad]).unwrap_err();
    assert_eq!(failure.unacknowledged_from, 0);
    assert!(!failure.requires_reopen);
    assert_eq!(db.revision(), revision);
    assert!(stocks(&db).is_empty());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn runtime_batch_failure_reports_only_the_durable_prefix_and_requires_reopen() {
    use flashdb_engine::model::AtomicRequest;
    let dir = path();
    let definition:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"id":{"type":"integer"},"n":{"type":"integer"},"payload":{"type":"text"}}}}})).unwrap();
    let mut db = Database::create(&dir, definition).unwrap();
    let mut references = Vec::new();
    for id in 0..145 {
        let result = db
            .atomic(&[insert(
                "E",
                json!({"id":id,"n":0,"payload":"x".repeat(62_000)}),
            )])
            .unwrap();
        let AtomicOutcome::Committed { inserted, .. } = result else {
            panic!("seed")
        };
        references.push(inserted[0]);
    }
    let adjust = |reference| Mutation::Adjust {
        entity: "E".into(),
        reference,
        field: "n".into(),
        delta: 1,
        after_at_least: None,
    };
    let one = AtomicRequest {
        mutations: vec![adjust(references[0])],
        on_condition_miss: None,
        returning: None,
    };
    let mut requests = vec![one; 16];
    requests.push(AtomicRequest {
        mutations: references
            .iter()
            .map(|reference| adjust(*reference))
            .collect(),
        on_condition_miss: None,
        returning: None,
    });
    let failure = db.execute_batch(&requests).unwrap_err();
    assert_eq!(failure.durable.len(), 16);
    assert_eq!(failure.unacknowledged_from, 16);
    assert!(failure.requires_reopen);
    assert!(failure.source.to_string().contains("8 MiB"));
    let read:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","select":["id","n"],"order_by":["id"],"limit":1000}}}})).unwrap();
    assert!(db.read(read.clone()).is_err());
    drop(db);
    let db = Database::open(&dir).unwrap();
    let rows = &db.read(read).unwrap().blocks["q"];
    assert_eq!(rows[0]["n"], 16);
    assert!(rows[1..].iter().all(|row| row["n"] == 0));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn returning_is_validated_before_writes_and_reports_committed_output_overflow() {
    use flashdb_engine::model::AtomicRequest;
    let dir = path();
    let definition:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"id":{"type":"integer"},"payload":{"type":"text"}}}}})).unwrap();
    let mut db = Database::create(&dir, definition).unwrap();
    let mut request:AtomicRequest=serde_json::from_value(json!({"mutations":[{"op":"insert","entity":"E","row":{"id":0,"payload":"seed"}}],"returning":{"version":1,"blocks":{"rows":{"find":{"entity":"E","select":["missing"],"order_by":["id"],"limit":1000}}}}})).unwrap();
    let revision = db.revision();
    assert!(db.execute_atomic(&request).is_err());
    assert_eq!(db.revision(), revision);
    for id in 0..70 {
        db.atomic(&[insert("E", json!({"id":id,"payload":"x".repeat(62_000)}))])
            .unwrap();
    }
    request
        .returning
        .as_mut()
        .unwrap()
        .blocks
        .get_mut("rows")
        .unwrap()
        .find
        .select = vec!["payload".into()];
    let result = db.execute_atomic(&request).unwrap();
    assert!(matches!(result.main, AtomicOutcome::Committed { .. }));
    assert!(result.returned.is_none());
    assert!(!result.read_error.unwrap().requires_reopen);
    let read:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"count":{"find":{"entity":"E","select":["id"],"order_by":["id"],"limit":1000}}}})).unwrap();
    let result = db.read(read).unwrap();
    assert_eq!(result.blocks["count"].len(), 71);
    assert_eq!(
        result.encoded_result_bytes,
        serde_json::to_vec(&result.blocks).unwrap().len()
    );
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn batch_returned_data_is_bounded_without_hiding_write_outcomes() {
    use flashdb_engine::model::AtomicRequest;
    let dir = path();
    let definition:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"id":{"type":"integer"},"payload":{"type":"text"}}}}})).unwrap();
    let mut db = Database::create(&dir, definition).unwrap();
    for id in 0..50 {
        db.atomic(&[insert("E", json!({"id":id,"payload":"x".repeat(60_000)}))])
            .unwrap();
    }
    let request:AtomicRequest=serde_json::from_value(json!({"mutations":[{"op":"adjust_one","entity":"E","where":{"id":0},"field":"id","delta":0}],"returning":{"version":1,"blocks":{"rows":{"find":{"entity":"E","select":["payload"],"order_by":["id"],"limit":1000}}}}})).unwrap();
    let result = db.execute_batch(&vec![request; 8]).unwrap();
    assert!(result.requests[..5].iter().all(|r| r.returned.is_some()));
    assert!(result.requests[5..]
        .iter()
        .all(|r| r.returned.is_none() && !r.read_error.as_ref().unwrap().requires_reopen));
    assert!(result
        .requests
        .iter()
        .all(|r| matches!(r.main, AtomicOutcome::Unchanged { .. })));
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn automatic_maintenance_runs_between_groups_and_recovers_every_acknowledged_row() {
    use flashdb_engine::model::AtomicRequest;
    let dir = path();
    let definition:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"},"payload":{"type":"text"}},"unique":{"n":["n"]}}}})).unwrap();
    let mut db = Database::create_with_backend(
        &dir,
        definition,
        flashdb_engine::storage::StorageBackend::Legacy,
    )
    .unwrap();
    db.configure_checkpoint_bytes(65_536).unwrap();
    let requests: Vec<_> = (0..40)
        .map(|n| AtomicRequest {
            mutations: vec![insert("E", json!({"n":n,"payload":"x".repeat(4100)}))],
            on_condition_miss: None,
            returning: None,
        })
        .collect();
    let result = db.execute_batch(&requests).unwrap();
    assert!(result
        .requests
        .iter()
        .all(|r| matches!(r.main, AtomicOutcome::Committed { .. })));
    assert_eq!(result.durability_groups, 3);
    let stats = db.maintenance_stats();
    assert_eq!(stats.checkpoints, 2);
    assert_eq!(stats.rotations, 2);
    assert!(stats.retained_wal_bytes < 65_536);
    let q:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","select":["n"],"order_by":["n"],"limit":1000}}}})).unwrap();
    let expected = db.read(q.clone()).unwrap().blocks;
    assert_eq!(expected["q"].len(), 40);
    // A crash leftover at the conventional next name must remain untouched.
    let orphan = dir.join(format!("checkpoint-{}-0.tile", db.revision()));
    std::fs::write(&orphan, b"unpublished orphan").unwrap();
    db.checkpoint().unwrap();
    assert_eq!(std::fs::read(&orphan).unwrap(), b"unpublished orphan");
    drop(db);
    let mut db = Database::open(&dir).unwrap();
    assert_eq!(db.read(q.clone()).unwrap().blocks, expected);
    let revision = db.revision();
    assert!(matches!(
        db.atomic(&[insert("E", json!({"n":0,"payload":"duplicate"}))])
            .unwrap(),
        AtomicOutcome::ConstraintViolation { .. }
    ));
    assert_eq!(db.revision(), revision);
    assert_eq!(db.read(q).unwrap().blocks, expected);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn maintenance_failure_precedes_new_business_writes_and_preserves_prior_acks() {
    use flashdb_engine::model::AtomicRequest;
    let dir = path();
    let definition:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"},"payload":{"type":"text"}}}}})).unwrap();
    let mut db = Database::create_with_backend(
        &dir,
        definition,
        flashdb_engine::storage::StorageBackend::Legacy,
    )
    .unwrap();
    db.configure_checkpoint_bytes(65_536).unwrap();
    let requests: Vec<_> = (0..16)
        .map(|n| AtomicRequest {
            mutations: vec![insert("E", json!({"n":n,"payload":"x".repeat(4400)}))],
            on_condition_miss: None,
            returning: None,
        })
        .collect();
    db.execute_batch(&requests).unwrap();
    let revision = db.revision();
    // An owned empty directory deterministically blocks creation of the first
    // manifest, without permissions tricks or changing any external directory.
    let obstruction = dir.join("manifest");
    std::fs::create_dir(&obstruction).unwrap();
    let error = db
        .atomic(&[insert("E", json!({"n":999,"payload":"new"}))])
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("no request in that group was applied"));
    assert_eq!(db.revision(), revision);
    let q:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","select":["n"],"order_by":["n"],"limit":1000}}}})).unwrap();
    assert!(db.read(q.clone()).is_err());
    drop(db);
    std::fs::remove_dir(&obstruction).unwrap();
    let mut db = Database::open(&dir).unwrap();
    assert_eq!(db.read(q.clone()).unwrap().blocks["q"].len(), 16);
    db.configure_checkpoint_bytes(65_536).unwrap();
    assert!(matches!(
        db.atomic(&[insert("E", json!({"n":999,"payload":"new"}))])
            .unwrap(),
        AtomicOutcome::Committed { .. }
    ));
    assert_eq!(db.read(q).unwrap().blocks["q"].len(), 17);
    assert_eq!(db.maintenance_stats().rotations, 1);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
