//! Catalog-backed native API shell. Each atomic JSON file is one business call.
use flashdb_engine::model::{Database, Schema};
use flashdb_engine::program::{AtomicInput, AtomicProgram};
use flashdb_engine::query::ReadRequest;
use std::io::{Read, Write};

fn input<T: serde::de::DeserializeOwned>(
    path: &std::ffi::OsStr,
) -> Result<T, Box<dyn std::error::Error>> {
    input_limit(path, 65_536)
}

fn input_limit<T: serde::de::DeserializeOwned>(
    path: &std::ffi::OsStr,
    limit: u64,
) -> Result<T, Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err("input exceeds its size limit".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 3 && args[1] == "prepare" {
        let program: AtomicProgram = input(&args[2])?;
        println!("{}", serde_json::to_string(&program.prepare()?)?);
        return Ok(());
    }
    if args.len() != 4 {
        return Err(
            "usage: flashdb-db <create|create-btree|create-legacy|read|read-page|atomic|batch> <instance-dir> <input.json>".into(),
        );
    }
    let result = match args[1].to_str() {
        Some("create" | "create-btree" | "create-legacy") => {
            let schema: Schema = input(&args[3])?;
            let db = if args[1] == "create" {
                Database::create(&args[2], schema)?
            } else {
                let backend = if args[1] == "create-legacy" {
                    flashdb_engine::storage::StorageBackend::Legacy
                } else {
                    flashdb_engine::storage::StorageBackend::Btree
                };
                Database::create_with_backend(&args[2], schema, backend)?
            };
            serde_json::json!({"status":"created","revision":db.revision(),"backend":db.storage_backend()})
        }
        Some("read" | "read-page") => {
            let request: ReadRequest = input(&args[3])?;
            let db = Database::open(&args[2])?;
            let result = db.read(request)?;
            if args[1] == "read-page" {
                serde_json::to_value(result)?
            } else {
                // Block-only output has no place to say "there is more", and it also has no
                // way to hand the caller a cursor, so a truncated page here is a dead end:
                // the caller cannot obtain the remaining rows in this form at all.
                let truncated: Vec<String> = result
                    .continuations
                    .keys()
                    .map(|key| {
                        let returned = result.work.get(key).map_or(0, |w| w.rows_returned);
                        format!(
                            "block `{}` returned {} rows and has further matching rows after its limit",
                            key, returned
                        )
                    })
                    .collect();
                if !truncated.is_empty() {
                    return Err(format!(
                        "truncated read: {}; this output form carries no continuation. Use `flashdb-db read-page` (or the JSONL `read` command) and pass `continuations` back as the next cursor. `rows_matched` stops at limit+1, so the number of unread rows is not known here.",
                        truncated.join("; ")
                    )
                    .into());
                }
                serde_json::to_value(result.blocks)?
            }
        }
        Some("atomic") => {
            let request = input::<AtomicInput>(&args[3])?;
            let mut db = Database::open(&args[2])?;
            serde_json::to_value(db.execute_input(&request)?)?
        }
        Some("batch") => {
            let inputs: Vec<AtomicInput> = input_limit(&args[3], 4 * 1024 * 1024)?;
            let mut db = Database::open(&args[2])?;
            match db.execute_inputs(&inputs) {
                Ok(result) => serde_json::to_value(result)?,
                Err(error) => {
                    println!(
                        "{}",
                        serde_json::json!({"error":error.source.to_string(),"durable":error.durable,"unacknowledged_from":error.unacknowledged_from,"requires_reopen":error.requires_reopen})
                    );
                    return Err(error.into());
                }
            }
        }
        _ => return Err("unknown operation".into()),
    };
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    serde_json::to_writer(&mut output, &result)?;
    output.write_all(b"\n")?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("flashdb-db: {error}");
        std::process::exit(1);
    }
}
