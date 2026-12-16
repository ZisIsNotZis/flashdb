# Dot-source from PowerShell to use the project-local native Windows Rust toolchain.
$flashdbRepo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$flashdbToolchainRel = 'rustup/toolchains/1.99.1-x86_64-pc-windows-gnu'
$flashdbLinkerRel = 'lib/rustlib/x86_64-pc-windows-gnu/bin/rust-lld.exe'
$flashdbRestoreHelp = 'run uv run --project harness --frozen python .scratch/94-native-platform/restore-rust.py.'
$flashdbIsToolRoot = {
    param($root)
    if (-not (Test-Path -LiteralPath $root -PathType Container)) { return $false }
    if ((Get-Item -LiteralPath $root -Force -ErrorAction Stop).Attributes -band [IO.FileAttributes]::ReparsePoint) { return $false }
    $toolchain = Join-Path $root $flashdbToolchainRel
    (Test-Path -LiteralPath (Join-Path $root 'cargo/bin/cargo.exe') -PathType Leaf) -and
        (Test-Path -LiteralPath (Join-Path $toolchain 'bin/rustc.exe') -PathType Leaf) -and
        (Test-Path -LiteralPath (Join-Path $toolchain $flashdbLinkerRel) -PathType Leaf)
}
$flashdbToolRoot = $env:FLASHDB_TOOL_ROOT
if (-not $flashdbToolRoot) {
    $flashdbToolParent = Join-Path $env:LOCALAPPDATA 'flashdb'
    $flashdbDefaultRoot = Join-Path $flashdbToolParent 'tools'
    $flashdbRestores = @()
    if (Test-Path -LiteralPath $flashdbToolParent) {
        $flashdbRestores = @(Get-ChildItem -LiteralPath $flashdbToolParent -Filter 'restore-*' -Force -ErrorAction Stop)
    }
    if ($flashdbRestores.Count -gt 1) {
        throw ('Ambiguous FlashDB tool roots: ' + ($flashdbRestores.Name -join ', ') + '. Move stale restore-* entries out of LocalAppData/flashdb, leaving only the intended project installation.')
    }
    if (& $flashdbIsToolRoot $flashdbDefaultRoot) {
        $flashdbToolRoot = $flashdbDefaultRoot
    } else {
        if (Test-Path -LiteralPath $flashdbDefaultRoot) {
            $flashdbDefaultItem = Get-Item -LiteralPath $flashdbDefaultRoot -Force -ErrorAction Stop
            if (-not $flashdbDefaultItem.PSIsContainer -or
                ($flashdbDefaultItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                @(Get-ChildItem -LiteralPath $flashdbDefaultRoot -Force -ErrorAction Stop | Select-Object -First 1).Count) {
                throw 'LocalAppData/flashdb/tools is occupied but is not a complete FlashDB Rust installation. Move it aside after checking its contents, or repair that project installation; nothing was overwritten.'
            }
        }
        if ($flashdbRestores.Count -eq 1) {
            $flashdbToolRoot = $flashdbRestores[0].FullName
        } else {
            $flashdbToolRoot = $flashdbDefaultRoot
        }
    }
}
if (-not (& $flashdbIsToolRoot $flashdbToolRoot)) {
    throw "Persistent Rust toolchain is absent or incomplete in '$flashdbToolRoot'; verify the project root or $flashdbRestoreHelp"
}
$env:RUSTUP_HOME = Join-Path $flashdbToolRoot 'rustup'
$env:CARGO_HOME = Join-Path $flashdbToolRoot 'cargo'
$flashdbToolchain = Join-Path $flashdbToolRoot $flashdbToolchainRel
$flashdbLinker = Join-Path $flashdbToolchain $flashdbLinkerRel
# cargo stays first so it still resolves to this project's CARGO_HOME copy; the
# toolchain bin after it exposes the real rustc, which the restore layout does not
# install as a rustup shim under cargo/bin. Without it `cargo` fails on `rustc -vV`.
$env:PATH = (Join-Path $env:CARGO_HOME 'bin') + ';' + (Join-Path $flashdbToolchain 'bin') + ';' + $env:PATH
$flashdbDlltoolBin = Join-Path $flashdbToolRoot 'binutils/bin'
if (Test-Path -LiteralPath (Join-Path $flashdbDlltoolBin 'dlltool.exe')) {
    # Modern Windows raw-dylib bindings need import-library generation even
    # when all application dependencies are Rust. Keep it process-local.
    $env:PATH = $flashdbDlltoolBin + ';' + $env:PATH
}
# The project currently has pure-Rust dependencies. Use Rust's bundled GNU linker/runtime
# rather than requiring a global Visual Studio or MinGW installation.
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $flashdbLinker
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = '-C link-self-contained=yes'
if (-not $env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '1' }
