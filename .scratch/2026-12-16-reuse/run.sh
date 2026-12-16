#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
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
set -C
for mode in smoke formal; do
    flags=()
    if [[ $mode == smoke ]]; then flags+=(--smoke); fi
    python bench/learned-covering/measure_reuse.py "${flags[@]}" --bin-dir "$bin/$release" \
        --work "$work" > "$out/$mode.out" 2> "$out/$mode.err"
done
python .scratch/2026-12-16-reuse/score.py "$out/formal.out" > "$out/score.out"
