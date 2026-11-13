param([switch]$Fetch)
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
Set-Location $repo
. (Join-Path $repo 'scripts/windows-dev-env.ps1')
[System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = [System.Diagnostics.ProcessPriorityClass]::BelowNormal
if ($Fetch) {
    & cargo --config (Join-Path $PSScriptRoot 'cargo-mirror.toml') fetch --locked 2>&1 | ForEach-Object { $_.ToString() }
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
& cargo --config (Join-Path $PSScriptRoot 'cargo-mirror.toml') build --locked --offline -p flashdb-engine --example whole_request --bin flashdb-query --bin flashdb-db --bin flashdb-session 2>&1 | ForEach-Object { $_.ToString() }
exit $LASTEXITCODE
