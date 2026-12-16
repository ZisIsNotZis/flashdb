# Flashdb native release source
Single-node research prototype. One intent can read stored prices, apply stock changes,
write order lines and return the committed result. See docs/7_INTERFACE.md for limits.

Use Python 3.11+ and a native x86-64 Rust toolchain (tested with Rust 1.100.1 Linux GNU
and 1.99.1 Windows GNU). From this directory run:

    python scripts/package-native.py

Use --offline only with dependencies already cached. Each invocation builds one host
archive, checks both backends and the catalog join after extraction, and prints a SHA-256.
Extract the ZIP and follow README.txt in the extracted folder. On Linux use unzip.
The GNU Linux executable needs glibc 2.34 or newer and libgcc_s.so.1.

Windows GNU with the project-local Rust layout can dot-source scripts/windows-dev-env.ps1.
For other GNU layouts, make rustc.exe, cargo.exe and GNU dlltool.exe available to this
process. Use Rust's bundled linker if a full MinGW compiler is unavailable:

    $sysroot = rustc --print sysroot
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\bin\rust-lld.exe"
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-C link-self-contained=yes"
    python scripts/package-native.py

This snapshot includes engine sources, tests, examples, interface, packaging script and
locked Cargo workspace. It excludes research logs and external comparison environments.
For the Rust workspace tests run cargo test --workspace --locked -j2.
