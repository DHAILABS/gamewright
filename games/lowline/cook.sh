#!/usr/bin/env bash
# Run in the repository root with the private Meshwright Python package available.
set -euo pipefail
out="${1:-captures/lowline}"
mkdir -p "$out"
for script in foundry taxi courier motion paint city; do
    "${PYTHON:-python3}" "games/lowline/$script.py" "$out"
done
