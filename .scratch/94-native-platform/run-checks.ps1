param([ValidateSet('focused','workspace')][string]$Suite = 'focused')
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
Set-Location $repo
. (Join-Path $repo 'scripts/windows-dev-env.ps1')
[System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = [System.Diagnostics.ProcessPriorityClass]::BelowNormal
$env:CARGO_BUILD_JOBS = '1'
$sourceRecord = Join-Path $PSScriptRoot ($Suite + '-source.json')
& uv run --project harness --frozen python (Join-Path $PSScriptRoot 'source-snapshot.py') write $sourceRecord
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$arguments = @('--config', (Join-Path $PSScriptRoot 'cargo-mirror.toml'), 'test', '--locked', '--offline')
if ($Suite -eq 'workspace') {
    $arguments += '--workspace'
} else {
    $arguments += @('-p','flashdb-engine','--lib','--test','read_request','--test','logical_model','--test','adaptive_reads','--test','order_no_index','--test','compaction_job')
}
$arguments += @('--','--test-threads=1')
& cargo @arguments 2>&1 | ForEach-Object { $_.ToString() }
$checkExit = $LASTEXITCODE
if ($checkExit -ne 0) { exit $checkExit }
& uv run --project harness --frozen python (Join-Path $PSScriptRoot 'source-snapshot.py') verify $sourceRecord
exit $LASTEXITCODE
