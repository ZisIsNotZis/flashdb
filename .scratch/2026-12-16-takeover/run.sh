#!/bin/bash
set -eu
cd "$(dirname "$0")/../.."
CARGO_TARGET_DIR=$(mktemp -d)/target
export CARGO_TARGET_DIR
trap 'cargo clean --target-dir "$CARGO_TARGET_DIR"' EXIT
python -m unittest harness/tests/test_delivery_checks.py
cargo test --workspace --locked -j 2
python bench/learned-covering/measure_steady.py --bin-dir "$CARGO_TARGET_DIR/debug" --work "$CARGO_TARGET_DIR/smoke" --rounds 1 --reads 100
