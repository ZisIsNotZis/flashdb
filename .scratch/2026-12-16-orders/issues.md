Synthetic one-client service, WSL2 ext4, six permutations, new database per arm.
256 sequential three-line orders per arm, A/B/A repeated key, every 16th fails
on the final line and durably logs original stock. Match each normalized response
and all four tables after reconnect, including identity remapping. 16-call smoke.
Compare paired cumulative client time and pooled p50/p99, include first call.
Flashdb release default JSONL atomic, SQLite embedded WAL FULL FK enabled, PostgreSQL
local socket prepared PL/pgSQL autocommit. No batching, retries or tuning. Includes
normal client adapter costs, excludes setup, shutdown and verification. Same business
outcome and commit-before-reply contract on this trace. No device power-failure proof,
CPU isolation, saturation or general speed ranking. Reconnect is not PG server restart.
Diagnostic follow-up: subtract seed commit time using inspect before measurement, run six permutations of Flashdb-only 1,4,16 already-ready calls. Require one durability group per batch and same exact responses and state. Expect commit time to dominate singleton service and shrink with grouping. Do not compare grouped results to singleton SQL.

Reproduction on Linux x86_64 with Rust/Cargo, Python 3.14.10, psycopg 3.3.10,
SQLite 3.53.4 and PostgreSQL 18.7. Set PG_BIN to a matching PostgreSQL binary
directory and ensure libpq can be found. This run used apt-get download of
postgresql-18 postgresql-client-18 libpq5, extracted locally via dpkg-deb -x,
LD_LIBRARY_PATH pointing at the extracted usr/lib/x86_64-linux-gnu directory,
libpq.so linked there to libpq.so.5, and an isolated uv venv. No global installation.
Run bash run.sh --smoke then bash run.sh, score stdout with python score.py.
Use bash run.sh groups for the internal control and python groups.py to score.
Raw output is in logs/run.out and logs/groups.out. The control added an untimed
pre-trace inspect for the commit baseline after the original comparison.
PostgreSQL used a temporary private socket and was stopped after each run.

All 4,608 singleton calls and reconnected states matched. Paired total Flashdb/SQLite
1.362–1.973, median 1.555, Flashdb/PostgreSQL 1.837–2.112, median 2.045.
PostgreSQL uses a stored function, SQLite runs logic in Python and Flashdb sends
the complete typed program over JSONL. These describe delivered interfaces, not
isolated engine CPU. Flashdb uses redb Immediate with quick repair in
engine/src/storage/btree.rs begin_group. No forced checkpoint in timed windows.
The follow-up found median 86.4% of singleton time inside authoritative txn.commit().
This includes storage engine work, not just device latency. Ready groups reduce
commit count and IPC calls together: median 584.60 / 207.06 / 79.76 ms per 256
orders at sizes 1 / 4 / 16; median individual call 1.997 / 3.166 / 4.771 ms.
No idle fill time included. Group acknowledgement and partial failure semantics
differ from a single all-or-nothing transaction, so no batched SQL inference.
