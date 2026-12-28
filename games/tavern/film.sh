#!/usr/bin/env bash
# Run from the repository root after building the tavern example.
set -euo pipefail
out=${1:-captures/tavern/reel}
width=${2:-1280}
height=${3:-720}
frames=${4:-600}
shift "$(( $# < 4 ? $# : 4 ))"
mkdir -p "$out"
bin=${TAVERN_BIN:-tools/world-viewer/target/debug/examples/tavern}
# Pipe the native RGBA stream to keep a ten-minute take off the scratch disk.
"$bin" --output "$out" --width "$width" --height "$height" --frames "$frames" \
    --ticks 2 --record --sound "$@" | \
  ffmpeg -nostdin -loglevel error -y -f rawvideo -pix_fmt rgba -s "${width}x${height}" \
    -r 30 -i pipe:0 -an -c:v libx264 -threads 3 -crf 18 -preset veryfast \
    -pix_fmt yuv420p "$out/picture.mp4"
ffmpeg -nostdin -loglevel error -y -i "$out/picture.mp4" -f s16le -ar 48000 -ac 2 \
  -i "$out/audio.pcm" -c:v copy -c:a aac -b:a 144k -movflags +faststart "$out/hart.mp4"
rm "$out/picture.mp4" "$out/audio.pcm"
