Synthetic WSL2 ext4, same protocol and versions as ../2026-12-16-ready, now after
the selector change. Six permutations per size (1, 4, 16). Same 256 orders and
state oracle. Test whether elapsed time tracks scheduled CPU or commit delay.
Endpoint probes outside call timers, inside connection lifetimes. Python process CPU
includes driver, normalization and equality checks; SQLite executes inside it.
Separate server CPU uses Linux task schedstat (ns) across stable observed tasks of
the session or private PostgreSQL postmaster and direct children. Endpoint changes
yield unknown; transient tasks between samples are invisible. Server interval also
spans initial file sampling. PSS via smaps_rollup; IO via procfs process counters.
File logical, allocated and resident page bytes via stat and mincore on owned files,
not peak memory. Flashdb instance, SQLite database plus sidecars, PostgreSQL current
database directory; shared pg_wal recorded separately. WAL files can be preallocated,
PostgreSQL may defer heap writes, and mapped memory and page cache may overlap.
Never sum PSS and file residency. No device write amplification or equal-cache claim.
Smoke first lacked PG_BIN, then all engines passed with it set.

Run bash run.sh --smoke then bash run.sh using the environment in
../2026-12-16-orders/issues.md. Score stdout via python score.py and
python ../2026-12-16-ready/score.py. All 13,824 business outcomes matched,
with identical state digests in 54 trials. Endpoint task sets stable for
both dedicated servers. See logs/score.out and logs/timing.out. At 256 singles,
Flashdb spent median 17.0 ms of client and 97.5 ms of session CPU vs 531.0 ms
service. Median timed commit fraction 84.8%. At size 16 these are 5.5 ms,
34.4 ms, 83.1 ms and 52.0%. CPU can overlap wall-clock stages.
SQLite client CPU includes engine work. PostgreSQL shared WAL was already
16 MiB resident at the start of the first run. Database directories and
process sets differ; no memory winner or physical storage ranking follows.

Unexpected kernel write_bytes of about 1 MiB per PostgreSQL commit prompted
two diagnostics. Run python wal.py --smoke, python wal.py and python file-accounting.py.
The first uses explicit transactions without pipelining and counts a single backend
plus cluster-wide WAL advance, without comparing latency. At 256 singleton commits,
WAL advanced 393,888 bytes, wchar grew 2,703,360 bytes and write_bytes 268,656,640
bytes (logs/wal.out). The second removes the database. For 32 identical 8 KiB
overwrites at offset zero with fdatasync after each, wchar stayed 262,144 bytes
but kernel write_bytes rose from 262,144 for an 8 KiB file to 33,554,432 for
a 1 MiB file and 67,108,864 for a 16 MiB file. Sync every 16 reduced all
those counter deltas 16-fold. The counter depends on file geometry and sync
cadence here. Underlying device traffic and the precise kernel mechanism remain
unknown. Do not rank engine write amplification using these counters.
