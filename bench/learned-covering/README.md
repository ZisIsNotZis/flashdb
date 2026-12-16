# Learned-covering timing

Four scripts that measure the persisted covering projection through the normal binaries. None of
them patches source, changes a default, or hardcodes a path: each locates `target/release` from its
own location (`--bin-dir` or `FLASHDB_BIN` override it) and seeds its own instance in a temp
directory from `examples/place-order-schema.json`.

```sh
cargo build --release --bins          # from the repository root
python bench/learned-covering/measure_steady.py
```

| script | question | result file |
|---|---|---|
| `measure_steady.py` | Is the steady-state read faster on a learned instance than on the same bytes with learning off? | `run.out` |
| `probe_scope.py` | Does another literal of the same shape reuse the projection? A narrower `select` or `limit`? What happens across reopen and interleaved updates? What does a non-selective filter do? | `probe.out` |
| `probe_reject.py` | Does a filter that matches every row stay `scan`, or does it learn too? | `reject.out` |
| `probe_crash.py` | Does the projection survive a writer killed without closing the session, and does it still serve at speed? | `crash.out` |

The workflow is 5,000 `Order` rows over 100 customers, one `where customer_id=C7`, `limit 100`,
50 rows returned, the same request repeated. Arm A is `--no-adaptation`, which disables the RAM and
the persisted layer together; arm B is the default. Every run's own output records the numbers
quoted in `docs/7_INTERFACE.md`; the `.out` files here are the runs from which those numbers were
taken on this host, and a re-run will differ in the second decimal and in the payback read.

The engine timer (`work.<block>.elapsed_ns`) excludes the learning cost, because the persisted
layer builds after the block window closes. Use the client wall clock for any return-on-investment
statement; the scripts report both.
