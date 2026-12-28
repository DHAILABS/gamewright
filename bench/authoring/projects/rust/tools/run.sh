#!/bin/sh
# usage: tools/run.sh BIN [ARGS...]
# Runs target/release/BIN, building it first when it is missing or older than
# the sources. Arguments keep their meaning relative to the caller's directory.
root=$(cd "$(dirname "$0")/.." && pwd) || exit 1
bin=$1
shift
exe="$root/target/release/$bin"
if [ ! -x "$exe" ] ||
    [ -n "$(find "$root/src" "$root/Cargo.toml" "$root/Cargo.lock" -newer "$exe" -print -quit 2>/dev/null)" ]; then
    PATH="$PATH:$HOME/.cargo/bin"
    if command -v cargo >/dev/null; then
        (cd "$root" && cargo build --release --quiet --bin "$bin") >&2 || exit 1
        touch "$exe" # cargo leaves an unchanged binary alone; mark it as checked
    elif [ -x "$exe" ]; then
        echo "$bin: cargo not found, running the existing build" >&2
    else
        echo "$bin: cargo not found and nothing is built" >&2
        exit 1
    fi
fi
exec "$exe" "$@"
