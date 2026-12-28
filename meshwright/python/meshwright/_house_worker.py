"""Slice 37: the worker's house style additions.

- `--house-style NAME|PATH|none` on a build: the house style for the build (a library entry by
  name, a file or folder, or `none` to ignore one beside the script). Without it the worker uses
  `house_style.json` beside the script, if there is one.
- `report["house_style"]` and the advice warning `house_style_drift` on a single build.
- `--house-style-step looks|tune|palette|save|check` with `--house-style-spec JSON|FILE`: one
  interview step (or the critic's check), writing `house_style_<step>.png` and
  `house_style_<step>.json` into `--out`; with `"hosted": true` in the spec, paths are refused and
  file names in the answer are relative to `--out`.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path
from typing import Any

from meshwright import _house_style as hs_mod

_ACTIVE: hs_mod.HouseStyle | None = None
_LIBRARY: Path | None = None


def begin(spec: str | None, script: str | None, library_dir: str | None) -> None:
    """Resolve the build's house style and put it in force. Raises HouseStyleError."""
    global _ACTIVE, _LIBRARY
    from meshwright._library import resolve_library_dir

    _LIBRARY = resolve_library_dir(library_dir)
    _ACTIVE = hs_mod.resolve(spec, script_path=script, library_dir=library_dir)
    hs_mod.set_active(_ACTIVE, disabled=_ACTIVE is None)


def end() -> None:
    global _ACTIVE
    _ACTIVE = None
    hs_mod.set_active(None)


def add_to_report(report: dict[str, Any], result: Any, style: str | None, look_json: str | None) -> None:
    """Add `house_style` (and any drift warning) to a single build's report."""
    if _ACTIVE is None or not report.get("ok"):
        return
    command_line = "--look" if look_json is not None else ("--style" if style is not None else None)
    in_library = (
        _ACTIVE.source is not None
        and _LIBRARY is not None
        and Path(_ACTIVE.source).resolve().parent.parent == _LIBRARY.resolve()
    )
    hs_mod.apply_to_report(
        report, _ACTIVE, info=hs_mod.info_for(result), command_line=command_line, hosted=in_library
    )


def run_step_cli(step: str, spec_arg: str | None, out: str, library_dir: str | None) -> int:
    """`--house-style-step STEP --house-style-spec JSON|FILE`: print and write the step's answer."""
    from meshwright._version import stamp

    out_dir = Path(out)
    out_dir.mkdir(parents=True, exist_ok=True)
    try:
        raw = (spec_arg or "{}").strip()
        spec = json.loads(raw) if raw.startswith("{") else json.loads(Path(raw).read_text(encoding="utf-8"))
        if not isinstance(spec, dict):
            raise hs_mod.HouseStyleError("--house-style-spec: expected a JSON object")
        hosted = bool(spec.pop("hosted", False))
        res = hs_mod.run_step(step, spec, out_dir=out_dir, library_dir=library_dir, hosted=hosted)
    except (hs_mod.HouseStyleError, ValueError, TypeError, FileNotFoundError, json.JSONDecodeError) as exc:
        res = stamp({"ok": False, "step": step, "error": {"code": "invalid_house_style", "message": str(exc)}})
        (out_dir / f"house_style_{step}.json").write_text(json.dumps(res, indent=2) + "\n", encoding="utf-8")
        sys.stdout.write(json.dumps(res, indent=2) + "\n")
        return 1
    sys.stdout.write(json.dumps(res, indent=2) + "\n")
    return 0
