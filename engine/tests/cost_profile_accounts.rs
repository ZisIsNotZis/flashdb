//! Two request shapes that share one `DiskPattern` but differ in projection
//! must each keep their own rent account.
//!
//! `Layouts::observe` files an `Evidence` under the `DiskPattern` (entity,
//! predicate fields, order_by), so two finds that differ only in `select` or
//! `limit` share one account. The account used to be a single slot that
//! `cost.rs` zeroed whenever `profile()` (= sha(sorted select, limit)) changed,
//! which happens on *every* read when two such shapes alternate. That reset
//! also zeroed `reads`, so `reads >= 3` never held, `needs_tick()` stayed false,
//! the commit-cost probe never ran, `Model.samples` stayed 0 and `predict()`
//! returned `None`: admission was not merely unaffordable, it was unreachable,
//! and nothing was measured to say how far off it was.
//!
//! Rent must stay attached to the shape that earned it -- rent from one shape
//! may not pay for another shape's layout -- but a shape that is interrupted and
//! comes back must resume its own account instead of losing it.
//!
//! `cost_samples > 0` is the assertion, not a read count. A commit sample is
//! taken the moment any account reaches three reads with a known source, so it
//! depends only on the account bookkeeping, not on how fast this host scans and
//! not on how many reads admission eventually needs. Under the old accounting
//! it stays 0 forever on this load, which is the defect.
use flashdb_engine::model::{AtomicOutcome, AtomicRequest, Database, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::{DiskPolicy, StorageBackend};
use serde_json::json;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn setup(tag: &str) -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-cost-profile-{}-{}-{}",
            tag,
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{error}"),
        }
    };
    let schema: Schema = serde_json::from_value(json!({
        "version":1,
        "entities":{"E":{"fields":{"n":{"type":"integer"},"cold":{"type":"text"}},
                      "unique":{"n":["n"]}}}
    }))
    .unwrap();
    let mut db =
        Database::create_with_backend(root.join("database"), schema, StorageBackend::Btree)
            .unwrap();
    db.configure_adaptation(true, 0);
    let requests: Vec<AtomicRequest> = (0..128)
        .step_by(4)
        .map(|first| {
            serde_json::from_value(json!({"mutations": (first..first + 4)
                .map(|n| json!({"op":"insert","entity":"E",
                                 "row":{"n":n,"cold":"x".repeat(4096)}}))
                .collect::<Vec<_>>()}))
            .unwrap()
        })
        .collect();
    assert!(db
        .execute_batch(&requests)
        .unwrap()
        .requests
        .iter()
        .all(|r| matches!(r.main, AtomicOutcome::Committed { .. })));
    (root, db)
}

/// Same entity, same (empty) predicate set, same ordering: one DiskPattern.
/// Only `limit` differs, which is exactly what `profile()` hashes.
fn shape(limit: u32) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"E","select":["n"],"order_by":["n"],"limit":limit}}}}))
    .unwrap()
}

const NARROW: u32 = 8;
const WIDE: u32 = 24;
const ROUNDS: usize = 64;

/// Reads one shape `ROUNDS` times, returning the round in which the engine first
/// measured a commit cost, and every block it returned.
fn alone(db: &Database, limit: u32) -> (Option<usize>, Vec<Vec<Value>>) {
    let mut measured = None;
    let mut blocks = Vec::new();
    for round in 0..ROUNDS {
        blocks.push(db.read(shape(limit)).unwrap().blocks["q"].clone());
        if measured.is_none() && db.physical_stats().unwrap().cost_samples > 0 {
            measured = Some(round);
        }
    }
    (measured, blocks)
}

#[test]
fn alternating_projections_of_one_pattern_each_keep_their_own_rent_account() {
    let (root, single) = setup("single");
    single.configure_disk_policy(DiskPolicy::Cost);
    let (alone_measured, alone_blocks) = alone(&single, NARROW);
    let alone_stats = single.physical_stats().unwrap();
    drop(single);

    let (root2, mixed) = setup("mixed");
    mixed.configure_disk_policy(DiskPolicy::Cost);
    let mut interleaved_measured = None;
    let mut narrow_blocks: Vec<Vec<Value>> = Vec::new();
    let mut wide_blocks: Vec<Vec<Value>> = Vec::new();
    for round in 0..ROUNDS {
        narrow_blocks.push(mixed.read(shape(NARROW)).unwrap().blocks["q"].clone());
        wide_blocks.push(mixed.read(shape(WIDE)).unwrap().blocks["q"].clone());
        if interleaved_measured.is_none() && mixed.physical_stats().unwrap().cost_samples > 0 {
            interleaved_measured = Some(round);
        }
    }
    let mixed_stats = mixed.physical_stats().unwrap();
    drop(mixed);

    // An uninterrupted read of one shape must measure the commit cost at all.
    // If this fails the comparison below has no meaning.
    let alone_measured = alone_measured.expect("the single-shape arm never measured a commit cost");
    assert!(alone_stats.cost_probes > 0, "the cost probe never ran on the single-shape arm");

    // Alternating a second projection must not stop the first one from being
    // measured. Before the fix this arm had samples = 0 and probes = 0 for the
    // whole run: the shared account was zeroed on every read, so `reads >= 3`
    // never held and the probe never fired.
    let interleaved_measured = interleaved_measured.expect(
        "two alternating projections of one pattern never measured a commit cost: \
         the second shape is draining the first one's rent account",
    );
    assert!(
        mixed_stats.cost_probes > 0,
        "the unknown-commit-cost probe never ran, so predict() could never return a value"
    );
    // Interleaving costs at most the extra read per round before each shape has
    // seen three reads; it must not postpone measurement to a different regime.
    assert!(
        interleaved_measured <= alone_measured + 2,
        "interleaved measurement at round {interleaved_measured} against round \
         {alone_measured} alone"
    );

    // Business content is unchanged in both arms, read for read.
    assert_eq!(&narrow_blocks, &alone_blocks, "the narrow shape's results changed");
    let wide_expected = wide_blocks[0].clone();
    assert!(
        wide_blocks.iter().all(|rows| *rows == wide_expected),
        "the wide shape's results changed under interleaving"
    );
    assert_ne!(wide_expected.len(), alone_blocks[0].len());
    assert_eq!(mixed_stats.build_commit_ns + 0, mixed_stats.build_commit_ns);

    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(root2).unwrap();
}

#[test]
fn the_same_load_under_the_fixed_rule_builds_the_layout_it_admits() {
    let (root, db) = setup("work");
    db.configure_disk_policy(DiskPolicy::Work);
    for _ in 0..128 {
        for limit in [NARROW, WIDE] {
            db.read(shape(limit)).unwrap();
        }
    }
    let stats = db.physical_stats().unwrap();
    assert!(stats.rows_built > 0, "the work rule never built anything");
    assert_eq!(stats.cost_admissions, 0, "work must not price layouts");
    assert_eq!(stats.cost_samples, 0, "work must not sample commit cost");
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
