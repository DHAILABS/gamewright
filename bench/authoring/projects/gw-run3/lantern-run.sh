#!/usr/bin/env bash
# Runs the game binary with the given arguments, building it first when the
# sources are newer. Shared by ./check, ./shot and ./play.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
bin="$root/target/release/lantern-run"
stale() {
    [ ! -x "$bin" ] && return 0
    [ -n "$(find "$root/src" "$root/Cargo.toml" -newer "$bin" -print -quit)" ]
}
if stale; then
    PATH="${HOME:-}/.cargo/bin:$PATH" cargo build --release --quiet --manifest-path "$root/Cargo.toml" >&2
    touch "$bin"
fi
LANTERN_RUN_LEVEL="$root/level.json" exec "$bin" "$@"
