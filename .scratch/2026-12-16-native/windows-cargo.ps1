$ErrorActionPreference="Stop"
$base=$env:FLASHDB_LOCAL_TOOLS
if (-not $base) { throw "Set FLASHDB_LOCAL_TOOLS to the local Windows tool directory" }
$env:Path="$base\binutils\bin;$base\tools\bin;$env:SystemRoot\system32;$env:SystemRoot"
$env:CARGO_HOME="$base\home"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$base\tools\lib\rustlib\x86_64-pc-windows-gnu\bin\rust-lld.exe"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C link-self-contained=yes"
& "$base\tools\bin\cargo.exe" @args
exit $LASTEXITCODE
