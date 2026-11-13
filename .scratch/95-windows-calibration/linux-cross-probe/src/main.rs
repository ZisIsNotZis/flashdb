use flashdb_engine::model::{AtomicOutcome,Database,Mutation};
use flashdb_engine::query::ReadRequest;
use serde_json::json;
fn main() {
    let path="/fixtures/windows-db";
    let query:ReadRequest=serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{"entity":"E","where":{"g":{"value":1}},"select":["n"],"order_by":["n"],"limit":10}}}})).unwrap();
    let mut db=Database::open(path).unwrap();
    db.configure_adaptation(true,0);
    assert!(db.physical_stats().unwrap().ready>0);
    let read=db.read(query.clone()).unwrap();
    assert_eq!(read.work["q"].access_path,"learned_covering");
    assert!(read.work["q"].rows_examined<=11);
    assert_eq!(read.blocks["q"],(1..74).step_by(8).map(|n|json!({"n":n})).collect::<Vec<_>>());
    let change:Mutation=serde_json::from_value(json!({"op":"replace_one","entity":"E","where":{"n":10},"row":{"n":10,"g":1,"cold":"moved on Linux"}})).unwrap();
    assert!(matches!(db.atomic(&[change]).unwrap(),AtomicOutcome::Committed{..}));
    drop(db);
    let db=Database::open(path).unwrap();db.configure_adaptation(true,0);
    let read=db.read(query.clone()).unwrap();
    assert_eq!(read.work["q"].access_path,"learned_covering");
    assert_eq!(read.blocks["q"],[1,9,10,17,25,33,41,49,57,65].into_iter().map(|n|json!({"n":n})).collect::<Vec<_>>());
    // Foreign/fixed-rule layouts have no priced investment on this host.
    // Cost mode must not maintain them indefinitely without a budget.
    db.configure_disk_policy(flashdb_engine::storage::DiskPolicy::Cost);
    assert_eq!(db.physical_stats().unwrap().ready,0,"unpriced migrated layout stayed active in cost mode");
    assert!(db.physical_stats().unwrap().retiring>0);
    let expected=read.blocks;
    for index in 0..4096 {
        let read=db.read(query.clone()).unwrap();assert_eq!(read.blocks,expected);
        if db.physical_stats().unwrap().ready>0 {
            let learned=db.read(query.clone()).unwrap();
            assert_eq!(learned.blocks,expected);
            assert_eq!(learned.work["q"].access_path,"learned_covering");
            println!("FLASHDB_WINDOWS_LAYOUT_CROSS_OPEN_OK rebuilt_after={}",index+1);return;
        }
    }
    panic!("migrated representation did not relearn within bounded functional work");
}
