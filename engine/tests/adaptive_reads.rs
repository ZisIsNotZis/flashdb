use flashdb_engine::model::{AtomicOutcome, Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

fn setup() -> (std::path::PathBuf, Database) {
    let path = std::env::temp_dir().join(format!(
        "flashdb-adaptive-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let schema: Schema = serde_json::from_value(json!({"version":1,"entities":{
        "Child":{"fields":{"group":{"type":"text","nullable":true},"loc":{"type":"text"},"n":{"type":"integer"}}},
        "Parent":{"fields":{"group":{"type":"text","nullable":true},"loc":{"type":"text"}}}
    }})).unwrap();
    let mut db = Database::create(&path, schema).unwrap();
    // This suite isolates RAM learning on the ordinary default pager.
    db.configure_disk_adaptation(false);
    let rows: Vec<_> = (0..200)
        .map(|n| {
            insert(
                "Child",
                json!({"group":format!("G{}",n%20),"loc":if n%2==0 {"X"} else {"Y"},"n":n}),
            )
        })
        .chain([
            insert("Parent", json!({"group":"G0","loc":"X"})),
            insert("Parent", json!({"group":"G1","loc":"Y"})),
        ])
        .collect();
    db.atomic(&rows).unwrap();
    (path, db)
}
fn insert(entity: &str, row: Value) -> Mutation {
    Mutation::Insert {
        entity: entity.into(),
        row: row.as_object().unwrap().clone(),
    }
}
fn query(group: Value) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"params":{"group":group},"blocks":{"q":{"find":{"entity":"Child","where":{"group":{"param":"group"}},"select":["_ref","group","loc","n"],"order_by":["n"],"limit":1000}}}})).unwrap()
}
fn warm(db: &Database, query: &ReadRequest) {
    for _ in 0..4 {
        assert_eq!(
            db.read(query.clone()).unwrap().work["q"].access_path,
            "scan"
        );
    }
}

