Prospective WSL2 ordered lookup diagnostic. Compare the Python caller's time
to obtain identical ordered pairs over local JSONL, embedded SQLite and prepared
PostgreSQL on a private Unix socket. Expected values and validation outside timer.
5,000 orders, 100 customers, exactly 50 results from each limit 100 query. Query C7
or step by 37 modulo 100 starting at 7. Four rotations of four arms, 160 calls,
fresh connection per series. Predict both SQL indexes beat learning from scratch.
Test if the advantage remains over calls 101–160 and if new keys change it.
Report series totals and medians of the last 60, no best-of selection.
Flashdb starts from a fresh copy each time. SQL reuses analyzed data and covering
indexes, one measured build each before statistics collection. Do not add repeated
copies of this build to timings. No cold-cache claim. SQL schema contains only
the queried table, with unique order_no and JSON payload (SQLite text).
No update, constraint, simultaneous client or storage efficiency comparison.
EXPLAIN after each series is indicative, not an instrumented execution plan.

Run bash .scratch/2026-12-16-indexed/run.sh [fresh-output-dir] at repo root
using the Linux release and environment from ../2026-12-16-capacity/issues.md.
8-call smoke then 32 series. All 5,120 ordered results matched. See logs/score.out.
SQLite 3.53.4 took 1.57–2.05 ms per 160-call series, PostgreSQL 18.7
32.17–34.33 ms, default 138.85–148.17 ms, RAM only 28.43–38.69 ms. Adding
the single measured SQL build (2.54/3.16 ms respectively) does not reverse
the default comparison. RAM and PG overlap. Each default series traversed
4 scans, 38 secondary and 118 covering reads. Changing keys did not restart
learning. Last-60 default medians (101–154 us) beat PG (157–199 us) in these
runs but trailed SQLite (9–11 us). Transport, driver and JSON parsing differ.
Freshly vacuumed index-only PG, warm SQL data and a single narrow projection
limit inference. No general engine ranking or write-side break-even inferred.
