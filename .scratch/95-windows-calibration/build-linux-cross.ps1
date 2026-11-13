param([switch]$InitializeLock)
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
Set-Location $repo
. (Join-Path $repo 'scripts/windows-dev-env.ps1')
$env:RUSTC_WRAPPER = Join-Path $flashdbToolRoot 'host-rustc-wrapper.exe'
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = $flashdbLinker
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS = '-C linker-flavor=ld -C link-self-contained=yes'
$manifest = Join-Path $PSScriptRoot 'linux-cross-probe/Cargo.toml'
if ($InitializeLock) {
    Copy-Item -LiteralPath (Join-Path $repo 'Cargo.lock') -Destination (Join-Path $PSScriptRoot 'linux-cross-probe/Cargo.lock')
    & cargo --config .scratch/94-native-platform/cargo-mirror.toml build --offline --release --manifest-path $manifest --target-dir target --target x86_64-unknown-linux-musl 2>&1 | ForEach-Object { $_.ToString() }
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
& cargo --config .scratch/94-native-platform/cargo-mirror.toml build --locked --offline --release --manifest-path $manifest --target-dir target --target x86_64-unknown-linux-musl 2>&1 | ForEach-Object { $_.ToString() }
exit $LASTEXITCODE
