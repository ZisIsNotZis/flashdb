#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
d=$(mktemp -d)
export CARGO_TARGET_DIR="$d/target"
trap 'cargo clean --target-dir "$CARGO_TARGET_DIR"' EXIT
cargo build --locked --release -j2 --bin flashdb-db --bin flashdb-session
args=(--bin-dir "$CARGO_TARGET_DIR/release" --work "$HOME/.cache")
for b in 1 4 16; do
    python bench/priced-order/compare.py "${args[@]}" --pg-bin "${PG_BIN:?set PG_BIN}" --batch "$b" --resources "$@"
done
