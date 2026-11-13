//! General read-request CLI. Validate the entire bounded request before opening storage.
use flashdb_engine::engine::Engine;
use flashdb_engine::query::{ReadPlan, ReadRequest};
use std::io::{self, Read, Write};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if !(args.len() == 3 || (args.len() == 4 && args[3] == "--explain")) {
        return Err("usage: flashdb-query <instance-dir> <request.json> [--explain]".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&args[2])?
        .take(65_537)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 65_536 {
        return Err("request exceeds 64 KiB".into());
    }
    let request: ReadRequest = serde_json::from_slice(&bytes)?;
    let plan = ReadPlan::prepare(request)?;
    let _lease = flashdb_engine::platform::lock_directory(std::path::Path::new(&args[1]))?;
    let engine = Engine::open_discover(&args[1])?;
    let result = plan.execute(&engine)?;
    let stdout = io::stdout();
    let mut output = stdout.lock();
    serde_json::to_writer(&mut output, &result.blocks)?;
    output.write_all(b"\n")?;
    if args.len() == 4 {
        eprintln!("{}", serde_json::to_string(&result.work)?);
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("flashdb-query: {error}");
        std::process::exit(1);
    }
}
