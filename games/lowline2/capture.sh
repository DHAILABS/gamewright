#!/usr/bin/env bash
# Run at the repository root after cooking the workshop.
set -euo pipefail
dir=captures/lowline2
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example lowline2
tools/world-viewer/target/debug/examples/lowline2 --film --web \
  --width 1920 --height 1080 --fps 30 \
  --shots 0.7,3.4,5.4,6.4,7.4,9.8,11.8,14.1,17.4,19.7,22.8,25,26.3,29.8,33.4,35.2,36.9,38.4,39.8,40.4,41.2,42,44.8,45.8,48.2,50.5 \
  | ffmpeg -y -v error -f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i pipe:0 -an \
    -c:v libx264 -preset veryfast -crf 15 -threads 6 -pix_fmt yuv420p "$dir/master.mp4"
