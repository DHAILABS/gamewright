"""Subprocess build runner shared by the CLI and MCP server."""

from __future__ import annotations

import json

from meshwright._version import stamp as _stamp
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Sequence

DEFAULT_TIMEOUT_S = 30.0
VALID_RENDER_MODES = (
    "sheet",
    "view",
    "none",
    "front left",
    "front",
    "left",
    "back right",
    "top",
    "parts",
    "moved: front left",
    "moved: left",
    "cut: front left",
    "cut: top",
    "far",
    "tiled",
    "uv: front left",
    "uv: front",
    "uv: left",
    "uv: back right",
    "uv: top",
    "maps",
    "atlas",
    "pbr: front left",
    "pbr: front",
    "pbr: left",
    "pbr: back right",
    "pbr: top",
    "pattern",
    "materials",
    "collision",
    "lod",
    "morphs",
    "looks",
    "clips",
)

VALID_STYLES = ("flat", "realistic", "painted", "toon", "neutral")
VALID_QUALITIES = ("draft", "standard", "final")

_RENDER_ALIASES = {
    "sheet": "sheet",
    "view": "view",
    "none": "none",
    "front left": "front left",
    "front": "front",
    "left": "left",
    "back right": "back right",
    "top": "top",
    "parts": "parts",
    "moved: front left": "moved: front left",
    "moved front left": "moved: front left",
    "moved: left": "moved: left",
    "moved left": "moved: left",
    "cut: front left": "cut: front left",
    "cut front left": "cut: front left",
    "cut: top": "cut: top",
    "cut top": "cut: top",
    "far": "far",
    "tiled": "tiled",
    "uv": "uv: front left",
    "uv: front left": "uv: front left",
    "uv front left": "uv: front left",
    "uv: front": "uv: front",
    "uv front": "uv: front",
    "uv: left": "uv: left",
    "uv left": "uv: left",
    "uv: back right": "uv: back right",
    "uv back right": "uv: back right",
    "uv: top": "uv: top",
    "uv top": "uv: top",
    "maps": "maps",
    "atlas": "atlas",
    "pbr": "pbr: front left",
    "pbr: front left": "pbr: front left",
    "pbr front left": "pbr: front left",
    "pbr: front": "pbr: front",
    "pbr front": "pbr: front",
    "pbr: left": "pbr: left",
    "pbr left": "pbr: left",
    "pbr: back right": "pbr: back right",
    "pbr back right": "pbr: back right",
    "pbr: top": "pbr: top",
    "pbr top": "pbr: top",
    "pattern": "pattern",
    "materials": "materials",
    "collision": "collision",
    "colliders": "collision",
    "lod": "lod",
    "lods": "lod",
    "morphs": "morphs",
    "morph": "morphs",
    "looks": "looks",
    "clips": "clips",
    # Slice 29: the printable solid on a millimetre grid from four sides (the worker draws it).
    "print": "print",
    # Slice 29b: the print in the offer's colour and finish, with layer lines and supports.
    "print preview": "print preview",
}


VALID_LINEUP_VIEWS = ("front", "front left", "top")

_LINEUP_VIEW_ALIASES = {
    "front": "front",
    "front left": "front left",
    "top": "top",
}


def normalize_lineup_view(view: str) -> str:
    """Validate and normalize a --lineup-view value ('front', 'front left', or 'top')."""
    norm = " ".join(view.strip().lower().replace("_", " ").split())
    if norm in _LINEUP_VIEW_ALIASES:
        return _LINEUP_VIEW_ALIASES[norm]
    raise ValueError(
        f"lineup_view: invalid view {view!r}; valid views are 'front', 'front left', or 'top'"
    )


