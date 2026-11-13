//! Run the historical request implementation against the same current engine/index.
pub mod engine { pub use flashdb_engine::engine::*; }
#[allow(dead_code)]
mod legacy_request;
use engine::{Engine, Op};
use flashdb_engine::index::{build_order_no_index, movement_region_rows, INDEX_ENTITY};
use serde_json::json;

fn main() {
    let dir=std::env::temp_dir().join(format!("flashdb-completeness-repro-{}",std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut e=Engine::create(dir.join("data.wal")).unwrap();
    let movement=|handle, number| Op::PutDoc {entity:INDEX_ENTITY.to_vec(),handle,
        doc:serde_json::to_vec(&json!({"order_no":"O","movement_no":number})).unwrap()};
    e.commit_block(b"seed",&[movement(1,"M3"),movement(2,"M1"),movement(3,"M2")]).unwrap();
    let build=build_order_no_index(&dir,e.key_encoding(),|visit|e.scan_primary_with_csn(INDEX_ENTITY,visit),
        movement_region_rows(&e),e.csn(),"index.tile").unwrap();
    e.adopt_order_no_index(build.index);
    let request=json!({"id":"r","class":{"durability":"batched","max_staleness":5},
        "blocks":{"q":{"find":{"StockMovement":{"where":{"order_no":"O"}},"order":["movement_no"],"limit":100}}}});
    let before=legacy_request::execute_request(&mut e,&request).unwrap()["q"].row.as_ref().unwrap().as_array().unwrap().len();
    let after=flashdb_engine::request::execute_request(&mut e,&request).unwrap()["q"].row.as_ref().unwrap().as_array().unwrap().len();
    assert_eq!((before,after),(1,3));
    e.commit_block(b"later",&[movement(4,"M0")]).unwrap();
    let stale_before=legacy_request::execute_request(&mut e,&request).unwrap()["q"].row.as_ref().unwrap().as_array().unwrap().len();
    let stale_after=flashdb_engine::request::execute_request(&mut e,&request).unwrap()["q"].row.as_ref().unwrap().as_array().unwrap().len();
    assert_eq!((stale_before,stale_after),(1,4));
    println!("{}",json!({"historical_request_revision":"b71e54805ae8eb52de0f4dd0ec43150fb1bc5fc5",
        "same_current_engine_and_index":true,"nonunique":{"before":before,"after":after,"expected":3},
        "stale_positive":{"before":stale_before,"after":stale_after,"expected":4}}));
    drop(e); std::fs::remove_dir_all(dir).unwrap();
}
