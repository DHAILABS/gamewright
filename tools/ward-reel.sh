#!/usr/bin/env bash
# Run from anywhere. No window, sound device or intermediate PNG sequence.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-captures/ward}
mkdir -p "$out"
out=$(realpath "$out")
cd tools/world-viewer
cargo build --locked --example ward -j2
ward=${CARGO_TARGET_DIR:-target}/debug/examples/ward
GW_WARD_WAV="$out/ward.wav" "$ward"
# The reel uses the same 16:10 projection as the live demo.
title="between(t,0.18,2.8)*min(1,min((t-0.18)/0.53,(2.8-t)/0.5))"
filters="fade=in:st=0:d=0.45,drawtext=font='DejaVu Serif':text='T H E    L A S T    W A R D':fontsize=65:fontcolor=0xFFF1D8:shadowx=2:shadowy=3:shadowcolor=black@0.82:x=(w-tw)/2:y=h*0.48:alpha='$title',drawtext=font='DejaVu Sans':text='G  A  M  E  W  R  I  G  H  T':fontsize=24:fontcolor=0xFFD492:shadowx=1:shadowy=2:shadowcolor=black@0.92:x=(w-tw)/2:y=h*0.412:alpha='$title',fade=out:st=27.16:d=0.8"
GW_WARD_RGBA=1 "$ward" | ffmpeg -loglevel error -y -f rawvideo -pix_fmt rgba -s 1600x1000 -r 30 -i - \
  -i "$out/ward.wav" -vf "$filters" -af 'afade=t=out:st=26.55:d=1.4' \
  -c:v libx264 -preset veryfast -crf 16 -threads 4 -pix_fmt yuv420p -c:a aac -b:a 192k \
  -metadata title="The Last Ward | Gamewright" -movflags +faststart "$out/ward.mp4"
python3 ../../tools/ward-check.py "$out/ward.mp4"
