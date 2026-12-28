"""Slice 30: notes on a model. Locate points clicked on a built glb and draw numbered marks.

A note made in the web viewer carries a point (and normal) in glb world coordinates, the clip and
time if one was playing, the engine it was made on and the user's text. ``locate`` says which part
the point is on, where in the script that part was made, its material, the side of the part, the
point in the rest pose and an anchor that follows the part in later builds. Marks draw the notes as
numbered pins on the next build's pictures.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path
from typing import Any, Iterable, Mapping, Sequence

from meshwright import _core

_PACKAGE_DIR = str(Path(__file__).resolve().parent)
_STDLIB_DIRS = tuple(
    {str(Path(p).resolve()) for p in (getattr(sys, "base_prefix", ""), getattr(sys, "prefix", "")) if p}
)

# Where each part was made: part id -> "script.py:12 -> library/x/asset.py:40".
_ORIGINS: dict[int, str] = {}
_SCRIPT_DIR: Path | None = None
_SCRIPT_FILE: str | None = None
_LIBRARY_DIRS: list[Path] = []
_MAX_CHAIN = 4


def _is_user_frame(filename: str) -> bool:
    if not filename or filename.startswith("<"):
        return False
    try:
        full = str(Path(filename).resolve())
    except OSError:
        return False
    if full.startswith(_PACKAGE_DIR):
        return False
    if "site-packages" in full or "dist-packages" in full:
        return False
    for d in _STDLIB_DIRS:
        # The standard library lives under the base prefix's lib/ (never the user's scripts).
        if full.startswith(os.path.join(d, "lib")):
            return False
    return True


def _short(filename: str) -> str:
    p = Path(filename).resolve()
    if _SCRIPT_DIR is not None:
        try:
            return str(p.relative_to(_SCRIPT_DIR))
        except ValueError:
            pass
    for lib in _LIBRARY_DIRS:
        try:
            return str(Path(lib.name) / p.relative_to(lib))
        except ValueError:
            pass
    parts = p.parts
    if "library" in parts:
        i = len(parts) - 1 - parts[::-1].index("library")
        return str(Path(*parts[i:]))
    try:
        return str(p.relative_to(Path.cwd()))
    except ValueError:
        return str(p)


def _record(part_id: int) -> None:
    """Called by the core for every new part while capturing: keep the script's call site."""
    frame = sys._getframe(1)
    chain: list[str] = []
    files: list[str] = []
    while frame is not None:
        name = frame.f_code.co_filename
        if _is_user_frame(name):
            chain.append(f"{_short(name)}:{frame.f_lineno}")
            files.append(name)
        frame = frame.f_back
    if not chain:
        return
    chain.reverse()  # outermost (the script) first
    files.reverse()
    if _SCRIPT_FILE is not None:
        # Start at the asset script (drop a driver that ran it, such as a test or a notebook).
        for i, f in enumerate(files):
            try:
                same = str(Path(f).resolve()) == _SCRIPT_FILE
            except OSError:
                same = False
            if same:
                chain = chain[i:]
                break
    if len(chain) > _MAX_CHAIN:
        chain = [chain[0], *chain[-(_MAX_CHAIN - 1):]]
    _ORIGINS[part_id] = " -> ".join(chain)


def start_capture(script_path: str | Path | None = None, library_dirs: Iterable[str | Path] = ()) -> None:
    """Record where parts are made from now on (until ``stop_capture``)."""
    global _SCRIPT_DIR, _SCRIPT_FILE, _LIBRARY_DIRS
    _ORIGINS.clear()
    _SCRIPT_DIR = Path(script_path).resolve().parent if script_path is not None else None
    _SCRIPT_FILE = str(Path(script_path).resolve()) if script_path is not None else None
    _LIBRARY_DIRS = [Path(d).resolve() for d in library_dirs if d]
    _core._capture_origins(_record)


def stop_capture() -> None:
    _core._capture_origins(None)


def origins() -> dict[int, str]:
    return dict(_ORIGINS)


def _vec(v: Any, what: str, i: int) -> list[float] | None:
    if v is None:
        return None
    if isinstance(v, Mapping):
        v = [v.get("x"), v.get("y"), v.get("z")]
    try:
        out = [float(c) for c in v]
    except (TypeError, ValueError) as exc:
        raise ValueError(f"locate: point {i}: {what} must be [x, y, z] numbers") from exc
    if len(out) != 3:
        raise ValueError(f"locate: point {i}: {what} must be [x, y, z] numbers")
    return out


