use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::error::Error;
use std::path::PathBuf;
const ROWS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("rows");

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("path required")?);
    let action = args.next().unwrap_or_else(|| "verify".into());
    let mut builder = Database::builder();
    builder.set_cache_size(8 * 1024 * 1024);
    let db = builder.create(path)?;
    if action == "write" {
        for group in 0u64..128 {
            let mut txn = db.begin_write()?;
            // Bound crash recovery as well as the cache. This adds a second
            // durability barrier, so comparisons must charge its actual cost.
            txn.set_quick_repair(true);
            {
                let mut rows = txn.open_table(ROWS)?;
                for offset in 0u64..128 {
                    let key = (group * 128 + offset).to_be_bytes();
                    let value = vec![(offset % 251) as u8; 2048];
                    rows.insert(key.as_slice(), value.as_slice())?;
                }
            }
            txn.commit()?;
        }
        println!("ACK 16384");
        use std::io::Write;
        std::io::stdout().flush()?;
        // The parent can terminate after acknowledgement, without clean close.
        std::thread::sleep(std::time::Duration::from_secs(120));
    } else {
        let txn = db.begin_read()?;
        let rows = txn.open_table(ROWS)?;
        let mut count = 0;
        for item in rows.iter()? {
            let (key, value) = item?;
            assert_eq!(key.value(), (count as u64).to_be_bytes());
            assert_eq!(value.value(), vec![((count % 128) % 251) as u8; 2048]);
            count += 1;
        }
        assert_eq!(count, 16384);
        println!("verified {count} rows after unclean exit");
    }
    Ok(())
}
