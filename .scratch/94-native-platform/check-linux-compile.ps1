param([switch]$LibraryOnly)
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
Set-Location $repo
. (Join-Path $repo 'scripts/windows-dev-env.ps1')
[System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = [System.Diagnostics.ProcessPriorityClass]::BelowNormal
$wrapper = Join-Path $flashdbToolRoot 'host-rustc-wrapper.exe'
& rustc --edition 2021 (Join-Path $PSScriptRoot 'host-rustc-wrapper.rs') -C linker-flavor=ld -C link-self-contained=yes -C ('linker=' + $flashdbLinker) -o $wrapper 2>&1 | ForEach-Object { $_.ToString() }
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$env:RUSTC_WRAPPER = $wrapper
$checkArguments = @('--config', (Join-Path $PSScriptRoot 'cargo-mirror.toml'), 'check', '--locked', '--offline')
if ($LibraryOnly) { $checkArguments += @('-p','flashdb-engine','--lib') } else { $checkArguments += @('--workspace','--all-targets') }
$checkArguments += @('--target','x86_64-unknown-linux-gnu')
& cargo @checkArguments 2>&1 | ForEach-Object { $_.ToString() }
exit $LASTEXITCODE