def normalize_points(raw: Any, what: str = "locate") -> list[dict[str, Any]]:
    """Accept a list of notes (or ``{"points": [...]}`` / ``{"notes": [...]}``) in the web
    service's names or the engine's: ``clip_time`` is ``time``, ``engine`` is ``build_engine``,
    ``note_id`` is ``id``."""
    if isinstance(raw, (str, Path)) and Path(str(raw)).is_file():
        raw = json.loads(Path(str(raw)).read_text(encoding="utf-8"))
    elif isinstance(raw, str):
        raw = json.loads(raw)
    if isinstance(raw, Mapping):
        for key in ("points", "notes", "marks", "located"):
            if key in raw:
                raw = raw[key]
                break
        else:
            raw = [raw]
    if not isinstance(raw, Sequence) or isinstance(raw, (str, bytes)):
        raise ValueError(f"{what}: expected a list of points")
    out: list[dict[str, Any]] = []
    for i, item in enumerate(raw):
        if not isinstance(item, Mapping):
            raise ValueError(f"{what}: point {i} must be an object with \"point\": [x, y, z]")
        q: dict[str, Any] = {}
        ident = item.get("id", item.get("note_id"))
        if ident is not None:
            q["id"] = ident
        point = item.get("point", item.get("position"))
        if point is not None:
            q["point"] = _vec(point, "point", i)
        normal = item.get("normal")
        if normal is not None:
            q["normal"] = _vec(normal, "normal", i)
        clip = item.get("clip")
        if clip:
            q["clip"] = str(clip)
            t = item.get("time", item.get("clip_time"))
            q["time"] = float(t) if t is not None else 0.0
        engine = item.get("build_engine", item.get("engine"))
        if engine is not None:
            q["build_engine"] = str(engine)
        if item.get("text") is not None:
            q["text"] = str(item["text"])
        if item.get("anchor") is not None:
            q["anchor"] = dict(item["anchor"])
        if item.get("n") is not None:
            q["n"] = int(item["n"])
        if "point" not in q and "anchor" not in q:
            raise ValueError(f"{what}: point {i} needs \"point\": [x, y, z]")
        out.append(q)
    return out


def locate_asset(
    asset: Any,
    points: Any,
    *,
    style: str | None = None,
    look_json: str | None = None,
    origins_map: Mapping[int, str] | None = None,
) -> list[dict[str, Any]]:
    """Locate points on a built ``mw.Asset``; ``script`` is filled when origins were captured."""
    pts = normalize_points(points)
    with_point = [p for p in pts if "point" in p]
    raw = json.loads(_core._locate(asset, json.dumps(with_point), style, look_json)) if with_point else []
    om = _ORIGINS if origins_map is None else origins_map
    out: list[dict[str, Any]] = []
    k = 0
    for p in pts:
        if "point" not in p:
            out.append({**({"id": p["id"]} if "id" in p else {}), "error": "locate: no point given"})
            continue
        ans = raw[k]
        k += 1
        src = ans.pop("source_id", None)
        merged = ans.pop("merged_id", None)
        script = om.get(src) if src is not None else None
        if script is None and merged is not None:
            script = om.get(merged)
        ans["script"] = script
        if merged is not None and om.get(merged):
            ans["merged_at"] = om.get(merged)
        if "build_engine" in p:
            ans["build_engine"] = p["build_engine"]
        entry: dict[str, Any] = {}
        if "id" in p:
            entry["id"] = p["id"]
        if "text" in p:
            entry["text"] = p["text"]
        for key in _ANSWER_ORDER:
            if key in ans:
                entry[key] = ans.pop(key)
        entry.update(ans)
        out.append(entry)
    return out


# The order of a located answer's keys (the most useful first).
_ANSWER_ORDER = (
    "part", "source_part", "node", "path", "groups", "group", "joint", "bone", "script", "merged_at",
    "material", "color", "side", "point", "surface_point", "distance", "stale", "tolerance",
    "rest_point", "rest_normal", "anchor", "clip", "time", "build_engine", "warning", "error",
)


def pose_anchor(asset: Any, anchor: Mapping[str, Any], clip: str, time: float) -> list[float] | None:
    """Where an anchor (from ``located``) shows at ``time`` of ``clip`` (glb world coordinates)."""
    p = _core._pose_anchor(asset, json.dumps(dict(anchor)), clip, float(time), None, None)
    return list(p) if p is not None else None


def locate(
    script_or_asset: Any,
    points: Any,
    *,
    seed: int = 0,
    style: str | None = None,
    look: Any = None,
    library: str | Path | None = None,
) -> list[dict[str, Any]]:
    """Locate points clicked on a built model (glb world coordinates) on its parts.

    ``script_or_asset`` is an asset script's path (run here, with where each part was made) or a
    built ``mw.Asset`` (``script`` is then ``None``). Each point is ``{"id", "point": [x, y, z],
    "normal"?, "clip"?, "time"?, "text"?}``; each answer names the part, its groups, joint, bone,
    material, colour and side, the script line that made it, the point in the rest pose and an
    anchor in the part's own frame, and ``stale`` when the point no longer touches the model.
    """
    look_json = None
    if look is not None:
        from meshwright._looks import look_to_json

        look_json = look_to_json(look)
    if isinstance(script_or_asset, _core.Asset):
        return locate_asset(script_or_asset, points, style=style, look_json=look_json, origins_map={})
    asset = run_script(script_or_asset, seed=seed, library=library)
    return locate_asset(asset, points, style=style, look_json=look_json)


