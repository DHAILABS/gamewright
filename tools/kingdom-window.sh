#!/bin/bash
# Exercise an actual quit and restart without touching the desktop or an existing save.
set -euo pipefail
client=$(realpath "${1:-tools/world-viewer/target/debug/living-kingdom}")
temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT
export title="The Living Kingdom" slot=crown-save
unset GW_KINGDOM_RULES GW_KINGDOM_HD
if [[ "${2:-}" == --shattered ]]; then
    title="The Shattered Kingdom"
    slot=valley-save
    export GW_KINGDOM_RULES="$temp/rules"
    mkdir "$GW_KINGDOM_RULES"
    cp -- "$(dirname "$0")"/../games/kingdom/{guild,siege}.json "$GW_KINGDOM_RULES/"
fi
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET GW_KINGDOM_SAVE GW_KINGDOM_SERVER GW_KINGDOM_RATE
export HOME="$temp" XDG_CONFIG_HOME="$temp/config" XDG_SESSION_TYPE=x11
xvfb-run -a -s "-screen 0 1120x700x24 -nolisten tcp" bash -seu -- "$client" <<'CHECK'
cd "$HOME"
launch() {
    "$1" --quality low >>window.log 2>&1 &
    pid=$!
    window=$(timeout 30 xdotool search --sync --onlyvisible --all --pid "$pid" --name "$title")
    [[ "$window" =~ ^[0-9]+$ ]]
    xdotool windowfocus "$window"
    for _ in {1..30}; do
        press F5
        if [[ -s "$HOME/${slot}.json" ]]; then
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
    if python3 -c 'import json, sys; sys.exit(json.load(open(sys.argv[1]))["data"]["distance"] < 2)' "${slot}.json"; then break; fi
done
xdotool keyup w
press i
press l
if [[ $slot == valley-save ]]; then
    press F2
    xdotool type --delay 100 "Astrid"
    press BackSpace
    xdotool type "d"
    press Return
fi
press i
press F5
cp ${slot}.json first.json
quit
mv ${slot}.json original.json
launch "$1"
mv original.json ${slot}.json
press F9
press F5
cp ${slot}.json resumed.json
press r
press F5
cp "${slot}.json" reset.json
if [[ $slot == valley-save ]]; then
    # Change Vera's grant while playing. Break the dependent module and
    # check that the last valid edit still applies at the guildhall.
    cp rules/guild.json old-guild
    cp rules/siege.json old-siege
    python3 - <<'PY'
import json
from pathlib import Path
path = Path("rules/guild.json")
rules = json.loads(path.read_text())
grant = rules["events"]["charter"][0]["set"]
assert grant == ["coins", 9]
grant[1] = 13
Path("edit").write_text(json.dumps(rules))
Path("edit").replace(path)
PY
    sleep 2
    echo '{' >rules/siege.json
    await_rejection() {
        for _ in {1..50}; do
            if grep -Fq "$1" window.log; then return; fi
            kill -0 "$pid"
            sleep 0.1
        done
        echo "Missing rejection for $1" >&2
        exit 1
    }
    await_rejection "Quest edit rejected:"
    xdotool keydown w
    for _ in {1..42}; do
        xdotool keydown e
        sleep 0.21
        xdotool keyup e
        sleep 0.21
    done
    xdotool keyup w
    press F5
    python3 - <<'PY'
import json
with open("valley-save.json") as file:
    game = json.load(file)["data"]
assert game["stage"] == 1 and game["bag"]["coins"] == 13, (game["stage"], game["bag"], game["pos"])
PY
    mv old-guild rules/guild.json
    mv old-siege rules/siege.json
    await_rejection "edit would invalidate inventory"
    echo "Live grant, malformed dependency, last valid rules and inventory protection passed"
fi
quit
python3 - <<'PY'
import json, os
def load(name):
    with open(name + ".json") as file:
        return json.load(file)["data"]
a, b, c = map(load, ["first", "resumed", "reset"])
assert a["stage"] == b["stage"] and a["pos"] == b["pos"] and a["distance"] == b["distance"] > 0, (a, b)
if os.environ["slot"] == "valley-save":
    assert a["keeper"] == b["keeper"] == "Astrid" and "keeper" not in c
    assert a["damage"] == b["damage"] or a["tick"] // 30 < b["tick"] // 30
assert a["tick"] < b["tick"] and c["stage"] == c["distance"] == 0
print("Walk, satchel, save, quit, restart, restore and reset passed", b["distance"], b["tick"])
PY
CHECK
