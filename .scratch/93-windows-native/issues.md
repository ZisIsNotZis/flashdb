# Native Windows continuation — 2026-11-12

Authority: the user's current conversation clarifies the useful-database product intent and
authorizes Rust/Cargo, SQLite and PostgreSQL setup, preferably without WSL. Current intent is
recorded in docs/2_GOAL.md; old Linux performance records keep their original conditions.

## Environment and tooling

- Windows reports 32,961,912 KiB visible physical memory, about 31.4 GiB; approximately 10.8 GiB
  was available at the initial observation. Installed capacity is not this task's memory budget.
- SQLite 3.53.1 is already available through the harness's uv-managed Python. An in-memory
  create/insert/update/rollback check passed: sqlite-smoke.json. This is functionality only.
- Rust/Cargo 1.99.1 native x86_64-pc-windows-gnu are installed project-locally under
  .tmp/windows-tools/{cargo,rustup-native}. No global PATH, Visual Studio, WSL or system feature
  was installed. scripts/windows-dev-env.ps1 activates the local environment for a shell and
  selects Rust's bundled GNU linker/runtime. Additional C/C++ dependencies may require separate
  tools; this setup is intended for the project's current pure-Rust dependencies.
  rust-smoke.out records both version readbacks and a dependency-free Cargo program successfully
  compiled, linked and executed natively. Stable Rust uses linker-flavor=ld and the bundled
  gcc-ld/ld.lld.exe entry point; gnu-lld requires unstable options and the generic rust-lld.exe
  entry point does not select a driver automatically. No external LLVM bundle is required.
- The compiler archive's SHA-256 matches Rust's HTTPS release manifest:
  a48f186defb3d57538b34e14a24a94f6e29906f191630b627dcb091198bae438
  Source: https://static.rust-lang.org/dist/channel-rust-stable.toml
  Compiler: https://static.rust-lang.org/dist/2026-10-15/rustc-1.99.1-x86_64-pc-windows-gnu.tar.xz
- EDB's binary download endpoint failed TLS/connection attempts on this host. A reduced native
  Windows test bundle was obtained from the Zonky project via Maven Central, not claimed as
  the final benchmark distribution:
  https://repo.maven.apache.org/maven2/io/zonky/test/postgres/embedded-postgres-binaries-windows-amd64/18.6.0/embedded-postgres-binaries-windows-amd64-18.6.0.jar
  SHA-256 b7ef2d03588e0439f0d0a2250f43905f7464f1e96ace47703ceaf79094198150,
  checked against the repository's .sha256 sidecar. Provenance is the same distribution channel,
  not an independent reproducible-build attestation.
- PostgreSQL readback: 18.6 on x86_64-windows, compiled by msvc-19.44.35228, 64-bit.
  initdb used UTF8 / C locale, local development trust auth; the server listens only on
  127.0.0.1:55439 when explicitly started. No Windows service is registered. Transaction
  rollback passed; fsync=on and synchronous_commit=on. postgres-smoke.out is the saved output.
  The smoke stopped its server afterward.

## Reproduction

From the repository root, use a process-local PowerShell execution-policy option (no permanent
policy change):

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -Command '. ./scripts/windows-dev-env.ps1; rustc --version; cargo --version'
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .scratch/93-windows-native/run-postgres-smoke.ps1
```

This starts only the prepared project-local cluster, tests it through libpq using pg-smoke.py,
and stops it in finally. It refuses to manage an already running cluster. Binary bundles and
the initialized disposable cluster are ignored local state under .tmp, not committed artifacts.
To reinitialize an absent cluster after unpacking the bundle:

```powershell
.tmp/windows-tools/pgsql/bin/initdb.exe -D .tmp/windows-tools/pgdata -U flashdb_dev -A trust -E UTF8 --locale=C
```

## Boundaries and next action

The engine has not been ported. Unix FileExt imports exist in tile/manifest/WAL and a corruption
test. Windows FileExt seek_read/seek_write affect the current file cursor, unlike Unix positional
IO; a mechanical substitution is not a verified concurrent-IO implementation. Parent-directory
sync, file retirement with live handles, and crash ordering need an explicit backend contract.
Linux /proc counters, systemd scopes, O_DIRECT device calibration and loadavg guards are not
native Windows instruments. Missing observations must remain unknown.

Next useful implementation is a bounded native platform backend with positional-IO and durable
publication tests, followed by the representative whole-request/API slice. Recalibrate host
costs before ranking layouts. Windows functional results and timings cannot certify Linux
performance or physical power-loss durability. No GPU work or system-wide cache purge was run.
