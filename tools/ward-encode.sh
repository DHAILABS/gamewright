#!/usr/bin/env bash
# Distribution encodes from the same verified capture.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-captures/ward}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
encode() {
  local filter=$1 rate=$2 audio=$3 name=$4
  local common=(-loglevel error -y -threads 4 -i "$out/ward.mp4" -vf "$filter" -c:v libx264 -threads 5 -preset medium -pix_fmt yuv420p -b:v "$rate" -passlogfile "$tmp/pass")
  ffmpeg "${common[@]}" -pass 1 -an -f null /dev/null
  ffmpeg "${common[@]}" -pass 2 -c:a aac -b:a "$audio" -movflags +faststart "$out/$name.mp4"
}
encode 'fps=20,scale=512:320:flags=lanczos' 204k 52k last-ward-small
python3 tools/ward-check.py "$out/last-ward-small.mp4" --small
encode 'fps=30' 4250k 160k last-ward
python3 tools/ward-check.py "$out/last-ward.mp4"
