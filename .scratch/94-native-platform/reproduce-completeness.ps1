$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
Set-Location $repo
. (Join-Path $repo 'scripts/windows-dev-env.ps1')
[System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = [System.Diagnostics.ProcessPriorityClass]::BelowNormal
$source = & git show 'b71e54805ae8eb52de0f4dd0ec43150fb1bc5fc5:engine/src/request.rs'
if ($LASTEXITCODE -ne 0) { throw 'Historical request source unavailable.' }
[System.IO.File]::WriteAllText((Join-Path $PSScriptRoot 'legacy-repro/src/legacy_request.rs'), ($source -join "`n"), [System.Text.UTF8Encoding]::new($false))
$env:CARGO_TARGET_DIR = Join-Path $repo 'target'
& cargo --config (Join-Path $PSScriptRoot 'cargo-mirror.toml') run --offline --manifest-path (Join-Path $PSScriptRoot 'legacy-repro/Cargo.toml') 2>&1 | ForEach-Object { $_.ToString() }
exit $LASTEXITCODE