def run_script(script: str | Path, *, seed: int = 0, library: str | Path | None = None) -> Any:
    """Run an asset script's ``build(seed)`` with call sites recorded; return the asset."""
    import importlib.util
    import inspect

    import meshwright as mw
    from meshwright._library import Library, resolve_library_dir

    path = Path(script)
    lib_dir = resolve_library_dir(str(library) if library is not None else None)
    active = Library(lib_dir) if lib_dir is not None and lib_dir.is_dir() else None
    mw._set_script_dir(path.resolve().parent)
    mw._set_build_seed(seed)
    mw._set_active_library(active, [])
    start_capture(path, [lib_dir] if lib_dir is not None else [])
    try:
        spec = importlib.util.spec_from_file_location("_meshwright_locate_script", path)
        if spec is None or spec.loader is None:
            raise ImportError(f"Could not load Python module from {path}")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        build = getattr(module, "build")
        mw._reset_pending_checks()
        try:
            n_params = len(inspect.signature(build).parameters)
        except (TypeError, ValueError):
            n_params = 1
        return build(seed) if n_params else build()
    finally:
        stop_capture()
        mw._set_active_library(None, None)
        mw._set_build_seed(0)
        mw._set_script_dir(None)


class WorkerNotes:
    """The worker's `--locate points.json`, `--marks marks.json` and `--locate-only` (additions)."""

    def __init__(self, locate_path: str | None, marks_path: str | None, locate_only: bool = False) -> None:
        self.locate_raw = _read_json_arg(locate_path) if locate_path else None
        self.marks_raw = _read_json_arg(marks_path) if marks_path else None
        self.locate_only = bool(locate_only and locate_path)
        self.capturing = False

    @property
    def active(self) -> bool:
        return self.locate_raw is not None or self.marks_raw is not None

    def begin(self, script_path: Path, library_dir: Any) -> None:
        if self.locate_raw is not None:
            start_capture(script_path, [library_dir] if library_dir is not None else [])
            self.capturing = True

    def end(self) -> None:
        if self.capturing:
            stop_capture()
            self.capturing = False

    def located(self, asset: Any, style: str | None, look_json: str | None) -> list[dict[str, Any]] | None:
        if self.locate_raw is None:
            return None
        return locate_asset(asset, self.locate_raw, style=style, look_json=look_json)

    def prepare(self, asset: Any, style: str | None, look_json: str | None) -> None:
        if self.marks_raw is not None:
            prepare_marks(asset, self.marks_raw, style=style, look_json=look_json)
        else:
            _core._clear_marks()

    def draw(self, asset: Any, files: dict[str, Any], render: str, style: str | None, look_json: str | None) -> list[dict[str, Any]] | None:
        """Draw marks on every picture written (sheet, view, tiles, focus views); rewrite them."""
        if self.marks_raw is None:
            return None
        jobs: list[tuple[str, str]] = []
        seen: set[str] = set()

        def add(kind: str, path: Any) -> None:
            if path and str(path) not in seen and Path(str(path)).is_file():
                seen.add(str(path))
                jobs.append((kind, str(path)))

        add("sheet", files.get("sheet"))
        views = dict(files.get("views") or {})
        for mode, path in views.items():
            add(_kind_of(mode), path)
        main = render.split(",")[0].strip() if render else "sheet"
        add("view" if main in ("sheet", "view") else _kind_of(main), files.get("png"))
        images = [(k, Path(p).read_bytes()) for k, p in jobs]
        new_imgs, report = draw_marks(asset, self.marks_raw, images, style=style, look_json=look_json)
        for (_, p), b in zip(jobs, new_imgs):
            Path(p).write_bytes(b)
        _core._clear_marks()
        return report


def _kind_of(mode: str) -> str:
    m = mode.strip()
    return "view" if m in ("view", "sheet") else m


def _read_json_arg(raw: str) -> Any:
    p = Path(raw)
    if p.is_file():
        return json.loads(p.read_text(encoding="utf-8"))
    return json.loads(raw)


def prepare_marks(asset: Any, marks: Any, *, style: str | None = None, look_json: str | None = None) -> list[dict[str, Any]]:
    """Place marks on the model as built now (so ``focus: mark N`` can frame them)."""
    m = normalize_points(marks, what="marks")
    return json.loads(_core._prepare_marks(asset, json.dumps(m), style, look_json))


def draw_marks(
    asset: Any,
    marks: Any,
    images: Sequence[tuple[str, bytes]],
    *,
    style: str | None = None,
    look_json: str | None = None,
) -> tuple[list[bytes], list[dict[str, Any]]]:
    """Draw marks on finished pictures (``(kind, png)``: ``"sheet"``, ``"view"``, a tile name or a
    focus spec); returns the new pictures and ``report["marks"]``."""
    m = normalize_points(marks, what="marks")
    imgs, rep = _core._draw_marks(asset, json.dumps(m), [(k, bytes(b)) for k, b in images], style, look_json)
    report = json.loads(rep)
    for given, entry in zip(m, report):
        if "id" in given:
            entry["id"] = given["id"]
        if "text" in given:
            entry["text"] = given["text"]
    return [bytes(b) for b in imgs], report
