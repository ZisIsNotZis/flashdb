use flashdb_engine::grouping::GroupPolicy;
use flashdb_engine::model::{AtomicOutcome, AtomicRequest, Database, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
fn setup(backend: StorageBackend, policy: GroupPolicy) -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-groups-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{error}"),
        }
    };
    let schema:Schema=serde_json::from_value(json!({"version":1,"entities":{"E":{"fields":{"n":{"type":"integer"},"value":{"type":"integer","nullable":true}},"unique":{"n":["n"]}}}})).unwrap();
    let mut db = Database::create_with_backend(root.join("database"), schema, backend).unwrap();
    db.configure_adaptation(false, 0);
    db.configure_group_policy(policy);
    (root, db)
}
fn insert(n: i64) -> AtomicRequest {
    serde_json::from_value(json!({"mutations":[{"op":"insert","entity":"E","row":{"n":n,"value":n*2}}],
        "returning":{"version":1,"blocks":{"q":{"find":{"entity":"E","where":{"n":{"value":n}},"select":["n","value"],"order_by":["n"],"limit":1}}}}})).unwrap()
}
fn snapshot(db: &Database) -> Vec<Value> {
    let query:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","select":["n","value"],"order_by":["n"],"limit":1000}}}})).unwrap();
    db.read(query).unwrap().blocks.remove("q").unwrap()
}

#[test]
fn adaptive_ready_groups_preserve_outcomes_and_per_request_poststates_across_batch_modes() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let mut final_states = Vec::new();
        for policy in [GroupPolicy::Fixed16, GroupPolicy::Ready, GroupPolicy::Adaptive] {
            let (root, mut db) = setup(backend, policy);
            let mut n = 0;
            for size in [1usize, 2, 32, 256, 3, 1] {
                let requests: Vec<_> = (0..size).map(|offset| insert(n + offset as i64)).collect();
                let batch = db.execute_batch(&requests).unwrap();
                assert_eq!(batch.requests.len(), size);
                assert!(
                    batch.durability_groups >= size.div_ceil(256)
                        && batch.durability_groups <= size
                );
                for (offset, result) in batch.requests.iter().enumerate() {
                    assert!(matches!(result.main, AtomicOutcome::Committed { .. }));
                    let n = n + offset as i64;
                    assert_eq!(
                        result.returned.as_ref().unwrap()["q"],
                        vec![json!({"n":n,"value":n*2})]
                    );
                }
                n += size as i64;
            }
            let stats = db.group_stats();
            if policy == GroupPolicy::Adaptive {
                assert_eq!(stats.observed_calls, 6);
                assert_eq!(stats.observed_requests, n as u64);
                assert!(stats.observed_stage_ns.is_some() && stats.observed_group_end_ns.is_some());
                assert!((1..=256).contains(&stats.last_group_limit.unwrap()));
            }
            let state = snapshot(&db);
            drop(db);
            let db = Database::open(root.join("database")).unwrap();
            assert_eq!(snapshot(&db), state);
            final_states.push(state);
            drop(db);
            std::fs::remove_dir_all(root).unwrap();
        }
        assert!(final_states.windows(2).all(|pair| pair[0] == pair[1]));
    }
}

#[test]
fn runtime_failure_acknowledges_only_the_durable_prefix() {
    for policy in [GroupPolicy::Fixed16, GroupPolicy::Ready, GroupPolicy::Adaptive] {
        check_failure(policy);
    }
}

fn check_failure(policy: GroupPolicy) {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, mut db) = setup(backend, policy);
        let seed: AtomicRequest = serde_json::from_value(
            json!({"mutations":[{"op":"insert","entity":"E","row":{"n":-1,"value":null}}]}),
        )
        .unwrap();
        db.execute_batch(&[seed]).unwrap();
        let mut requests: Vec<_> = (0..600).map(insert).collect();
        requests[500]=serde_json::from_value(json!({"mutations":[{"op":"adjust_one","entity":"E","where":{"n":-1},"field":"value","delta":1}]})).unwrap();
        let failure = db.execute_batch(&requests).unwrap_err();
        assert!(failure.requires_reopen);
        assert_eq!(failure.unacknowledged_from, failure.durable.len());
        assert!(failure.durable.len() <= 500);
        assert!(failure
            .durable
            .iter()
            .all(|result| matches!(result.main, AtomicOutcome::Committed { .. })));
        let acknowledged = failure.durable.len();
        match policy {
            GroupPolicy::Ready => assert_eq!(acknowledged, 256),
            GroupPolicy::Fixed16 => assert_eq!(acknowledged, 496),
            GroupPolicy::Adaptive => assert!((245..=500).contains(&acknowledged)),
        }
        drop(db);
        let db = Database::open(root.join("database")).unwrap();
        let rows = snapshot(&db);
        assert_eq!(rows[0], json!({"n":-1,"value":null}));
        let recovered = rows.len() - 1;
        assert!(recovered >= acknowledged && recovered <= 500);
        if backend == StorageBackend::Btree {
            assert_eq!(recovered, acknowledged);
        }
        assert_eq!(
            rows[1..],
            (0..recovered)
                .map(|n| json!({"n":n,"value":n*2}))
                .collect::<Vec<_>>()
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