def normalize_print_options(raw: Any) -> dict[str, Any]:
    """Slice 29: print options as a dict of `mw.print` keys ('3mf' alone is a format)."""
    if isinstance(raw, str):
        text = raw.strip()
        if text.startswith("{"):
            raw = json.loads(text)
        else:
            return {"format": text or "3mf,stl"}
    if isinstance(raw, (list, tuple)):
        return {"format": [str(x) for x in raw]}
    if not isinstance(raw, dict):
        raise ValueError("print: expected a format ('3mf', 'stl', 'obj') or a dict of print options")
    from meshwright._print import KEYS

    unknown = sorted(set(raw) - set(KEYS) - {"formats", "colors"})
    if unknown:
        raise ValueError(f"print: unknown option(s) {', '.join(unknown)}; options are {', '.join(KEYS)}")
    return {k: v for k, v in raw.items() if v is not None}


def normalize_render_mode(render: str) -> str:
    """Validate and normalize a render mode, single tile name, 'film <clip>', or 'focus: <part>'.

    A comma-separated list ('film walk, film attack', 'sheet, focus: knob') is normalized item by
    item, repeats dropped, and joined with ', '.
    """
    if "," in render:
        items = [tok.strip() for tok in split_render_list(render)]
        if len(items) == 1:
            return _normalize_one_render_mode(items[0])
        if any(not tok for tok in items):
            raise ValueError(f"render: empty entry in {render!r}")
        out: list[str] = []
        for tok in items:
            norm = _normalize_one_render_mode(tok)
            if norm == "none":
                raise ValueError(f"render: 'none' cannot be part of a list ({render!r})")
            if norm not in out:
                out.append(norm)
        return ", ".join(out)
    return _normalize_one_render_mode(render)


def split_render_list(render: str) -> list[str]:
    """Split a --render list at commas outside brackets (an inside view's points hold commas:
    'sheet, inside at=(0,1.6,2) look=(0,1.2,-1.7)')."""
    items: list[str] = []
    depth = 0
    cur: list[str] = []
    for ch in render:
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth = max(0, depth - 1)
        if ch == "," and depth == 0:
            items.append("".join(cur))
            cur = []
        else:
            cur.append(ch)
    items.append("".join(cur))
    return items


def render_mode_list(norm_render: str) -> list[str]:
    """Split a normalized render spec into its modes."""
    return [tok.strip() for tok in split_render_list(norm_render) if tok.strip()]


def render_groups(norm_render: str) -> list[str]:
    """The render passes for a normalized spec: every film joined into one pass (one build draws
    them all), placed where the first film is; every other mode its own pass, in order."""
    groups: list[str] = []
    films: list[str] = []
    for mode in render_mode_list(norm_render):
        if mode.startswith("film "):
            if not films:
                groups.append("\0films")
            films.append(mode)
        else:
            groups.append(mode)
    return [", ".join(films) if g == "\0films" else g for g in groups]


def render_file_slug(mode: str) -> str:
    """A file-name-safe form of a render mode ('focus: door_knob' -> 'focus_door_knob')."""
    out = []
    for ch in mode.lower():
        out.append(ch if ch.isalnum() else "_")
    slug = "_".join(p for p in "".join(out).split("_") if p)
    return slug or "render"


def _normalize_one_render_mode(render: str) -> str:
    trimmed = render.strip()
    lower = trimmed.lower()
    if lower.startswith("film:") or lower.startswith("film "):
        sep_idx = 5
        clip_name = trimmed[sep_idx:].strip()
        if not clip_name:
            raise ValueError(f"render: invalid film mode {render!r}; expected 'film <clip_name>'")
        return f"film {clip_name}"
    if lower.startswith("dial:") or lower.startswith("dial "):
        sep_idx = 5
        dial_name = trimmed[sep_idx:].strip().lower().replace("-", "_")
        if not dial_name:
            raise ValueError(f"render: invalid dial mode {render!r}; expected 'dial: <dial_name>'")
        return f"dial: {dial_name}"
    if lower.startswith("focus:") or lower.startswith("focus "):
        sep_idx = 6
        part_name = trimmed[sep_idx:].strip()
        if not part_name:
            raise ValueError(f"render: invalid focus mode {render!r}; expected 'focus: <part_name>'")
        return f"focus: {part_name}"
    if (lower.startswith("inside ") or lower.startswith("inside:")) and "at=" in lower:
        # Slice 35: a camera placed inside ('inside at=(0,1.6,2) look=(0,1.2,-1.7)'); the engine
        # checks the points.
        rest = " ".join(trimmed[6:].lstrip(":").split())
        if "look=" not in rest.lower():
            raise ValueError(
                f"render: invalid inside view {render!r}; expected 'inside at=(x,y,z) look=(x,y,z)' (metres)"
            )
        return f"inside {rest}"
    norm = " ".join(lower.replace("_", " ").split())
    if norm in _RENDER_ALIASES:
        return _RENDER_ALIASES[norm]
    raise ValueError(
        f"render: invalid mode {render!r}; valid modes are 'sheet', 'view', 'none', 'film <clip>', "
        "'focus: <part>', 'focus: <part> from <direction>', 'inside at=(x,y,z) look=(x,y,z)', or a tile name ('front left', 'front', 'left', 'back right', 'top', 'parts', "
        "'moved: front left', 'moved: left', 'cut: front left', 'cut: top', 'far', 'tiled', "
        "'uv front left', 'maps', 'atlas', 'pbr front left', 'pattern', 'materials', 'collision', 'lod', 'morphs'; underscores allowed)"
    )


