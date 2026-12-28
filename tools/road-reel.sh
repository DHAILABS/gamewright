#!/bin/bash
# Make a 30 second highlights reel in twelve cuts from the guided journey.
# Requires Bash, FFmpeg with libx264 and a built Long Road binary.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=$(realpath "${1:-$root/tools/world-viewer/target/debug/long-road}")
base="$root/captures/road"
mkdir -p "$base"
tmp=$(mktemp -d "$base/reel.XXXXXX")
trap 'rm -r -- "$tmp"' EXIT
cd "$root/games/long-road"
unset GW_ROAD_SERVER GW_ROAD_RATE
export LC_NUMERIC=C
"$bin" --score "$tmp/score.wav" 624
# Include the approach and 37 frames after each spell. The travel shots fall between encounters.
for tick in 0 2208 5200 7440 11000 13755 18753 21410 27580 30129 33298 37227; do
    start=$((tick>0 ? tick*2/5-23 : 0))
    seconds=$(awk -v n="$start" 'BEGIN {printf "%.6f",n/24}')
    "$bin" --quality high --record "$tmp/$tick" --start "$start" --frames 60 --fps 24
    ffmpeg -v error -framerate 24 -start_number "$start" -i "$tmp/$tick/%05d.png" \
        -ss "$seconds" -t 2.5 -i "$tmp/score.wav" -c:v libx264 -pix_fmt yuv420p -threads 3 \
        -preset veryfast -crf 14 -af afade=t=in:st=0:d=0.04,afade=t=out:st=2.38:d=0.12 \
        -c:a pcm_s16le -t 2.5 "$tmp/$tick.mkv"
    echo "file '$tick.mkv'" >> "$tmp/list"
    rm -r -- "$tmp/$tick"
done
ffmpeg -v error -f concat -safe 1 -i "$tmp/list" -c:v copy -c:a aac -b:a 160k \
    -movflags +faststart "$tmp/The-Long-Road.mp4"
encode() {
    local target="$tmp/road-$1.mp4"
    local opts=(-v error -y -i "$tmp/The-Long-Road.mp4" -vf "fps=$2,scale=$3:flags=lanczos"
        -threads 3 -c:v libx264 -b:v "$4" -preset medium -passlogfile "$tmp/pass")
    ffmpeg "${opts[@]}" -pass 1 -an -f mp4 /dev/null
    ffmpeg "${opts[@]}" -pass 2 -c:a aac -b:a "$5" -movflags +faststart "$target"
    ffmpeg -v error -xerror -i "$target" -f null -
}
encode small 16 448:280 191k 44k
encode compact 24 960:600 818k 80k
mv "$tmp"/*.mp4 "$base/"
