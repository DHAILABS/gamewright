"""A script's own named looks (slice 27c).

A script may define `LOOKS = {"toy": mw.look(...), ...}` for its own `render` lists. `--look toy`
(CLI, worker, MCP `build(look="toy")`) finds such a name when the catalogue does not know it.
"""

from __future__ import annotations

import importlib.util
import sys
from pathlib import Path
from typing import Any


def script_looks(script_path: str | Path) -> dict[str, Any]:
    """The script's `LOOKS` dict (name to `Look`), or `{}` when it has none or fails to load."""
    path = Path(script_path).resolve()
    if not path.is_file():
        return {}
    try:
        text = path.read_text(encoding="utf-8")
    except OSError:
        return {}
    if "LOOKS" not in text:
        return {}
    spec = importlib.util.spec_from_file_location("_meshwright_script_looks_probe", path)
    if spec is None or spec.loader is None:
        return {}
    module = importlib.util.module_from_spec(spec)
    added = str(path.parent)
    sys.path.insert(0, added)
    try:
        spec.loader.exec_module(module)
    except Exception:
        return {}
    finally:
        try:
            sys.path.remove(added)
        except ValueError:
            pass
    looks = getattr(module, "LOOKS", None)
    if not isinstance(looks, dict):
        return {}
    return {str(k): v for k, v in looks.items()}


def script_look_json(script_path: str | Path, name: str) -> str | None:
    """Canonical look JSON for `name` from the script's `LOOKS`, or None if it has no such look."""
    from meshwright._looks import look_to_json

    looks = script_looks(script_path)
    key = name.strip()
    hit = looks.get(key)
    if hit is None:
        lowered = {k.lower(): v for k, v in looks.items()}
        hit = lowered.get(key.lower())
    if hit is None:
        return None
    return look_to_json(hit)


def resolve_look_for_script(spec: str, script_path: str | Path | None, looks_dir: Any = None) -> str:
    """Resolve a `--look` value: JSON, a catalogue or preset name, else a name in the script's
    `LOOKS`. Raises the catalogue's error, naming the script's looks, when none matches."""
    import json

    from meshwright._looks import look_to_json

    trimmed = spec.strip()
    if trimmed.startswith("{"):
        return look_to_json(json.loads(trimmed), looks_dir=looks_dir)
    try:
        return look_to_json(trimmed, looks_dir=looks_dir)
    except ValueError as exc:
        if script_path is None or "unknown look" not in str(exc):
            raise
        found = script_look_json(script_path, trimmed)
        if found is not None:
            return found
        own = sorted(script_looks(script_path))
        if own:
            raise ValueError(f"{exc}; the script's LOOKS are {', '.join(own)}") from None
        raise
