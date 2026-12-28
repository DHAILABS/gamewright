#!/usr/bin/env bash
# From the repository root after cooking games/tower/tower.py.
set -euo pipefail
CARGO_INCREMENTAL=0 cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example tower

dir=captures/tower
tools/world-viewer/target/debug/examples/tower --film --width 1920 --height 1080 --shots 0.67,2.1,3.4,5.5,8.4,10.4,11.5,12.9,15.5,17.5,19.8,21.66,23.53,24.8,25.7,27.7 | ffmpeg -y -v error -f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i pipe:0 -an -c:v libx264 -preset veryfast -crf 15 -threads 6 -pix_fmt yuv420p "$dir/master.mp4"
ffmpeg -y -v error -i "$dir/master.mp4" -f s16le -ar 48000 -ac 2 -i "$dir/mix.pcm" -c:v copy -af "afade=t=out:st=27.24:d=0.76,alimiter=limit=0.92" -c:a aac -b:a 192k -movflags +faststart "$dir/The-Second-Moon.mp4"
ffmpeg -y -v error -i "$dir/The-Second-Moon.mp4" -vf scale=1280:720 -c:v libx264 -threads 5 -preset medium -crf 20 -maxrate 4000k -bufsize 5M -pix_fmt yuv420p -movflags +faststart -c:a aac -b:a 144k "$dir/The-Second-Moon-720p.mp4"
