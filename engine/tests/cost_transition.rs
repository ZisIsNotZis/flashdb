use flashdb_engine::model::{AtomicOutcome, AtomicRequest, Database, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::{DiskPolicy, StorageBackend};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn setup() -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-cost-transition-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{error}"),
        }
    };
    let schema:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"},"g":{"type":"integer"},"cold":{"type":"text"}},"unique":{"n":["n"]}}}})).unwrap();
    let mut db =
        Database::create_with_backend(root.join("database"), schema, StorageBackend::Btree)
            .unwrap();
    db.configure_adaptation(true, 0);
    let requests:Vec<AtomicRequest>=(0..128).step_by(4).map(|first|serde_json::from_value(json!({"mutations":(first..first+4).map(|n|json!({"op":"insert","entity":"E","row":{"n":n,"g":n%8,"cold":"x".repeat(4096)}})).collect::<Vec<_>>()})).unwrap()).collect();
    assert!(db
        .execute_batch(&requests)
        .unwrap()
        .requests
        .iter()
        .all(|r| matches!(r.main, AtomicOutcome::Committed { .. })));
    (root, db)
}
fn query() -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","where":{"g":{"value":1}},"select":["n"],"order_by":["n"],"limit":10}}}})).unwrap()
}
#[test]
fn cost_mode_keeps_unpriced_work_layouts_serving_without_changing_business_data() {
    let (root, db) = setup();
    let query = query();
    let expected = db.read(query.clone()).unwrap().blocks;
    for _ in 0..16 {
        assert_eq!(db.read(query.clone()).unwrap().blocks, expected);
    }
    assert_eq!(
        db.read(query.clone()).unwrap().work["q"].access_path,
        "learned_covering"
    );
    assert_eq!(db.physical_stats().unwrap().ready, 1);
    let revision = db.revision();
    db.configure_disk_policy(DiskPolicy::Cost);
    // A layout learned under the fixed rule carries no price. It keeps serving
    // on the data it already wrote instead of being thrown away: on shapes where
    // the RAM path answers first, cost admission could never buy it back, so
    // retiring it here is a one-way loss at a documented option.
    let stats = db.physical_stats().unwrap();
    assert_eq!(stats.ready, 1);
    assert_eq!(stats.retiring, 0);
    assert_eq!(stats.cost_evictions, 0);
    // Inherited layouts are not priced by the cost controller; only layouts
    // admitted under Cost are. Serving them must still not touch business data
    // or the revision, and must not re-admit a duplicate.
    let charged = stats.charged_bytes;
    for _ in 0..16 {
        let read = db.read(query.clone()).unwrap();
        assert_eq!(read.blocks, expected);
        assert_eq!(read.work["q"].access_path, "learned_covering");
        assert_eq!(db.revision(), revision);
    }
    let stats = db.physical_stats().unwrap();
    assert_eq!(stats.charged_bytes, charged);
    assert_eq!(stats.cost_admissions, 0);
    assert_eq!(stats.cleanup_rows, 0);
    drop(db);
    let db = Database::open(root.join("database")).unwrap();
    db.configure_adaptation(true, 0);
    db.configure_disk_policy(DiskPolicy::Cost);
    assert_eq!(db.read(query).unwrap().blocks, expected);
    assert_eq!(db.revision(), revision);
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn ordinary_point_and_primary_page_reads_do_not_probe_unknown_commit_cost() {
    let (root, db) = setup();
    db.configure_disk_policy(DiskPolicy::Cost);
    let revision = db.revision();
    let point:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","where":{"n":{"value":17}},"select":["n"],"order_by":["n"],"limit":1}}}})).unwrap();
    let page:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","select":["n"],"order_by":["_ref"],"limit":1}}}})).unwrap();
    for _ in 0..32 {
        let result = db.read(point.clone()).unwrap();
        assert_eq!(result.blocks["q"], vec![json!({"n":17})]);
        assert_eq!(result.work["q"].rows_examined, 1);
        let result = db.read(page.clone()).unwrap();
        assert_eq!(result.blocks["q"], vec![json!({"n":0})]);
        assert!(result.work["q"].rows_examined <= 2);
    }
    let stats = db.physical_stats().unwrap();
    assert_eq!(stats.cost_probes, 0);
    assert_eq!(stats.cost_samples, 0);
    assert!(stats.observed_commit_ns.is_none());
    assert_eq!(stats.build_commit_ns, 0);
    assert_eq!(stats.ready + stats.building, 0);
    assert_eq!(db.revision(), revision);
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