#[test]
fn repeated_selective_reads_learn_complete_nonunique_paths_and_maintain_every_change() {
    let (dir, mut db) = setup();
    let q = query(json!("G0"));
    let expected = db.read(q.clone()).unwrap().blocks;
    // Four scans in total admit and collect a complete representation in the
    // fourth existing scan. There is no hidden extra full-data build pass.
    for _ in 0..3 {
        db.read(q.clone()).unwrap();
    }
    let result = db.read(q.clone()).unwrap();
    assert_eq!(result.blocks, expected);
    assert_eq!(result.work["q"].access_path, "learned_secondary");
    assert_eq!(result.work["q"].rows_examined, 10);
    assert_eq!(db.adaptation_stats().rows_collected, 200);
    let reference = result.blocks["q"][0]["_ref"].as_u64().unwrap();
    let removed = result.blocks["q"][1]["_ref"].as_u64().unwrap();
    db.atomic(&[
        Mutation::Replace {
            entity: "Child".into(),
            reference,
            row: json!({"group":"other","loc":"Z","n":900})
                .as_object()
                .unwrap()
                .clone(),
        },
        Mutation::Delete {
            entity: "Child".into(),
            reference: removed,
        },
        insert("Child", json!({"group":"G0","loc":"X","n":901})),
        insert("Child", json!({"group":null,"loc":"X","n":902})),
    ])
    .unwrap();
    assert_eq!(db.read(q.clone()).unwrap().blocks["q"].len(), 9);
    let nulls = db.read(query(Value::Null)).unwrap();
    assert_eq!(nulls.work["q"].access_path, "learned_secondary");
    assert_eq!(nulls.blocks["q"][0]["n"], 902);
    let csn = db.revision();
    assert_eq!(
        db.atomic(&[Mutation::Adjust {
            entity: "Child".into(),
            reference,
            field: "n".into(),
            delta: -1000,
            after_at_least: Some(0)
        }])
        .unwrap(),
        AtomicOutcome::ConditionFailed
    );
    assert_eq!(db.revision(), csn);
    db.checkpoint().unwrap();
    let learned = db.read(q.clone()).unwrap();
    assert_eq!(learned.work["q"].access_path, "learned_secondary");
    let stats = db.adaptation_stats();
    assert_eq!(stats.maintenance_rows_considered, 4);
    assert_eq!(stats.maintenance_entries_changed, 5);
    assert!(stats.charged_bytes <= stats.budget_bytes);
    db.configure_adaptation(false, 0);
    let scanned = db.read(q.clone()).unwrap();
    assert_eq!(scanned.blocks, learned.blocks);
    assert_eq!(scanned.work["q"].rows_examined, 201);
    drop(db);
    let db = Database::open(&dir).unwrap();
    db.configure_disk_adaptation(false);
    let reopened = db.read(q).unwrap();
    assert_eq!(reopened.blocks, learned.blocks);
    assert_eq!(reopened.work["q"].access_path, "scan");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn learned_composite_associations_preserve_same_parent_row_and_complete_empty_results() {
    let (dir, mut db) = setup();
    // A wrong independent-IN implementation would admit both crossed rows.
    db.atomic(&[
        insert("Child", json!({"group":"G0","loc":"Y","n":1000})),
        insert("Child", json!({"group":"G1","loc":"X","n":1001})),
    ])
    .unwrap();
    let q:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{
        "p":{"find":{"entity":"Parent","select":["group","loc"],"order_by":["group"],"limit":10}},
        "q":{"needs":["p"],"find":{"entity":"Child","join":{"from":"p","on":{"group":"group","loc":"loc"}},"select":["group","loc","n"],"order_by":["n"],"limit":1000}}
    }})).unwrap();
    let expected = db.read(q.clone()).unwrap().blocks;
    for _ in 0..3 {
        db.read(q.clone()).unwrap();
    }
    let learned = db.read(q).unwrap();
    assert_eq!(learned.blocks, expected);
    assert_eq!(learned.blocks["q"].len(), 20);
    assert_eq!(learned.work["q"].rows_examined, 20);
    assert_eq!(learned.work["q"].access_path, "learned_secondary");
    // The composite representation is not an index for just its first column.
    assert_eq!(
        db.read(query(json!("absent"))).unwrap().work["q"].access_path,
        "scan"
    );
    let simple = query(json!("absent"));
    for _ in 0..3 {
        assert_eq!(
            db.read(simple.clone()).unwrap().work["q"].access_path,
            "scan"
        );
    }
    let empty = db.read(simple).unwrap();
    assert!(empty.blocks["q"].is_empty());
    assert_eq!(empty.work["q"].rows_examined, 0);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn budget_refusal_and_policy_off_always_use_the_authoritative_scan() {
    let (dir, db) = setup();
    db.configure_adaptation(true, 200);
    db.configure_disk_adaptation(false);
    let q = query(json!("G0"));
    warm(&db, &q);
    let result = db.read(q.clone()).unwrap();
    assert_eq!(result.work["q"].access_path, "scan");
    assert_eq!(result.blocks["q"].len(), 10);
    assert_eq!(db.adaptation_stats().representations, 0);
    assert_eq!(db.adaptation_stats().rejected_builds, 1);
    assert_eq!(db.adaptation_stats().charged_bytes, 0);
    db.configure_adaptation(false, 1024 * 1024);
    for _ in 0..6 {
        db.read(q.clone()).unwrap();
    }
    assert_eq!(db.adaptation_stats().observed_patterns, 0);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn write_growth_evicts_an_over_budget_representation_as_a_whole() {
    let (dir, mut db) = setup();
    db.configure_adaptation(true, 40_000);
    db.configure_disk_adaptation(false);
    let q = query(json!("G0"));
    warm(&db, &q);
    assert_eq!(db.adaptation_stats().representations, 1);
    let rows: Vec<_> = (200..300)
        .map(|n| {
            insert(
                "Child",
                json!({"group":format!("G{}",n%20),"loc":"X","n":n}),
            )
        })
        .collect();
    db.atomic(&rows).unwrap();
    let stats = db.adaptation_stats();
    assert_eq!(stats.representations, 0);
    assert_eq!(stats.charged_bytes, 0);
    assert_eq!(stats.evictions, 1);
    let result = db.read(q).unwrap();
    assert_eq!(result.work["q"].access_path, "scan");
    assert_eq!(result.blocks["q"].len(), 15);
    assert_eq!(result.work["q"].rows_examined, 300);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn broad_repeated_reads_do_not_admit_an_unselective_representation() {
    let (dir, db) = setup();
    let q:ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"Child","where":{"loc":{"value":"X"}},"select":["n"],"order_by":["n"],"limit":1000}}}})).unwrap();
    for _ in 0..12 {
        assert_eq!(db.read(q.clone()).unwrap().work["q"].access_path, "scan");
    }
    assert_eq!(db.adaptation_stats().successful_builds, 0);
    assert_eq!(db.adaptation_stats().rows_collected, 0);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn changing_access_shapes_replace_old_representations_within_the_slot_budget() {
    let (dir, db) = setup();
    let mut last = None;
    for fields in [
        vec!["group"],
        vec!["n"],
        vec!["group", "loc"],
        vec!["group", "n"],
        vec!["loc", "n"],
        vec!["group", "loc", "n"],
    ] {
        let values = json!({"group":"G0","loc":"X","n":0});
        let predicates: serde_json::Map<_, _> = fields
            .iter()
            .map(|field| ((*field).into(), json!({"value":values[field]})))
            .collect();
        let q:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"Child","where":predicates,"select":["n"],"order_by":["n"],"limit":1000}}}})).unwrap();
        warm(&db, &q);
        assert_eq!(
            db.read(q.clone()).unwrap().work["q"].access_path,
            "learned_secondary"
        );
        assert!(db.adaptation_stats().representations <= 4);
        last = Some(q);
    }
    let stats = db.adaptation_stats();
    assert_eq!(stats.successful_builds, 6);
    assert_eq!(stats.representations, 4);
    assert_eq!(stats.evictions, 2);
    assert_eq!(
        db.read(last.unwrap()).unwrap().blocks["q"],
        vec![json!({"n":0})]
    );
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_read_charges_collection_work_without_publishing_a_partial_path() {
    let dir = std::env::temp_dir().join(format!(
        "flashdb-adaptive-error-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let schema:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"},"k":{"type":"text"},"payload":{"type":"text"}}}}})).unwrap();
    let mut db = Database::create(&dir, schema).unwrap();
    // This suite isolates RAM learning on the ordinary default pager.
    db.configure_disk_adaptation(false);
    for n in 0..320 {
        db.atomic(&[insert(
            "E",
            json!({"n":n,"k":if n<70 {"hot"} else {"cold"},"payload":"x".repeat(61_000)}),
        )])
        .unwrap();
    }
    let mut q:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","where":{"k":{"value":"hot"}},"select":["n"],"order_by":["n"],"limit":1000}}}})).unwrap();
    for _ in 0..3 {
        db.read(q.clone()).unwrap();
    }
    q.blocks.get_mut("q").unwrap().find.select = vec!["payload".into()];
    assert!(db
        .read(q.clone())
        .unwrap_err()
        .to_string()
        .contains("4 MiB"));
    let stats = db.adaptation_stats();
    assert_eq!(stats.rows_collected, 320);
    assert_eq!(stats.representations, 0);
    assert_eq!(stats.successful_builds, 0);
    q.blocks.get_mut("q").unwrap().find.select = vec!["n".into()];
    let scanned = db.read(q.clone()).unwrap();
    let learned = db.read(q).unwrap();
    assert_eq!(scanned.blocks, learned.blocks);
    assert_eq!(learned.work["q"].rows_examined, 70);
    assert_eq!(learned.work["q"].access_path, "learned_secondary");
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