def normalize_style(style: str | None) -> str | None:
    if style is None:
        return None
    norm = style.strip().lower()
    if norm in VALID_STYLES:
        return norm
    raise ValueError(
        f"style: unknown style {style!r}; valid styles are 'flat', 'realistic', 'painted', 'toon', 'neutral'"
    )


def normalize_quality(quality: str) -> str:
    norm = quality.strip().lower()
    if norm in ("default", "normal"):
        return "standard"
    if norm in VALID_QUALITIES:
        return norm
    raise ValueError(
        f"quality: unknown quality {quality!r}; valid qualities are 'draft', 'standard', 'final'"
    )


def parse_forms(raw: str | Sequence[str]) -> list[str]:
    """Parse a form list from a CLI string ('full,low') or Python sequence of form names."""
    if isinstance(raw, str):
        text = raw.strip()
        if not text:
            raise ValueError("forms: expected a non-empty comma-separated list such as 'full,low'")
        out = [tok.strip() for tok in text.split(",")]
        if any(not item for item in out):
            raise ValueError(f"forms: empty form name in {raw!r}")
        return out
    if isinstance(raw, (list, tuple)):
        if len(raw) == 0:
            raise ValueError("forms: must contain at least one form name")
        out = []
        for i, item in enumerate(raw):
            if not isinstance(item, str) or not item.strip():
                raise ValueError(f"forms[{i}]: expected a non-empty string, got {item!r}")
            out.append(item.strip())
        return out
    raise ValueError(f"forms: expected a sequence of strings or comma-separated string, got {type(raw).__name__}")


def parse_seeds(raw: str | Sequence[int]) -> list[int]:
    """Parse a seed list from a CLI string ('0,1,2,3' or '0-3') or Python sequence of ints."""
    if isinstance(raw, str):
        text = raw.strip()
        if not text:
            raise ValueError("seeds: expected a non-empty list such as '0,1,2,3' or '0-3'")
        out: list[int] = []
        for token in text.split(","):
            part = token.strip()
            if not part:
                raise ValueError(f"seeds: empty entry in {raw!r}")
            if "-" in part and not part.startswith("-"):
                pieces = part.split("-", 1)
                try:
                    lo = int(pieces[0].strip())
                    hi = int(pieces[1].strip())
                except ValueError as exc:
                    raise ValueError(
                        f"seeds: invalid range {part!r}; expected 'start-end' of integers"
                    ) from exc
                if hi < lo:
                    raise ValueError(
                        f"seeds: invalid range {part!r}; end ({hi}) must be >= start ({lo})"
                    )
                if hi - lo > 64:
                    raise ValueError(
                        f"seeds: range {part!r} has too many seeds ({hi - lo + 1}; max 65 per build)"
                    )
                out.extend(range(lo, hi + 1))
            else:
                try:
                    out.append(int(part))
                except ValueError as exc:
                    raise ValueError(
                        f"seeds: invalid integer {part!r} in {raw!r}"
                    ) from exc
        if not out:
            raise ValueError("seeds: must contain at least one seed")
        return out

    if isinstance(raw, (list, tuple)):
        if len(raw) == 0:
            raise ValueError("seeds: must contain at least one seed")
        out = []
        for i, item in enumerate(raw):
            if isinstance(item, bool) or not isinstance(item, int):
                raise ValueError(
                    f"seeds[{i}]: got {type(item).__name__} {item!r}; expected an int"
                )
            out.append(int(item))
        return out

    raise ValueError(f"seeds: expected a sequence of ints or string, got {type(raw).__name__}")


