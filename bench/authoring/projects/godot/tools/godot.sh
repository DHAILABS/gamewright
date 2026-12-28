# Sourced by the wrapper scripts. Sets GODOT to the Godot binary to use, and
# defines absolute PATH, which prints a path made absolute against the caller's directory.
# Set GODOT in the environment to pick another one.
if [ -z "${GODOT:-}" ]; then
	GODOT=godot
	[ -x "$GODOT" ] || GODOT="$(command -v godot || true)"
fi
absolute() { case "$1" in /*) printf '%s' "$1" ;; *) printf '%s' "$PWD/$1" ;; esac; }
[ -n "$GODOT" ] && [ -x "$GODOT" ] || { echo "lantern run: cannot find the godot binary; set GODOT" >&2; exit 127; }
