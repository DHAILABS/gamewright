#!/usr/bin/env bash
# Run from the Gamewright checkout after wood.py. Only the encoded frames go to disk.
set -euo pipefail
out=captures/autumn
if [[ ${ENCODE_ONLY:-0} != 1 ]];then
  cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example autumn
  tools/world-viewer/target/debug/examples/autumn --fps 24 --film --width 1920 --height 1080 \
    --shots 1,3.35,5.3,8,9.77,12.3,13.7,16.5,17.15,19.7,20.7,21.7,22.85,24,26.2 \
    | ffmpeg -v error -y -f rawvideo -pix_fmt rgba -s 1920x1080 -r 24 -i pipe:0 -an \
    -c:v libx264 -crf 15 -threads 6 -preset veryfast -pix_fmt yuv420p "$out/master.mp4"
fi
cd "$out"
fade='fade=in:st=0:d=0.65,fade=out:st=26.65:d=1.35'
ffmpeg -v error -y -i master.mp4 -i mix.wav -vf "$fade" -pix_fmt yuv420p -c:v libx264 -preset veryfast -crf 17 -threads 6 -c:a aac -b:a 192k -movflags +faststart lovfall-1080.mp4
for spec in "1280:720 2510k 128k lovfall" "768:432 675k 80k lovfall-small";do
  read -r size bitrate audio name <<< "$spec"
  flags=(-y -v error -i master.mp4 -i mix.wav -vf "scale=$size:flags=lanczos,$fade" -c:v libx264 -threads 5 -preset fast -pix_fmt yuv420p -b:v "$bitrate" -passlogfile "$name")
  ffmpeg "${flags[@]}" -pass 1 -an -f null /dev/null
  ffmpeg "${flags[@]}" -pass 2 -c:a aac -b:a "$audio" -movflags +faststart "$name.mp4"
done