def _round4(val: float) -> float:
    r = round(val, 4)
    return 0.0 if r == 0.0 else r


def resolve_out_dir(script_path: Path, out_dir: str | Path | None) -> Path:
    if out_dir is not None:
        return Path(out_dir)
    return Path.cwd() / "out" / script_path.stem


def _cleanup_previous_build_files(target_dir: Path) -> None:
    """Delete only the files listed in the previous build's report.json inside target_dir."""
    report_path = target_dir / "report.json"
    if not report_path.is_file():
        return

    target_resolved = target_dir.resolve()
    try:
        prev = json.loads(report_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        prev = None

    def _collect_paths(obj: Any, acc: list[str]) -> None:
        if isinstance(obj, str):
            acc.append(obj)
        elif isinstance(obj, dict):
            for v in obj.values():
                _collect_paths(v, acc)
        elif isinstance(obj, list):
            for v in obj:
                _collect_paths(v, acc)

    if isinstance(prev, dict):
        prev_files = prev.get("files")
        if prev_files is not None:
            paths: list[str] = []
            _collect_paths(prev_files, paths)
            for path_str in paths:
                candidate = Path(path_str)
                try:
                    resolved = candidate.resolve()
                except OSError:
                    continue
                if resolved.parent == target_resolved and resolved.is_file():
                    try:
                        resolved.unlink()
                    except OSError:
                        pass

    if report_path.is_file():
        try:
            report_path.unlink()
        except OSError:
            pass


def _write_runner_error(
    out_dir: Path,
    seed: int,
    error: dict[str, Any],
    total_ms: float,
) -> tuple[dict[str, Any], str]:
    out_dir.mkdir(parents=True, exist_ok=True)
    report_path = out_dir / "report.json"
    report: dict[str, Any] = {
        "ok": False,
        "asset": None,
        "seed": seed,
        "triangles": 0,
        "budget": None,
        "size_m": None,
        "bounds_m": None,
        "parts": [],
        "joints": [],
        "sockets": [],
        "clips": [],
        "library": [],
        "errors": [error],
        "warnings": [],
        "files": {"report": str(report_path)},
        "timings_ms": {
            "script": 0.0,
            "mesh": 0.0,
            "bake": 0.0,
            "render": 0.0,
            "render_tiles": {},
            "encode": 0.0,
            "export": 0.0,
            "total": _round4(total_ms),
        },
    }
    text = json.dumps(_stamp(report), indent=2) + "\n"
    report_path.write_text(text, encoding="utf-8")
    return report, text


def run_build(
    script: str | Path,
    seed: int = 0,
    out_dir: str | Path | None = None,
    timeout: float = DEFAULT_TIMEOUT_S,
    render: str = "sheet",
    library_dir: str | Path | None = None,
    entry_kind: str = "asset",
    part_name: str | None = None,
    beside: str | Path | None = None,
    beside_view: str = "front left",
    seeds: Sequence[int] | None = None,
    lineup_view: str | None = None,
    forms: Sequence[str] | str | None = None,
    style: str | None = None,
    quality: str = "standard",
    look: Any = None,
    looks_dir: str | Path | None = None,
    pack: str | None = None,
    only: str | None = None,
    locate: Any = None,
    marks: Any = None,
    locate_only: bool = False,
    house_style: str | Path | None = None,
    print_opts: Any = None,
) -> tuple[dict[str, Any], str]:
    """Execute a meshwright asset (or part) script in a fresh isolated Python subprocess.

    Slice 29: `print_opts=` prints the asset too: a format ('3mf', 'stl', 'obj', or 'stl,3mf') or a
    dict of `mw.print` keys (`{"format": "3mf", "height_mm": 32, "process": "resin_fine"}`).

    Slice 37: `house_style=` names the build's house style (a library entry, a file or folder, or
    "none"); without it the worker uses `house_style.json` beside the script.

    `only="skull, jaw*"` builds and renders only those parts and groups, for views.
    Slice 30: `locate=` (points clicked on the glb) answers in `report["located"]`; `marks=`
    draws numbered pins on the pictures (`report["marks"]`); `locate_only=True` skips the build.
    """
    from meshwright._pack import normalize_pack

    norm_pack = normalize_pack(pack)
    if only is not None:
        if not str(only).strip():
            raise ValueError("only: expected part or group names, such as 'skull, jaw*'")
        # Slice 39c: one form is one asset (`only` on a FORMS script builds the first form without `forms=`).
        n_forms = None if forms is None else len([f for f in (forms.split(",") if isinstance(forms, str) else forms) if str(f).strip()])
        if seeds is not None or (n_forms is not None and n_forms != 1) or entry_kind != "asset":
            raise ValueError(
                "only: builds one asset; it cannot be used with seeds, several forms or part scripts "
                "(name one form, or none for the first)"
            )
    norm_render = normalize_render_mode(render)
    norm_style = normalize_style(style)
    norm_quality = normalize_quality(quality)
    norm_look_json: str | None = None
    if look is not None:
        from meshwright._looks import look_to_json

        if isinstance(look, str):
            trimmed_look = look.strip()
            if trimmed_look.startswith("{"):
                parsed_look = json.loads(trimmed_look)
                norm_look_json = look_to_json(parsed_look, looks_dir=looks_dir)
            else:
                # Slice 27c: or a name from the script's own LOOKS. The script runs only in the
                # worker, so an unknown name goes there as it is and the worker resolves it.
                try:
                    norm_look_json = look_to_json(trimmed_look, looks_dir=looks_dir)
                except ValueError as exc:
                    sp = Path(script)
                    text = sp.read_text(encoding="utf-8", errors="replace") if sp.is_file() else ""
                    if "unknown look" not in str(exc) or "LOOKS" not in text:
                        raise
                    norm_look_json = trimmed_look
        else:
            norm_look_json = look_to_json(look, looks_dir=looks_dir)
    norm_beside_view = normalize_render_mode(beside_view)
    if (
        norm_beside_view in ("sheet", "view", "none")
        or norm_beside_view.startswith("film ")
        or "," in norm_beside_view
    ):
        raise ValueError(
            f"beside_view: invalid view {beside_view!r}; expected a tile name "
            "('front left', 'front', 'left', 'back right', 'top', 'parts', "
            "'moved: front left', 'moved: left', 'cut: front left', 'cut: top', 'far')"
        )
    norm_lineup_view: str | None = None
    if lineup_view is not None:
        norm_lineup_view = normalize_lineup_view(lineup_view)
    parsed_seeds: list[int] | None = None
    if seeds is not None:
        parsed_seeds = parse_seeds(seeds)
    parsed_forms: list[str] | None = None
    if forms is not None:
        parsed_forms = parse_forms(forms)

    script_path = Path(script)
    target_dir = resolve_out_dir(script_path, out_dir)
    target_dir.mkdir(parents=True, exist_ok=True)
    report_path = target_dir / "report.json"

    _cleanup_previous_build_files(target_dir)

    t0 = time.perf_counter()
    cmd = [
        sys.executable,
        "-m",
        "meshwright._worker",
        "--script",
        str(script_path),
        "--seed",
        str(seed),
        "--out",
        str(target_dir),
        "--render",
        norm_render,
        "--entry-kind",
        entry_kind,
    ]
    if parsed_seeds is not None:
        cmd.extend(["--seeds", ",".join(str(s) for s in parsed_seeds)])
    if parsed_forms is not None:
        cmd.extend(["--forms", ",".join(parsed_forms)])
    if norm_lineup_view is not None:
        cmd.extend(["--lineup-view", norm_lineup_view])
    if library_dir is not None:
        cmd.extend(["--library", str(library_dir)])
    if part_name is not None:
        cmd.extend(["--part-name", part_name])
    if beside is not None:
        cmd.extend(["--beside", str(beside), "--beside-view", norm_beside_view])
    if norm_style is not None:
        cmd.extend(["--style", norm_style])
    if norm_look_json is not None:
        cmd.extend(["--look", norm_look_json])
    if looks_dir is not None:
        cmd.extend(["--looks-dir", str(looks_dir)])
    if norm_quality != "standard":
        cmd.extend(["--quality", norm_quality])
    if norm_pack is not None:
        cmd.extend(["--pack", norm_pack])
    if only is not None:
        cmd.extend(["--only", str(only).strip()])
    if house_style is not None:
        cmd.extend(["--house-style", str(house_style)])
    if print_opts is not None:
        cmd.extend(["--print-options", json.dumps(normalize_print_options(print_opts))])
    notes_files: list[Path] = []
    if locate is not None or marks is not None:
        from meshwright._notes import normalize_points

        for flag, raw, what in (("--locate", locate, "locate"), ("--marks", marks, "marks")):
            if raw is None:
                continue
            pts = normalize_points(raw, what=what)
            fd, tmp = tempfile.mkstemp(prefix=f"mw_{what}_", suffix=".json")
            with os.fdopen(fd, "w", encoding="utf-8") as fh:
                json.dump(pts, fh)
            notes_files.append(Path(tmp))
            cmd.extend([flag, tmp])
        if locate_only and locate is not None:
            cmd.append("--locate-only")

    try:
        # Slice 23b: the worker leads its own process group; a timeout kills the whole group.
        from meshwright._proc import run_in_group

        proc = run_in_group(cmd, timeout)
    except subprocess.TimeoutExpired as exc:
        for f in notes_files:
            f.unlink(missing_ok=True)
        total_ms = (time.perf_counter() - t0) * 1000.0
        from meshwright._where import describe, where_stopped

        err_text = exc.stderr if isinstance(exc.stderr, str) else (exc.stderr or b"").decode("utf-8", "replace")
        where = where_stopped(err_text, script_path)
        error: dict[str, Any] = {
            "code": "timeout",
            "message": f"Script exceeded timeout of {timeout} s." + describe(where),
            "timeout_s": timeout,
        }
        if where:
            error.update({"line": where["line"], "call": where["call"], "part": where["part"]})
        return _write_runner_error(target_dir, seed, error, total_ms)

    for f in notes_files:
        f.unlink(missing_ok=True)
    if report_path.exists():
        text = report_path.read_text(encoding="utf-8")
        report = json.loads(text)
        printed = (proc.stdout or "").rstrip()
        if printed and isinstance(report, dict) and "printed" not in report:
            # Slice 34 (addition): what the script printed, for `meshwright build` to show.
            report["printed"] = printed[-20000:]
            text = json.dumps(report, indent=2) + "\n"
            report_path.write_text(text, encoding="utf-8")
        return report, text

    total_ms = (time.perf_counter() - t0) * 1000.0
    stderr = (proc.stderr or "").strip()
    is_oom = (
        proc.returncode in (-9, -6, 137, 134)
        or "MemoryError" in stderr
        or "memory allocation" in stderr.lower()
        or "cannot allocate memory" in stderr.lower()
    )
    if is_oom:
        from meshwright._where import describe, where_stopped

        where = where_stopped(stderr, script_path)
        oom: dict[str, Any] = {
            "code": "out_of_memory",
            "message": "Script exceeded memory limit of 2 GiB." + describe(where),
        }
        if where:
            oom.update({"line": where["line"], "call": where["call"], "part": where["part"]})
        return _write_runner_error(target_dir, seed, oom, total_ms)

    return _write_runner_error(
        target_dir,
        seed,
        {
            "code": "script_error",
            "message": f"Worker exited with code {proc.returncode}: {stderr or 'no output'}",
            "line": None,
            "traceback": stderr,
        },
        total_ms,
    )
