#!/bin/bash
set -euo pipefail
ticket=$(cd "$(dirname "$0")" && pwd)
cd "$ticket/../.."
d=$(mktemp -d)
mkdir -p "$d/source/bench" "$d/before"
cp -R Cargo.toml Cargo.lock engine "$d/source/"
cp -R bench/nvme-bench "$d/source/bench/"
export CARGO_TARGET_DIR="$d/target"
trap 'cargo clean --target-dir "$CARGO_TARGET_DIR"' EXIT
build() {
    cargo build --locked --release -j2 --bin flashdb-db --bin flashdb-session
}
(
    cd "$d/source"
    git apply "$ticket/before.patch"
    build
)
cp "$CARGO_TARGET_DIR"/release/flashdb-{db,session} "$d/before/"
cargo clean --target-dir "$CARGO_TARGET_DIR" -p flashdb-engine --release
build
if cmp -s "$d/before/flashdb-session" "$CARGO_TARGET_DIR/release/flashdb-session"; then echo "control and candidate binaries identical" >&2; exit 1; fi
python "$ticket/selector.py" --before "$d/before" --after "$CARGO_TARGET_DIR/release" --work "$HOME/.cache" "$@"
