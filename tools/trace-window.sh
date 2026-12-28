#!/usr/bin/env bash
# Run a gamewright test process on an isolated 60 Hz Wayland display.
set -euo pipefail
if (( $# < 2 )); then
    echo "Usage: $0 NEW_TRACE.jsonl PROGRAM [ARGS...]" >&2
    exit 2
fi
size=${GW_TRACE_SIZE:-1920x1200}
if [[ ! $size =~ ^[1-9][0-9]{2,3}x[1-9][0-9]{2,3}$ ]]; then
    echo "Expected GW_TRACE_SIZE in WIDTHxHEIGHT pixels" >&2
    exit 2
fi
export GW_FRAME_TRACE="$(realpath -m "$1")"
shift
(set -C; : >"$GW_FRAME_TRACE") || exit 2
tools_dir=$(dirname "$0")
dir=$(mktemp -d)
export WAYLAND_DISPLAY="gamewright-test-$$"
unset DISPLAY
cleanup() {
    if [[ -n ${game:-} ]]; then kill "$game" 2>/dev/null || true; fi
    if [[ -n ${compositor:-} ]]; then kill "$compositor" 2>/dev/null || true; fi
    rm -f "$dir/weston.ini" "$dir/weston.log"
    rmdir "$dir"
}
trap cleanup EXIT
# Align the headless repaint timer with the 60 Hz interval.
printf '[core]\nrepaint-window=16\n' >"$dir/weston.ini"
weston -B headless --renderer=gl --refresh-rate=60000 --width="${size%x*}" --height="${size#*x}" \
    --shell=kiosk --config="$dir/weston.ini" --socket="$WAYLAND_DISPLAY" --idle-time=0 \
    >"$dir/weston.log" 2>&1 &
compositor=$!
for i in {1..100}; do
    if [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]; then break; fi
    if ! kill -0 "$compositor" 2>/dev/null; then break; fi
    sleep .05
done
if [[ ! -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]; then cat "$dir/weston.log" >&2; exit 2; fi
"$@" &
game=$!
for i in {1..240}; do
    if ! kill -0 "$game" 2>/dev/null; then break; fi
    count=$(python3 -B - "$tools_dir" "$GW_FRAME_TRACE" "${GW_TRACE_SIZE:-}" <<'PYTHON'
import sys

sys.path.insert(0, sys.argv[1])
from frame_trace import frame_reports

with open(sys.argv[2], encoding="utf-8") as trace:
    frames = list(frame_reports(trace, growing=True))
if len(frames) >= 5 and (expected := sys.argv[3]):
    sizes = {f'{row["width"]}x{row["height"]}' for row in frames}
    if sizes != {expected}:
        sys.exit(f"Expected {expected} render size. Observed {sorted(sizes)}")
print(len(frames))
PYTHON
)
    if (( count >= 5 )); then
        python3 -B "$tools_dir/frame-budget.py" "$GW_FRAME_TRACE"
        exit
    fi
    sleep .25
done
echo "Game did not deliver five frame reports within 60 s" >&2
exit 2
