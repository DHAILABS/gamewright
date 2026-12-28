#!/usr/bin/env bash
# Run each profile alone. Sync to GPU completion without reading images back.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-captures/ward}
mkdir -p "$out"
out=$(realpath "$out")
(
  cd tools/world-viewer
  cargo build --locked --example ward -j2
  ward=${CARGO_TARGET_DIR:-target}/debug/examples/ward
  unset GW_REDUCED GW_WARD_RGBA GW_WARD_WAV
  for tier in high low reduced; do
    quality=$tier
    if [[ $tier == reduced ]]; then export GW_REDUCED=1; quality=low; fi
    "$ward" --benchmark --quality "$quality" --fps 24 --frames 672 \
      --trace "$out/$tier.jsonl" >"$out/$tier.json"
  done
)
python3 tools/ward-check.py docs/media/last-ward.mp4 --trace "$out"/{high,low,reduced}.jsonl
