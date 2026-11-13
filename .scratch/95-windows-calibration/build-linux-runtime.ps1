$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
Set-Location $repo
. (Join-Path $repo 'scripts/windows-dev-env.ps1')
$env:RUSTC_WRAPPER = Join-Path $flashdbToolRoot 'host-rustc-wrapper.exe'
& rustc --edition 2021 (Join-Path $repo '.scratch/94-native-platform/host-rustc-wrapper.rs') -C linker-flavor=ld -C link-self-contained=yes -C ('linker=' + $flashdbLinker) -o $env:RUSTC_WRAPPER
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = $flashdbLinker
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS = '-C linker-flavor=ld -C link-self-contained=yes'
$selectedTests = @('adaptive_grouping','btree_model','constraint_pay_for_use','cost_transition','logical_model','logical_references','ordered_layouts','pagination','stateful_program','working_budget')
$testArguments = @('--config','.scratch/94-native-platform/cargo-mirror.toml','test','--locked','--offline','--release','-p','flashdb-engine','--lib','--no-run','--target','x86_64-unknown-linux-musl','--message-format=json')
foreach ($selectedTest in $selectedTests) { $testArguments += @('--test',$selectedTest) }
& cargo @testArguments 2> (Join-Path $PSScriptRoot 'linux-test-build.stderr') | Set-Content -LiteralPath (Join-Path $PSScriptRoot 'linux-test-artifacts.jsonl') -Encoding utf8
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
& cargo --config .scratch/94-native-platform/cargo-mirror.toml build --locked --offline --release --target x86_64-unknown-linux-musl --bin flashdb-db --bin flashdb-session 2>&1 | ForEach-Object { $_.ToString() }
exit $LASTEXITCODE
