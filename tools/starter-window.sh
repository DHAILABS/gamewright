#!/bin/bash
# Verify the generated starter on an isolated X11 server.
set -euo pipefail
client=$(realpath "$1")
inspector=$(realpath "$2")
temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
export HOME="$temp" XDG_DATA_HOME="$temp/data" XDG_CONFIG_HOME="$temp/config" XDG_SESSION_TYPE=x11
xvfb-run -a -s "-screen 0 1280x800x24 -nolisten tcp" bash -seu -- "$client" "$inspector" <<'CHECK'
set -o pipefail
cd "$HOME"
"$1" --record flight.json >window.log 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || :; wait "$pid" 2>/dev/null || :; cat window.log >&2' EXIT
window=$(timeout 20 xdotool search --sync --onlyvisible --all --pid "$pid" --name 'signal')
[[ "$window" =~ ^[0-9]+$ ]]
xdotool windowfocus "$window"
shot() {
    sleep 1
    kill -0 "$pid"
    ffmpeg -v error -f x11grab -video_size 1280x800 -draw_mouse 0 -i "$DISPLAY" -frames:v 1 -threads 1 "$1.png"
}
sleep 2
shot start
xdotool keydown d
shot moved
xdotool keyup d
xdotool key r
shot reset
# Check the launch pad alone. The destination beacon pulses continuously.
for image in start moved reset; do
    ffmpeg -v error -i "$image.png" -vf crop=128:128:128:390 -threads 1 "$image-ship.png"
done
! cmp -s start-ship.png moved-ship.png || exit 1
cmp start-ship.png reset-ship.png
xdotool key Escape
wait "$pid"
"$1" --replay flight.json > report.json
"$2" timeline flight.json /position/0 > trace.json
python3 - <<'PYVERIFY'
import json
from pathlib import Path
xs=json.loads(Path("trace.json").read_text())["changes"]
assert xs[0]["value"]==158 and xs[-1]["value"]==158
assert xs[-1]["kind"]=="action" and xs[-1]["input"]=={"Key":"KeyR"}
assert max(e["value"] for e in xs)>158
report=json.loads(Path("report.json").read_text())
assert report["passed"] and report["tick"]>10
data=json.loads(Path("flight.json").read_text())
assert any(row["expected"]["position"][0]>158 for row in data["entries"])
assert report["state"]["position"]==[158,381]
data["entries"][3]["expected"]["position"][0]=-1
Path("changed.json").write_text(json.dumps(data))
PYVERIFY
if "$1" --replay changed.json diff.png >diff.json 2>/dev/null; then exit 1; fi
python3 -c 'import json; assert json.load(open("diff.json"))["mismatch"]["index"] == 3'
test -s diff.png
echo "Starter window passed"
CHECK
