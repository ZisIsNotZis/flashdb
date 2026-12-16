#!/bin/bash
set -eu
cd "$(dirname "$0")/../.."
python .scratch/2026-12-16-barriers/probe.py "${1:?path to extracted Linux package}" "${@:2}"
