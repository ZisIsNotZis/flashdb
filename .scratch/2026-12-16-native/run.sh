#!/bin/bash
# Run from a WSL shell on a Windows-mounted filesystem. WINDOWS_CARGO must
# invoke the native Windows Cargo/Rust pair and preserve the current directory.
set -euo pipefail
cd "$(dirname "$0")/../.."
ticket=$PWD/.scratch/2026-12-16-native
: "${WINDOWS_CARGO:?set WINDOWS_CARGO to a configured Windows cargo launcher}"
mkdir -p target/native
work=$(mktemp -d "$PWD/target/native/rebuild.XXXXXX")
python scripts/export-native.py --output "$work"
unzip -q "$work"/flashdb-source-*.zip -d "$work"
(
    cd "$work/flashdb-source"
    python -O scripts/package-native.py --output "$work/linux" "$@"
    python -O scripts/package-native.py --cargo "$WINDOWS_CARGO" --output "$work/windows" "$@"
)
python "$ticket/pair.py" "$work"/flashdb-source-*.zip "$work"/linux/*.zip "$work"/windows/*.zip
