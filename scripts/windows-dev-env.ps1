# Dot-source from PowerShell to use the project-local native Windows Rust toolchain.
$flashdbRepo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$flashdbToolRoot = if ($env:FLASHDB_TOOL_ROOT) { $env:FLASHDB_TOOL_ROOT } else { Join-Path $env:LOCALAPPDATA 'flashdb/tools' }
$env:RUSTUP_HOME = Join-Path $flashdbToolRoot 'rustup'
$env:CARGO_HOME = Join-Path $flashdbToolRoot 'cargo'
$flashdbToolchain = Join-Path $env:RUSTUP_HOME 'toolchains/1.99.1-x86_64-pc-windows-gnu'
$flashdbLinker = Join-Path $flashdbToolchain 'lib/rustlib/x86_64-pc-windows-gnu/bin/gcc-ld/ld.lld.exe'
if (-not (Test-Path -LiteralPath $flashdbLinker)) { throw 'Persistent Rust toolchain is absent or incomplete; run uv run --project harness --frozen python .scratch/94-native-platform/restore-rust.py.' }
$env:PATH = (Join-Path $env:CARGO_HOME 'bin') + ';' + $env:PATH
$flashdbDlltoolBin = Join-Path $flashdbToolRoot 'binutils/bin'
if (Test-Path -LiteralPath (Join-Path $flashdbDlltoolBin 'dlltool.exe')) {
    # Modern Windows raw-dylib bindings need import-library generation even
    # when all application dependencies are Rust. Keep it process-local.
    $env:PATH = $flashdbDlltoolBin + ';' + $env:PATH
}
# The project currently has pure-Rust dependencies. Use Rust's bundled GNU linker/runtime
# rather than requiring a global Visual Studio or MinGW installation.
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $flashdbLinker
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = '-C linker-flavor=ld -C link-self-contained=yes'
if (-not $env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '1' }
