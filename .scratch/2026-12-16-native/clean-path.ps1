param([Parameter(Mandatory=$true)][string]$Archive, [Parameter(Mandatory=$true)][string]$Destination)
$ErrorActionPreference = 'Stop'
$env:Path = "$env:SystemRoot\System32;$env:SystemRoot"
Expand-Archive -LiteralPath $Archive -DestinationPath $Destination
$folder = @(Get-ChildItem -LiteralPath $Destination -Directory)
if ($folder.Count -ne 1) { throw 'unexpected archive root' }
Set-Location -LiteralPath $folder[0].FullName
$manifest = Get-Content -Raw -LiteralPath BUILD.json | ConvertFrom-Json
foreach ($file in $manifest.files.PSObject.Properties) {
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $file.Name).Hash -ne $file.Value) {
        throw "hash mismatch: $($file.Name)"
    }
}
function Invoke-FlashOrder([string]$Verb, [string]$InputFile) {
    $json = & .\flashdb-db.exe $Verb ..\demo "examples\$InputFile.json"
    if ($LASTEXITCODE -ne 0) { throw "CLI exit $LASTEXITCODE" }
    return $json | ConvertFrom-Json
}
$created = Invoke-FlashOrder create server-priced-order-schema
if ($created.backend -ne 'btree') { throw 'wrong backend' }
$seed = Invoke-FlashOrder atomic server-priced-order-seed
if ($seed.main.status -ne 'committed') { throw 'seed' }
$result = Invoke-FlashOrder atomic server-priced-order
if ($result.main.status -ne 'committed' -or $result.returned.order[0].total -ne 1095 -or $result.returned.lines.Count -ne 3) { throw 'order' }
$cancel = Invoke-FlashOrder atomic cancel-priced-order
if ($cancel.main.status -ne 'committed' -or $cancel.returned.products[0].stock -ne 10 -or $cancel.returned.products[1].stock -ne 20) { throw 'stock' }
$inspect = '{"op":"inspect"}' | .\flashdb-session.exe ..\demo
if ($LASTEXITCODE -ne 0 -or -not ($inspect | ConvertFrom-Json).ok) { throw 'session' }
Write-Output "Windows clean PATH, manifest verified, order 1095, stock A=10 B=20, JSONL reopen passed"
