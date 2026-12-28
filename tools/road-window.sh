#!/bin/bash
# Exercise an actual quit and restart without touching the desktop or an existing save.
set -euo pipefail
client=$(realpath "${1:-tools/world-viewer/target/debug/long-road}")
temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT
cp "$(dirname "$0")/../games/long-road/road.json" "$temp"
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET GW_ROAD_SAVE GW_ROAD_SERVER GW_ROAD_RATE
export HOME="$temp" XDG_CONFIG_HOME="$temp/config" XDG_SESSION_TYPE=x11
xvfb-run -a -s "-screen 0 1120x700x24 -nolisten tcp" bash -seu -- "$client" <<'CHECK'
cd "$HOME"
launch() {
    "$1" --quality low >>window.log 2>&1 &
    pid=$!
    window=$(timeout 30 xdotool search --sync --onlyvisible --all --pid "$pid" --name 'The Long Road')
    [[ "$window" =~ ^[0-9]+$ ]]
    xdotool windowfocus "$window"
    for _ in {1..30}; do
        press F5
        if [[ -s "$HOME/road-save.json" ]]; then
            return
        fi
        kill -0 "$pid"
    done
    echo "No response to F5" >&2
    exit 1
}
trap 'if [ -n "${pid:-}" ]; then kill "$pid" 2>/dev/null || :; fi; cat window.log >&2' EXIT
press() {
    xdotool keydown "$1"
    sleep 0.6
    xdotool keyup "$1"
    sleep 0.6
}
quit() {
    xdotool key Escape
    wait "$pid"
    pid=
}
launch "$1"
xdotool keydown w
for _ in {1..24}; do
    press F5
    if python3 -c 'import json, sys; sys.exit(json.load(open("road-save.json"))["data"]["distance"] < 12000)'; then break; fi
done
xdotool keyup w
press e
press F5
cp road-save.json first.json
quit
mv road-save.json original.json
launch "$1"
mv original.json road-save.json
press F9
press F5
cp road-save.json resumed.json
press r
press F5
quit
python3 - <<'PY'
import json
def load(name):
    with open(name + ".json") as file:
        return json.load(file)["data"]
a, b, c = map(load, ["first", "resumed", "road-save"])
assert a["stage"] == b["stage"] == 1 and a["distance"] == b["distance"] > 0, (a, b)
assert a["tick"] < b["tick"] and c["stage"] == c["distance"] == 0
print("Walk, talk, save, quit, restart, restore and reset passed", b["distance"], b["tick"])
PY
CHECK
