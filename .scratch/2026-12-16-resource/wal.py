"""Separate PostgreSQL WAL advance, syscall payload and Linux write accounting."""
from pathlib import Path
import sys
import os
import json
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[2]/"bench/priced-order"))
from compare import cluster, workload, PRODUCTS, create, execute_postgres, canonical, snapshot
import psycopg


def counters(client):
    pid = client.info.backend_pid
    row = client.execute("SELECT pg_current_wal_insert_lsn() - '0/0'::pg_lsn").fetchone()
    result = {"wal": int(row[0])}
    for line in Path(f"/proc/{pid}/io").read_text().splitlines():
        name,value = line.split()
        result[name.rstrip(':')] = int(value)
    return result


def main():
    orders, expected = workload(16 if '--smoke' in sys.argv else 256)
    with tempfile.TemporaryDirectory(dir=Path.home()/".cache") as tmp:
        with cluster(Path(tmp),Path(os.environ['PG_BIN'])) as pg:
            for size in (1,4,16):
                with psycopg.connect(**pg,autocommit=True) as admin:
                    admin.execute(f"CREATE DATABASE wal_{size}")
                with psycopg.connect(**dict(pg,dbname=f"wal_{size}"),autocommit=True) as c:
                    create(c,"postgres")
                    for row in PRODUCTS:
                        c.execute('INSERT INTO "Product"(sku,price,stock) VALUES(%s,%s,%s)',row)
                    settings = {k:c.execute("SHOW "+k).fetchone()[0] for k in
                                ("wal_sync_method","synchronous_commit","fsync","wal_block_size","full_page_writes")}
                    start = counters(c)
                    for i in range(0,len(orders),size):
                        with c.transaction():
                            for params, answer in orders[i:i+size]:
                                if execute_postgres(c,params)!=answer:
                                    raise ValueError(params)
                    end = counters(c)
                    if snapshot(c,False)!=canonical(expected):
                        raise ValueError("wrong state")
                    print(json.dumps(dict(size=size, settings=settings,
                                          delta={k:end[k]-v for k,v in start.items()})))


if __name__ == "__main__":
    main()
