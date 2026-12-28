#!/bin/bash
# Make a 30 second highlights reel in twelve cuts from the guided journey.
# Requires Bash, FFmpeg with libx264 and a built Kingdom binary. Pass --shattered for Alpha 3.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
game=living-kingdom
title=The-Living-Kingdom
prefix=kingdom
if [[ ${1:-} == --shattered ]]; then
    shift
    game=shattered-kingdom
    title=The-Shattered-Kingdom
    prefix=shattered
fi
bin=$(realpath "${1:-$root/tools/world-viewer/target/debug/$game}")
base="$root/captures/$prefix"
mkdir -p "$base"
tmp=$(mktemp -d "$base/reel.XXXXXX")
trap 'rm -r -- "$tmp"' EXIT
cd "$root/games/kingdom"
unset GW_KINGDOM_SERVER GW_KINGDOM_RATE GW_KINGDOM_HD GW_KINGDOM_RULES
export LC_NUMERIC=C
# Game ticks advance at 30 Hz and the camera renders at 24 fps.
ticks=(0 339 873 2040 5965 7329 11960 16752 19738 22750 29649 35968)
if [[ $game == shattered-kingdom ]]; then
    # Synchronized with the current playthrough, including a ride and mid-river shot.
    "$bin" --check > "$tmp/route.json"
    mapfile -t ticks < <(python3 - "$tmp/route.json" <<'PYREEL'
import json, sys
with open(sys.argv[1]) as file:
    stops = dict(json.load(file)["stops"])
for index, offset in [(0,-345),(0,0),(2,3),(5,219),(9,0),(19,-74),
                      (26,0),(37,-28),(39,0),(41,0),(49,0),(52,0)]:
    print(max(0, stops[index] + offset))
PYREEL
)
    [[ ${#ticks[@]} -eq 12 ]]
fi
for tick in "${ticks[@]}"; do
    start=$((tick>0 ? tick*4/5-23 : 0))
    "$bin" --score "$tmp/$tick.wav" $((start*5/4)) 75
    "$bin" --quality high --record "$tmp/$tick" --start "$start" --frames 60 --fps 24
    ffmpeg -v error -framerate 24 -start_number "$start" -i "$tmp/$tick/%05d.png" \
        -i "$tmp/$tick.wav" -c:v libx264 -pix_fmt yuv420p -threads 3 \
        -preset veryfast -crf 14 -af afade=t=in:st=0:d=0.04,afade=t=out:st=2.38:d=0.12 \
        -c:a pcm_s16le -t 2.5 "$tmp/$tick.mkv"
    echo "file '$tick.mkv'" >> "$tmp/list"
    rm -r -- "$tmp/$tick"
done
ffmpeg -v error -f concat -safe 1 -i "$tmp/list" -c:v copy -c:a aac -b:a 160k \
    -movflags +faststart "$tmp/$title.mp4"
if [[ $game == shattered-kingdom ]]; then
    # No fades to black in this route. Exclude the HUD, which still looked
    # fine when the camera went inside a tower on the Lark Hollow approach.
    python3 - "$tmp/$title.mp4" <<'PYFRAMES'
import subprocess, sys

pixels = subprocess.check_output([
    "ffmpeg", "-v", "error", "-xerror", "-i", sys.argv[1],
    "-vf", "crop=iw*0.8:ih*0.7,scale=64:36", "-pix_fmt", "gray", "-f", "rawvideo", "-"
])
size = 64 * 36
if len(pixels) != 720 * size:
    raise SystemExit("expected 720 frames in the siege reel")
for frame in range(720):
    y = pixels[frame * size:(frame + 1) * size]
    variance = sum(x * x for x in y) / size - (sum(y) / size) ** 2
    if variance < 4 ** 2:
        raise SystemExit(f"inspect shot {frame // 60 + 1}, frame {frame} for camera obstruction")
PYFRAMES
fi
encode() {
    local target="$tmp/$prefix-$1.mp4"
    local opts=(-v error -y -i "$tmp/$title.mp4" -vf "fps=$2,scale=$3:flags=lanczos"
        -threads 3 -c:v libx264 -b:v "$4" -preset medium -passlogfile "$tmp/pass")
    ffmpeg "${opts[@]}" -pass 1 -an -f mp4 /dev/null
    ffmpeg "${opts[@]}" -pass 2 -c:a aac -b:a "$5" -movflags +faststart "$target"
    ffmpeg -v error -xerror -i "$target" -f null -
}
encode small 16 448:280 191k 44k
encode compact 24 960:600 818k 80k
mv "$tmp"/*.mp4 "$base/"
