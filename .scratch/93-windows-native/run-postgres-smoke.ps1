$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$toolRoot = if ($env:FLASHDB_TOOL_ROOT) { $env:FLASHDB_TOOL_ROOT } else { Join-Path $env:LOCALAPPDATA 'flashdb/tools' }
$pgCtl = Join-Path $toolRoot 'pgsql/bin/pg_ctl.exe'
$data = Join-Path $toolRoot 'pgdata'
$serverLog = Join-Path $toolRoot 'pg-server.log'
if (-not (Test-Path -LiteralPath $pgCtl)) { throw 'Local PostgreSQL binary bundle is absent; see issues.md.' }
if (-not (Test-Path -LiteralPath (Join-Path $data 'PG_VERSION'))) { throw 'Local development cluster is not initialized; see issues.md.' }
& $pgCtl -D $data status *> $null
if ($LASTEXITCODE -eq 0) { throw 'Cluster already running; this smoke only manages a server it starts itself.' }
$started = $false
Push-Location $repo
try {
    $proc = Start-Process -FilePath $pgCtl -ArgumentList @('-D', ('"' + $data + '"'), '-l', ('"' + $serverLog + '"'), '-o', '"-h 127.0.0.1 -p 55439"', '-w', 'start') -WindowStyle Hidden -PassThru
    # Start-Process -Wait waits for descendants too, including the server. Wait only for pg_ctl.
    $proc.WaitForExit()
    $proc.Refresh()
    if ($proc.ExitCode -ne 0) { throw 'PostgreSQL startup failed; inspect pg-server.log.' }
    $started = $true
    & uv run --project harness --frozen python (Join-Path $PSScriptRoot 'pg-smoke.py')
    if ($LASTEXITCODE -ne 0) { throw 'PostgreSQL functional smoke failed.' }
} finally {
    if ($started) {
        & $pgCtl -D $data -m fast -w stop
        if ($LASTEXITCODE -ne 0) { Write-Error 'PostgreSQL shutdown failed.' }
    }
    Pop-Location
}
