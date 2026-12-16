#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${PG_BIN:?Set PG_BIN to the private PostgreSQL 18 bin directory}"
out=${1:-$(mktemp -d)}
mkdir -p "$out"
echo "$out"
work=${WORK:-$HOME/.cache}
bin=$(mktemp -d "$work/flashdb-release.XXXXXXXX")
trap 'rm -rf -- "$bin"' EXIT
release=flashdb-0.1.0-x86_64-unknown-linux-gnu
zip=target/native/$release-f2f6567b3b2b.zip
echo "f2f6567b3b2b1d524f2794a5cee406c0b801863c053f7ae9b5e5e3f6df0889de  $zip" | sha256sum -c -
unzip -q "$zip" -d "$bin"
python bench/priced-order/test_capacity.py
set -C
for mode in smoke curve hold; do
    python bench/priced-order/capacity.py --mode "$mode" --bin-dir "$bin/$release" \
        --pg-bin "$PG_BIN" --work "$work" > "$out/$mode.out" 2> "$out/$mode.err"
done
python bench/priced-order/score_capacity.py "$out" > "$out/score.out"
