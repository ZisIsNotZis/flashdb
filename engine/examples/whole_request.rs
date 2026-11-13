//! Runnable correctness/demo slice; no performance claim or schema-creation API.
use flashdb_engine::engine::{Engine, Op};
use flashdb_engine::query::{ReadPlan, ReadRequest};
use serde_json::Value;

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args_os()
        .nth(1)
        .ok_or("usage: whole_request <new-instance-dir>")?;
    std::fs::create_dir(&dir)?;
    let request: ReadRequest =
        serde_json::from_str(include_str!("../../examples/order-summary.json"))?;
    let plan = ReadPlan::prepare(request)?;
    let mut engine = Engine::create(std::path::Path::new(&dir).join("data.wal"))?;
    let data: Value = serde_json::from_str(include_str!("../../examples/order-summary-data.json"))?;
    let mut ops = Vec::new();
    for (entity, rows) in data.as_object().unwrap() {
        for source in rows.as_array().unwrap() {
            let mut row = source.clone();
            let handle = row
                .as_object_mut()
                .unwrap()
                .remove("_handle")
                .unwrap()
                .as_u64()
                .unwrap();
            ops.push(Op::PutDoc {
                entity: entity.as_bytes().to_vec(),
                handle,
                doc: serde_json::to_vec(&row)?,
            });
        }
    }
    engine.commit_block(b"demo-seed", &ops)?;
    let before = plan.execute(&engine)?;
    engine.maybe_checkpoint(1)?;
    drop(engine);
    let reopened = Engine::open_discover(&dir)?;
    let after = plan.execute(&reopened)?;
    if before.blocks != after.blocks {
        return Err("logical results changed after tile publication/reopen".into());
    }
    println!("{}", serde_json::to_string_pretty(&after.blocks)?);
    eprintln!("verified one-request multihop result across WAL, tile publication and reopen");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("whole_request: {error}");
        std::process::exit(1);
    }
}
