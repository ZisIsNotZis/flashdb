//! Direct-API service probe, deliberately not an offered-load capacity driver.
mod sqlite;
use flashdb_engine::model::Database;
use flashdb_engine::query::ReadRequest;
use serde::Deserialize;
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;
type Result<T>=std::result::Result<T,Box<dyn Error>>;
#[derive(Deserialize)]
struct Case {request:ReadRequest,sqlite_sql:String,postgres_sql:String,expected:Vec<Value>}
#[derive(Deserialize)]
struct Config {backend:String,#[serde(default)] mode:String,database:String,#[serde(default)] library:PathBuf,case:PathBuf,count:usize}
fn distribution(samples:&[u64])->Value {
    if samples.is_empty() {return Value::Null;}
    let mut sorted=samples.to_vec();sorted.sort_unstable();
    let percentile=|q:f64|sorted[((q*sorted.len() as f64).ceil() as usize).saturating_sub(1)];
    json!({"count":samples.len(),"p50":percentile(0.5),"p95":percentile(0.95),"p99":percentile(0.99),"max":percentile(1.0)})
}
fn measure(case:&Case,count:usize,mut execute:impl FnMut(usize)->Result<Value>)->Result<Value> {
    if !(1..=100_000).contains(&count) || case.expected.len()!=64 {return Err("invalid probe bounds".into());}
    let mut samples=Vec::with_capacity(count);let mut digest=Sha256::new();let start=Instant::now();
    for index in 0..count {
        let before=Instant::now();let result=execute(index)?;
        samples.push(before.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        if result!=case.expected[index%64] {return Err(format!("wrong logical result at {index}").into());}
        digest.update(serde_json::to_vec(&result)?);
    }
    Ok(json!({"scope":"single-caller direct API service probe; not offered-load capacity",
        "timing_valid_for_performance_claim":false,"goal_complete":false,"count":count,
        "elapsed_including_verification_ns":start.elapsed().as_nanos(),"first_service_ns":samples[0],
        "service_ns":distribution(&samples),"last_half_service_ns":distribution(&samples[count/2..]),
        "sum_service_ns":samples.iter().map(|&n|n as u128).sum::<u128>(),
        "result_sha256":format!("{:x}",digest.finalize())}))
}
fn run()->Result<()> {
    let path=std::env::args_os().nth(1).ok_or("config required")?;
    let config:Config=serde_json::from_slice(&std::fs::read(path)?)?;
    let case:Case=serde_json::from_slice(&std::fs::read(&config.case)?)?;
    let mut result=match config.backend.as_str() {
        "native"=>{
            let db=Database::open(&config.database)?;
            match config.mode.as_str() {
                "disabled"=>db.configure_adaptation(false,0),
                "ram"=>{db.configure_adaptation(true,8*1024*1024);db.configure_disk_adaptation(false);},
                "disk"=>db.configure_adaptation(true,0),
                "adaptive"=>{},_=>return Err("unknown native control".into())
            }
            let initial=json!({"ram":db.adaptation_stats(),"physical":db.physical_stats()});
            let mut measured=measure(&case,config.count,|index|{
                let mut request=case.request.clone();request.params.insert("tenant".into(),json!(format!("T{}",index%64)));
                let read=db.read(request)?;
                Ok(Value::Object(read.blocks.into_iter().map(|(key,rows)|(key,Value::Array(rows))).collect()))
            })?;
            measured["initial"]=initial;measured["final"]=json!({"ram":db.adaptation_stats(),"physical":db.physical_stats()});measured
        }
        "sqlite"=>{
            let db=sqlite::Connection::open(&config.library,&PathBuf::from(&config.database))?;
            db.exec("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA wal_autocheckpoint=1000; PRAGMA cache_size=-32768; PRAGMA busy_timeout=30000;")?;
            let mut settings=db.prepare("SELECT json_object('version',sqlite_version(),'journal_mode',(SELECT journal_mode FROM pragma_journal_mode),'synchronous',(SELECT synchronous FROM pragma_synchronous),'cache_size',(SELECT cache_size FROM pragma_cache_size))")?.query(&[])?;
            // This pragma is not exposed as a table-valued function.
            settings["wal_autocheckpoint"]=db.prepare("PRAGMA wal_autocheckpoint")?.query(&[])?;
            let mut statement=db.prepare(&case.sqlite_sql)?;
            let mut measured=measure(&case,config.count,|index|Ok(statement.blocks(&[&format!("T{}",index%64)],case.request.blocks.keys().cloned())?))?;
            measured["settings"]=settings;measured["library_version"]=json!(db.version());measured
        }
        "postgres"=>{
            let mut db=postgres::Client::connect(&config.database,postgres::NoTls)?;
            let mut settings=serde_json::Map::new();
            for key in ["server_version","fsync","synchronous_commit","shared_buffers","work_mem"] {
                settings.insert(key.into(),json!(db.query_one(&format!("SHOW {key}"),&[])?.get::<_,String>(0)));
            }
            let statement=db.prepare(&case.postgres_sql)?;
            if statement.columns().len()!=3 {return Err("expected block/ordinal/JSON rowset".into());}
            let mut measured=measure(&case,config.count,|index|{
                let mut result:serde_json::Map<_,_>=case.request.blocks.keys().map(|name|(name.clone(),Value::Array(Vec::new()))).collect();
                for row in db.query(&statement,&[&format!("T{}",index%64)])? {
                    let block:String=row.get(0);
                    result.get_mut(&block).and_then(Value::as_array_mut).ok_or("unknown SQL result block")?.push(row.get::<_,Value>(2));
                }
                Ok(Value::Object(result))
            })?;
            measured["settings"]=Value::Object(settings);measured
        }
        _=>return Err("unknown backend".into()),
    };
    result["backend"]=json!(config.backend);result["mode"]=json!(config.mode);
    println!("{}",serde_json::to_string(&result)?);Ok(())
}
fn main(){if let Err(error)=run(){eprintln!("direct-read-probe: {error}");std::process::exit(1);}}
