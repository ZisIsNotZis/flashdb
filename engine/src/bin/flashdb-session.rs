//! Persistent, sequential JSONL embedding shell; no network service or SQL parser.
use flashdb_engine::model::Database;
use flashdb_engine::program::AtomicInput;
use flashdb_engine::query::ReadRequest;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};

const MAX_LINE: u64 = 4 * 1024 * 1024 + 65_536;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Read { request: ReadRequest },
    Atomic { request: AtomicInput },
    Batch { requests: Vec<AtomicInput> },
    Checkpoint,
    Inspect,
}

fn execute(db: &mut Database, command: Command) -> io::Result<(Value, bool)> {
    let result = match command {
        Command::Read { request } => serde_json::to_value(db.read(request)?),
        Command::Atomic { request } => serde_json::to_value(db.execute_input(&request)?),
        Command::Batch { requests } => {
            match db.execute_inputs(&requests) {
                Ok(result) => serde_json::to_value(result),
                Err(failure) => return Ok((json!({"ok":false,"error":{
                    "message":failure.source.to_string(),"requires_reopen":failure.requires_reopen,
                    "durable":failure.durable,"unacknowledged_from":failure.unacknowledged_from
                }}), failure.requires_reopen)),
            }
        }
        Command::Checkpoint => { db.checkpoint()?; Ok(json!({"revision":db.revision()})) },
        Command::Inspect => Ok(json!({"revision":db.revision(),"schema":db.schema(),"adaptation":db.adaptation_stats(),"physical":db.physical_stats(),"grouping":db.group_stats(),"maintenance":db.maintenance_stats()})),
    }.map_err(io::Error::other)?;
    // A returning read can fail after a successful commit. Keep its result and
    // stop this session if the database requires recovery.
    let stop = result
        .get("read_error")
        .and_then(|error| error.get("requires_reopen"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let stop = stop
        || result
            .get("requests")
            .and_then(Value::as_array)
            .is_some_and(|requests| {
                requests.iter().any(|request| {
                    request
                        .get("read_error")
                        .and_then(|error| error.get("requires_reopen"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                })
            });
    Ok((json!({"ok":true,"result":result}), stop))
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() < 2 {
        return Err("usage: flashdb-session <instance-dir> [--no-adaptation] [--no-disk-adaptation] [--ram-budget=BYTES] [--learn-use=off] [--group-policy=fixed16|ready|adaptive]".into());
    }
    let mut db = Database::open(&args[1])?;
    let mut enabled=true;
    let mut disk=true;
    let mut budget=8*1024*1024;
    // #1858: `--learn-use=off` keeps observation and building, stops serving.
    let mut learn_use=true;
    let mut policy=flashdb_engine::storage::DiskPolicy::Work;
    let mut grouping=flashdb_engine::grouping::GroupPolicy::Fixed16;
    for argument in &args[2..] {
        let argument=argument.to_str().ok_or("invalid session option")?;
        if argument=="--no-adaptation" { enabled=false; }
        else if argument=="--no-disk-adaptation" {disk=false;}
        else if argument=="--learn-use=off" {learn_use=false;}
        else if argument=="--learn-use=on" {learn_use=true;}
        else if argument=="--disk-policy=cost" {policy=flashdb_engine::storage::DiskPolicy::Cost;}
        else if argument=="--disk-policy=work" {policy=flashdb_engine::storage::DiskPolicy::Work;}
        else if argument=="--group-policy=adaptive" {grouping=flashdb_engine::grouping::GroupPolicy::Adaptive;}
        else if argument=="--group-policy=ready" {grouping=flashdb_engine::grouping::GroupPolicy::Ready;}
        else if argument=="--group-policy=fixed16" {grouping=flashdb_engine::grouping::GroupPolicy::Fixed16;}
        else if let Some(value)=argument.strip_prefix("--ram-budget=") {
            budget=value.parse::<usize>()?;
            if budget>1024*1024*1024 {return Err("RAM representation budget exceeds 1 GiB".into());}
        } else {return Err("unknown session option".into());}
    }
    db.configure_adaptation(enabled,budget);
    db.configure_disk_adaptation(enabled && disk);
    db.configure_learning_use(learn_use);
    db.configure_disk_policy(policy);
    db.configure_group_policy(grouping);
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = stdin.lock();
    let mut output = stdout.lock();
    loop {
        let mut bytes = Vec::new();
        let size = Read::by_ref(&mut input)
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut bytes)?;
        if size == 0 {
            break;
        }
        let oversized = size as u64 > MAX_LINE;
        let attempt = if oversized {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "session frame exceeds limit; close and send a bounded frame",
            ))
        } else {
            serde_json::from_slice(&bytes)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
                .and_then(|command| execute(&mut db, command))
        };
        let (response, stop) = match attempt {
            Ok(result) => result,
            Err(error) => {
                let requires_reopen = error.kind() != io::ErrorKind::InvalidInput;
                (
                    json!({"ok":false,"error":{"message":error.to_string(),"requires_reopen":requires_reopen}}),
                    requires_reopen || oversized,
                )
            }
        };
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
        if stop {
            return Err("session closed; inspect the reported outcome before retrying".into());
        }
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("flashdb-session: {error}");
        std::process::exit(1);
    }
}
