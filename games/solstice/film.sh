#!/usr/bin/env bash
# Run from repository root. The encoder streams the raw capture instead of storing ~10 GB.
set -euo pipefail
here="$(dirname "$0")"
out="${1:-captures/solstice/portal}"
mkdir -p "$out"
if [[ "${ENCODE_ONLY:-}" != 1 ]]; then
  cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example solstice
  tools/world-viewer/target/debug/examples/solstice --dest "$out" \
    --width 1920 --height 1080 --fps 30 --film --shots 0,1.2,4,5.7,6.4,6.9,7.5,9,12.2,12.9,13.4,14.4,15.7,17.3,18.6,20.2,21.6,22.6,23.3,23.9,24.3,24.6,24.9,25.3,25.8,26.4,27,29,30,30.8,31.7,32.7,33,33.8,34.7,35.4,35.9,36.8,38.8,39.5,40.6,42,44,45.5 \
    | ffmpeg -v error -y -f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i pipe:0 -an \
             -c:v libx264 -crf 14 -preset veryfast -threads 5 -pix_fmt yuv420p "$out/master.mp4"
fi
python3 "$here/score.py" "$out"
cd "$out"
fade='fade=in:st=0:d=0.45,fade=out:st=44.6:d=1.4'
for spec in '1280:720 3400k 30 128k solstice' '640:360 115k 18 40k solstice-small'; do
  read -r size bits fps audio stem <<< "$spec"
  opts=(-v error -y -i master.mp4 -i score.wav -vf "fps=$fps,scale=$size:flags=lanczos,$fade" -c:v libx264 -threads 4 -preset fast -pix_fmt yuv420p -b:v "$bits" -passlogfile "$stem")
  ffmpeg "${opts[@]}" -pass 1 -an -f null /dev/null
  ffmpeg "${opts[@]}" -pass 2 -c:a aac -b:a "$audio" -movflags +faststart "$stem.mp4"
done
ffmpeg -v error -y -i master.mp4 -i score.wav -vf "$fade" -c:v libx264 -preset veryfast -crf 17 -threads 5 -pix_fmt yuv420p -c:a aac -b:a 192k -movflags +faststart solstice-1080p.mp4
