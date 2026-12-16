#!/bin/bash
set -eu
cd "$(dirname "$0")/../.."
d=$(mktemp -d)
export CARGO_TARGET_DIR="$d/target"
trap 'cargo clean --target-dir "$CARGO_TARGET_DIR"' EXIT
cargo build --locked --release -j2 --bin flashdb-db --bin flashdb-session
python bench/learned-covering/measure_deferred.py --bin-dir "$CARGO_TARGET_DIR/release" --work "$HOME/.cache" "$@"
