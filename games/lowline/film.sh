#!/usr/bin/env bash
# Stream the route to the encoder so a full capture fits a small working drive.
set -euo pipefail
out=captures/lowline
mkdir -p "$out/film"
if [[ ${ENCODE_ONLY:-0} != 1 ]]; then
  cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example lowline
  tools/world-viewer/target/debug/examples/lowline --assets "$out" --dest "$out/film" \
    --width 1920 --height 1080 --fps 30 --film \
    --shots 0,1,2,3.5,4,5.7,6.3,7,7.5,8.1,9.8,10.2,11,11.6,12.3,13.8,14.1,15.2,15.6,16,16.4,17.2,17.5,18,19.5,20.2,21,22.5,23.4,24.2,25,26,27.5,28,29,30.6,31.2,32.3,33.5,35,36,37,38,39.5 \
    | ffmpeg -v error -y -f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i pipe:0 -an \
        -c:v libx264 -crf 15 -preset veryfast -threads 5 -pix_fmt yuv420p "$out/film/master.mp4"
fi
"${PYTHON:-python3}" games/lowline/mix.py "$out"
cd "$out/film"
filter='fade=in:st=0:d=0.55,fade=out:st=38.6:d=1.4'
ffmpeg -v error -y -i master.mp4 -i ../mix.wav -vf "$filter" -pix_fmt yuv420p -c:v libx264 -preset veryfast -crf 17 -threads 5 -c:a aac -b:a 192k -movflags +faststart lowline-1080.mp4
for spec in '1280:720 2370k 128k lowline' '640:360 476k 72k lowline-lite';do
  read -r size bitrate audio name <<< "$spec"
  flags=(-y -v error -i master.mp4 -i ../mix.wav -vf "scale=$size:flags=lanczos,$filter" -c:v libx264 -threads 5 -preset fast -pix_fmt yuv420p -b:v "$bitrate" -passlogfile "$name")
  ffmpeg "${flags[@]}" -pass 1 -an -f null /dev/null
  ffmpeg "${flags[@]}" -pass 2 -c:a aac -b:a "$audio" -movflags +faststart "$name.mp4"
done
