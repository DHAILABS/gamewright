#!/usr/bin/env bash
# Finish one film master and make two network-sized copies with byte targets.
set -euo pipefail
export LANG=C.UTF-8
cd captures/lowline2
ffmpeg -v error -y -i view-0204.png -vf scale=1440:-2 -q:v 2 -frames:v 1 shop.jpg
audio_filter='highpass=f=33,alimiter=limit=0.78:attack=5:release=68:level=disabled:latency=true'
ffmpeg -v error -y -i mix.wav -af "$audio_filter" -ar 48000 -c:a aac -b:a 192k music.m4a
bold=/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf
mono=/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf
title="drawtext=fontfile=$mono:text='G A M E W R I G H T    /    F I L M S':fontcolor=8abbb9:fontsize=25:x=(w-tw)/2:y=367"
title+=",drawtext=fontfile=$bold:text='L O W L I N E   II':fontcolor=e4eeeb:fontsize=102:x=(w-tw)/2:y=449"
title+=",drawbox=x=901:y=579:w=118:h=3:c=ff7038:t=fill"
title+=",drawtext=fontfile=$mono:text='S E C O N D    S I G H T':fontcolor=ffa65c:fontsize=39:x=(w-tw)/2:y=635"
title+=",drawtext=fontfile=$mono:text='SOUND    /    CYBERWAVE ORCHESTRA':fontcolor=78a6aa:fontsize=20:x=(w-tw)/2:y=980"
ffmpeg -v error -y -i master.mp4 -i music.m4a -filter_complex \
"[0:v]fade=in:st=0:d=0.44,fade=out:st=50.38:d=0.61,setsar=1[a];color=c=031013:s=1920x1080:d=3:r=30,$title,fade=t=in:st=0:d=0.22,fade=t=out:st=2.38:d=0.61[b];[a][b]concat=n=2:v=1:a=0[v]" \
 -map '[v]' -map 1:a -c:v libx264 -threads 6 -preset veryfast -crf 18 -pix_fmt yuv420p -c:a copy -movflags +faststart Lowline-II.mp4
for scale in "1280:720 2175k 128k 720p" "640:360 356k 64k compact"; do
  read -r size video sound name <<< "$scale"
  opts=(-vf "scale=$size:flags=lanczos" -pix_fmt yuv420p -c:v libx264 -threads 6 -preset fast -b:v "$video" -passlogfile "$name")
  ffmpeg -v error -y -i Lowline-II.mp4 "${opts[@]}" -pass 1 -an -f null /dev/null
  ffmpeg -v error -y -i Lowline-II.mp4 -i mix.wav -map 0:v -map 1:a "${opts[@]}" -pass 2 -af "$audio_filter,volume=-1.5dB" -c:a aac -b:a "$sound" -movflags +faststart "Lowline-II-$name.mp4"
done
