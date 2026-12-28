#!/usr/bin/env bash
# Each run samples the same 40 seconds at the indicated frequency.
set -euo pipefail
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example lowline
bin=tools/world-viewer/target/debug/examples/lowline
out=captures/lowline/bench
for spec in 'economy 960 540 60' 'economy 1280 720 30' 'full 1280 720 15'; do
    read -r quality width height hz <<< "$spec"
    "$bin" --quality "$quality" --width "$width" --height "$height" --fps "$hz" \
        --benchmark --dest "$out/$quality-$height"
done
python3 games/lowline/report.py "$out"/*/ >"$out/results.json"
