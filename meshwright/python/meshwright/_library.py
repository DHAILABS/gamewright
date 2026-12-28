"""Library discovery, search, loading, and entry management for meshwright."""

from __future__ import annotations

import ast
import datetime
import difflib
import functools
import hashlib
import importlib.util
import json
import os
import re
import shutil
import tempfile
from pathlib import Path
from types import ModuleType
from typing import Any, Callable, Mapping, Sequence

from meshwright._library_files import (
    LibraryFileError,
    collect_used_files,
    copy_used_files,
    stage_script_folders,
)
from meshwright._runner import DEFAULT_TIMEOUT_S, run_build

ENV_LIBRARY = "MESHWRIGHT_LIBRARY"
VALID_KINDS = ("asset", "part", "house_style")
# Slice 37: a house style entry holds house_style.json (and its pictures) instead of asset.py.
HOUSE_STYLE_KIND = "house_style"
VALID_AXES = ("width", "height", "depth")
_ENTRY_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]*$")
_TOKEN_RE = re.compile(r"[a-z0-9]+")


class LibraryLookupError(KeyError):
    """KeyError subclass whose string form is not wrapped in extra repr quotes."""

    def __str__(self) -> str:
        return str(self.args[0]) if self.args else ""


def no_library_message() -> str:
    """Human-readable guidance when no library is configured or present."""
    return (
        "No meshwright library found. Create a './library' folder, pass '--library DIR', "
        f"or set {ENV_LIBRARY}=DIR, then add entries with add_to_library / 'meshwright library add'."
    )


def resolve_library_dir(
    explicit: str | os.PathLike[str] | None = None,
    *,
    cwd: Path | None = None,
    env: Mapping[str, str] | None = None,
) -> Path | None:
    """Resolve the active library directory: explicit flag -> MESHWRIGHT_LIBRARY -> ./library if present."""
    if explicit is not None:
        raw = str(explicit).strip()
        if raw:
            return Path(raw).expanduser().resolve()

    environ = os.environ if env is None else env
    env_val = environ.get(ENV_LIBRARY, "").strip()
    if env_val:
        return Path(env_val).expanduser().resolve()

    base = Path.cwd() if cwd is None else Path(cwd)
    default_dir = base / "library"
    if default_dir.is_dir():
        return default_dir.resolve()
    return None


def validate_entry_name(name: str) -> str:
    """Validate that an entry name is safe as a folder and identifier slug."""
    if not isinstance(name, str) or not name.strip():
        raise ValueError("Library entry name must be a non-empty string.")
    cleaned = name.strip()
    if not _ENTRY_NAME_RE.match(cleaned):
        raise ValueError(
            f"Invalid library entry name {name!r}: use letters, digits, underscores, or hyphens "
            "(starting with a letter or digit)."
        )
    return cleaned


def _tokenize(text: str) -> list[str]:
    return _TOKEN_RE.findall(text.lower())


def _unique_tokens(text: str) -> list[str]:
    seen: set[str] = set()
    out: list[str] = []
    for tok in _tokenize(text):
        if tok not in seen:
            seen.add(tok)
            out.append(tok)
    return out


def _nearest_names(name: str, candidates: Sequence[str]) -> list[str]:
    return difflib.get_close_matches(name, list(candidates), n=3, cutoff=0.4)


def _format_unknown_entry_error(
    name: str,
    *,
    requested_kind: str | None,
    entries: Mapping[str, dict[str, Any]],
) -> str:
    if name in entries and requested_kind is not None:
        actual = entries[name].get("kind")
        if actual != requested_kind:
            other_method = "lib.asset" if actual == "asset" else "lib.part"
            return (
                f"Library entry {name!r} is a {actual}, not a {requested_kind}; "
                f"use {other_method}({name!r}) instead."
            )

    if requested_kind is not None:
        same_kind = sorted(k for k, v in entries.items() if v.get("kind") == requested_kind)
    else:
        same_kind = sorted(entries.keys())

    all_names = sorted(entries.keys())
    suggestions = _nearest_names(name, same_kind) or _nearest_names(name, all_names)
    kind_label = f"{requested_kind} " if requested_kind else ""
    msg = f"Unknown library {kind_label}entry {name!r}."
    if suggestions:
        msg += f" Did you mean: {', '.join(repr(s) for s in suggestions)}?"
    if same_kind:
        shown = same_kind[:15]
        suffix = f" (+{len(same_kind) - 15} more)" if len(same_kind) > 15 else ""
        msg += f" Available {kind_label}entries: {', '.join(shown)}{suffix}."
    else:
        msg += f" No {kind_label}entries found in the library."
    return msg


def extract_part_make_info(script_text: str) -> tuple[str | None, str | None]:
    """Statically extract the signature and docstring of top-level make(...) from a part script."""
    try:
        tree = ast.parse(script_text)
    except SyntaxError:
        return None, None

    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and node.name == "make":
            args_str = ast.unparse(node.args)
            ret_str = f" -> {ast.unparse(node.returns)}" if node.returns is not None else ""
            signature = f"make({args_str}){ret_str}"
            docstring = ast.get_docstring(node) or ""
            return signature, docstring
    return None, None


def _iter_entry_metadata(lib_dir: Path) -> dict[str, dict[str, Any]]:
    """Read all valid entry.json files under lib_dir, keyed by entry name."""
    entries: dict[str, dict[str, Any]] = {}
    if not lib_dir.is_dir():
        return entries
    for child in sorted(lib_dir.iterdir(), key=lambda p: p.name):
        if not child.is_dir():
            continue
        meta_path = child / "entry.json"
        script_path = child / "asset.py"
        if not meta_path.is_file() or not (script_path.is_file() or (child / "house_style.json").is_file()):
            continue
        try:
            meta = json.loads(meta_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        if isinstance(meta, dict) and isinstance(meta.get("name"), str):
            entries[meta["name"]] = meta
    return entries


def _normalize_size_bounds(
    min_size: Mapping[str, Any] | float | int | None,
    max_size: Mapping[str, Any] | float | int | None,
) -> dict[str, tuple[float | None, float | None]]:
    """Normalize min_size and max_size into per-axis (lo, hi) bounds."""
    bounds: dict[str, list[float | None]] = {axis: [None, None] for axis in VALID_AXES}

    def _apply_bound(axis: str, lo: float | None, hi: float | None) -> None:
        if lo is not None:
            cur = bounds[axis][0]
            bounds[axis][0] = lo if cur is None else max(cur, lo)
        if hi is not None:
            cur = bounds[axis][1]
            bounds[axis][1] = hi if cur is None else min(cur, hi)

    def _parse_spec(spec: Mapping[str, Any] | float | int | None, is_min: bool) -> None:
        if spec is None:
            return
        if isinstance(spec, (int, float)) and not isinstance(spec, bool):
            val = float(spec)
            for axis in VALID_AXES:
                _apply_bound(axis, val if is_min else None, None if is_min else val)
            return
        if isinstance(spec, Mapping):
            for axis, raw in spec.items():
                if axis not in VALID_AXES:
                    raise ValueError(
                        f"Invalid size axis {axis!r}; expected one of {', '.join(VALID_AXES)}."
                    )
                if isinstance(raw, (list, tuple)) and len(raw) == 2:
                    lo = None if raw[0] is None else float(raw[0])
                    hi = None if raw[1] is None else float(raw[1])
                    _apply_bound(axis, lo, hi)
                elif isinstance(raw, (int, float)) and not isinstance(raw, bool):
                    val = float(raw)
                    _apply_bound(axis, val if is_min else None, None if is_min else val)
                else:
                    raise ValueError(
                        f"Invalid size bound for {axis!r}: expected a number or [lo, hi] pair, got {raw!r}."
                    )
            return
        raise ValueError(f"Invalid size filter {spec!r}; expected a dict or number.")

    _parse_spec(min_size, is_min=True)
    _parse_spec(max_size, is_min=False)
    return {axis: (pair[0], pair[1]) for axis, pair in bounds.items()}


def _size_matches(
    size_m: Mapping[str, Any] | None,
    bounds: Mapping[str, tuple[float | None, float | None]],
) -> bool:
    if not isinstance(size_m, Mapping):
        return all(lo is None and hi is None for lo, hi in bounds.values())
    for axis, (lo, hi) in bounds.items():
        if lo is None and hi is None:
            continue
        val = size_m.get(axis)
        if not isinstance(val, (int, float)):
            return False
        if lo is not None and float(val) < lo - 1e-9:
            return False
        if hi is not None and float(val) > hi + 1e-9:
            return False
    return True


def _token_match_weight(word: str, tokens: set[str], exact_w: float, sub_w: float) -> float:
    if word in tokens:
        return exact_w
    if len(word) >= 3:
        for tok in tokens:
            if word in tok or (len(tok) >= 3 and tok in word):
                return sub_w
    return 0.0


def _score_entry(meta: Mapping[str, Any], query_words: Sequence[str]) -> tuple[int, float]:
    name_tokens = set(_tokenize(str(meta.get("name", ""))))
    tag_tokens: set[str] = set()
    for t in meta.get("tags", []) or []:
        tag_tokens.update(_tokenize(str(t)))
    part_tokens: set[str] = set()
    for p in meta.get("parts", []) or []:
        part_tokens.update(_tokenize(str(p)))
    desc_tokens = set(_tokenize(str(meta.get("description", ""))))

    matched_words = 0
    total_score = 0.0
    for word in query_words:
        w_name = _token_match_weight(word, name_tokens, exact_w=6.0, sub_w=4.0)
        w_tag = _token_match_weight(word, tag_tokens, exact_w=5.0, sub_w=3.0)
        w_part = _token_match_weight(word, part_tokens, exact_w=2.0, sub_w=1.5)
        w_desc = _token_match_weight(word, desc_tokens, exact_w=2.0, sub_w=1.0)
        word_score = w_name + w_tag + w_part + w_desc
        if word_score > 0.0:
            matched_words += 1
            total_score += word_score
    return matched_words, total_score


# Slice 39c round 2: words a query carries that say nothing about the entry ("a sports car" matched 21
# entries on "a"), and the relevance floor: an entry is a close match only when a query word is a whole
# word (or its plural) of its name, description, tags or parts. Below the floor the search says so instead of listing
# entries that share part of a word ("car" in "cards") or only a word of their description.
_STOP_WORDS = frozenset({"a", "an", "the", "of", "with", "and", "or", "for", "in", "on", "to", "my", "some"})


def _close_word(word: str, tokens: set[str]) -> bool:
    if word in tokens:
        return True
    return any(tok in (word + "s", word + "es") or word in (tok + "s", tok + "es") for tok in tokens)


def _is_close_match(meta: Mapping[str, Any], query_words: Sequence[str]) -> bool:
    tokens = set(_tokenize(str(meta.get("name", ""))))
    tokens.update(_tokenize(str(meta.get("description", ""))))
    for t in meta.get("tags", []) or []:
        tokens.update(_tokenize(str(t)))
    for part in meta.get("parts", []) or []:
        tokens.update(_tokenize(str(part)))
    return any(_close_word(w, tokens) for w in query_words)


def search_library(
    query: str = "",
    *,
    kind: str | None = None,
    tags: Sequence[str] | None = None,
    min_size: Mapping[str, Any] | float | int | None = None,
    max_size: Mapping[str, Any] | float | int | None = None,
    max_triangles: int | None = None,
    limit: int = 10,
    library_dir: str | os.PathLike[str] | None = None,
) -> dict[str, Any]:
    """Search library entries by keyword, kind, tags, size bounds, and triangle budget."""
    lib_dir = resolve_library_dir(library_dir)
    if lib_dir is None or not lib_dir.is_dir():
        return {
            "ok": False,
            "library": str(lib_dir) if lib_dir is not None else None,
            "message": no_library_message(),
            "results": [],
        }

    if kind is not None and kind not in VALID_KINDS:
        raise ValueError(f"Invalid kind {kind!r}; expected one of {', '.join(VALID_KINDS)}.")

    req_tags = [t.strip().lower() for t in (tags or []) if isinstance(t, str) and t.strip()]
    size_bounds = _normalize_size_bounds(min_size, max_size)
    query_words = _unique_tokens(query or "")
    if len(query_words) > 1 or (query_words and query_words[0] in _STOP_WORDS):
        query_words = [w for w in query_words if w not in _STOP_WORDS]

    entries = _iter_entry_metadata(lib_dir)
    scored: list[tuple[int, float, str, dict[str, Any]]] = []

    for name, meta in entries.items():
        if kind is not None and meta.get("kind") != kind:
            continue
        if req_tags:
            entry_tags = {str(t).strip().lower() for t in (meta.get("tags") or [])}
            if not all(rt in entry_tags for rt in req_tags):
                continue
        if not _size_matches(meta.get("size_m"), size_bounds):
            continue
        if max_triangles is not None:
            tris = meta.get("triangles")
            if not isinstance(tris, int) or tris > max_triangles:
                continue

        if query_words:
            matched_words, score = _score_entry(meta, query_words)
            if matched_words == 0:
                continue
        else:
            matched_words, score = 0, 0.0

        scored.append((-matched_words, -score, name, meta))

    scored.sort(key=lambda item: (item[0], item[1], item[2]))

    close = [item for item in scored if _is_close_match(item[3], query_words)] if query_words else scored
    if query_words and scored and not close:
        nearest = [name for _, _, name, _ in scored[:3]]
        return {
            "ok": True,
            "library": str(lib_dir),
            "count": 0,
            "total_matches": 0,
            "close_match": False,
            "nearest": nearest,
            "message": (
                f"No close match for {query!r} in the library: no entry has these words in its name, "
                f"description, tags or parts (the nearest, {', '.join(nearest)}, share only part of a word). Build it from scratch, or search again with another word."
            ),
            "results": [],
        }
    scored = close

    cap = max(0, int(limit))
    hits: list[dict[str, Any]] = []
    for _, _, name, meta in scored[:cap]:
        hit: dict[str, Any] = {
            "name": meta["name"],
            "kind": meta["kind"],
            "description": meta.get("description", ""),
            "tags": list(meta.get("tags", [])),
            "size_m": meta.get("size_m"),
            "triangles": meta.get("triangles"),
        }
        if meta.get("kind") == "part":
            script_path = lib_dir / name / "asset.py"
            if script_path.is_file():
                sig, doc = extract_part_make_info(script_path.read_text(encoding="utf-8"))
                hit["signature"] = sig
                hit["docstring"] = doc
        if meta.get("warnings"):
            hit["warnings"] = list(meta["warnings"])
        if meta.get("kind") == HOUSE_STYLE_KIND:
            hit["version"] = meta.get("version")
            hit["palette"] = list(meta.get("palette") or [])
        hits.append(hit)

    return {
        "ok": True,
        "library": str(lib_dir),
        "count": len(hits),
        "total_matches": len(scored),
        "results": hits,
    }


def get_entry(
    name: str,
    *,
    library_dir: str | os.PathLike[str] | None = None,
) -> dict[str, Any]:
    """Return metadata, script text, and sheet path for a library entry."""
    lib_dir = resolve_library_dir(library_dir)
    if lib_dir is None or not lib_dir.is_dir():
        return {
            "ok": False,
            "code": "no_library",
            "message": no_library_message(),
        }

    entries = _iter_entry_metadata(lib_dir)
    if name not in entries:
        return {
            "ok": False,
            "code": "not_found",
            "message": _format_unknown_entry_error(name, requested_kind=None, entries=entries),
        }

    entry_dir = lib_dir / name
    meta = entries[name]
    script_path = entry_dir / "asset.py"
    sheet_path = entry_dir / "sheet.png"
    report_path = entry_dir / "report.json"
    if meta.get("kind") == HOUSE_STYLE_KIND:
        # Slice 37: a house style; its "script" is the house_style.json text.
        style_path = entry_dir / "house_style.json"
        style_text = style_path.read_text(encoding="utf-8") if style_path.is_file() else "{}"
        return {
            "ok": True,
            "library": str(lib_dir),
            "metadata": meta,
            "script": style_text,
            "house_style": json.loads(style_text),
            "files": {
                "entry": str(entry_dir / "entry.json"),
                "house_style": str(style_path),
                "script": None,
                "report": None,
                "sheet": str(sheet_path) if sheet_path.is_file() else None,
            },
        }

    return {
        "ok": True,
        "library": str(lib_dir),
        "metadata": meta,
        "script": script_path.read_text(encoding="utf-8"),
        "files": {
            "entry": str(entry_dir / "entry.json"),
            "script": str(script_path),
            "report": str(report_path) if report_path.is_file() else None,
            "sheet": str(sheet_path) if sheet_path.is_file() else None,
        },
    }


def _extract_palette_hexes(report: Mapping[str, Any]) -> list[str]:
    """Collect unique hex colours in build order from a report's parts."""
    seen: set[str] = set()
    hexes: list[str] = []
    for part in report.get("parts", []) or []:
        colors = part.get("colors")
        entries = colors if isinstance(colors, list) and colors else [part.get("color")]
        for col in entries:
            if isinstance(col, Mapping):
                h = col.get("hex")
                if isinstance(h, str) and h not in seen:
                    seen.add(h)
                    hexes.append(h)
    return hexes


def _normalize_tags(tags: Sequence[str] | str) -> list[str]:
    raw_list = [tags] if isinstance(tags, str) else list(tags)
    seen: set[str] = set()
    cleaned: list[str] = []
    for item in raw_list:
        for piece in str(item).split(","):
            t = piece.strip().lower()
            if t and t not in seen:
                seen.add(t)
                cleaned.append(t)
    return cleaned


def add_to_library(
    script: str | os.PathLike[str],
    name: str,
    description: str,
    tags: Sequence[str] | str,
    *,
    kind: str = "asset",
    source: str = "",
    replace: bool = False,
    library_dir: str | os.PathLike[str] | None = None,
    extra_files: Sequence[str | os.PathLike[str]] | None = None,
    seed: int = 0,
    timeout: float = DEFAULT_TIMEOUT_S,
) -> dict[str, Any]:
    """Build a script cleanly and write it as a new (or replaced) library entry."""
    try:
        clean_name = validate_entry_name(name)
    except ValueError as exc:
        return {"ok": False, "code": "invalid_name", "message": str(exc), "errors": [], "warnings": []}

    if kind not in VALID_KINDS or kind == HOUSE_STYLE_KIND:
        return {
            "ok": False,
            "code": "invalid_kind",
            "message": f"Invalid kind {kind!r}; expected 'asset' or 'part'.",
            "errors": [],
            "warnings": [],
        }

    clean_desc = str(description or "").strip()
    if not clean_desc:
        return {
            "ok": False,
            "code": "invalid_description",
            "message": "Description must be a non-empty string.",
            "errors": [],
            "warnings": [],
        }
    clean_tags = _normalize_tags(tags)

    lib_dir = resolve_library_dir(library_dir)
    if lib_dir is None:
        return {
            "ok": False,
            "code": "no_library",
            "message": no_library_message(),
            "errors": [],
            "warnings": [],
        }

    entry_dir = lib_dir / clean_name
    if entry_dir.exists() and not replace:
        return {
            "ok": False,
            "code": "already_exists",
            "message": (
                f"Library entry {clean_name!r} already exists in {lib_dir}. "
                "Pass replace=True (or --replace) to overwrite it."
            ),
            "errors": [],
            "warnings": [],
        }

    # Resolve script as either a path to a .py file or inline Python source.
    script_parent: Path | None = None
    if isinstance(script, os.PathLike):
        src_path = Path(script)
        if not src_path.is_file():
            return {
                "ok": False,
                "code": "script_not_found",
                "message": f"Script file not found: {src_path}",
                "errors": [],
                "warnings": [],
            }
        script_text = src_path.read_text(encoding="utf-8")
        script_parent = src_path.resolve().parent
    elif isinstance(script, str):
        if "\n" not in script and Path(script).is_file():
            src_path = Path(script)
            script_text = src_path.read_text(encoding="utf-8")
            script_parent = src_path.resolve().parent
        elif "\n" in script or any(tok in script for tok in ("def build", "def make", "import ")):
            script_text = script
        else:
            return {
                "ok": False,
                "code": "script_not_found",
                "message": f"Script file not found: {script}",
                "errors": [],
                "warnings": [],
            }
    else:
        return {
            "ok": False,
            "code": "invalid_script",
            "message": f"Expected a script file path or Python source string, got {type(script).__name__}.",
            "errors": [],
            "warnings": [],
        }

    # Gather supporting files to stage and copy into the entry folder.
    staged_extras: list[Path] = []
    seen_extra_names: set[str] = set()
    for ef in extra_files or []:
        ef_path = Path(ef)
        if not ef_path.is_file():
            return {
                "ok": False,
                "code": "extra_file_not_found",
                "message": f"Extra file not found: {ef_path}",
                "errors": [],
                "warnings": [],
            }
        if ef_path.name not in seen_extra_names:
            seen_extra_names.add(ef_path.name)
            staged_extras.append(ef_path.resolve())

    # If the script lives next to a palette.json and references it, include it automatically.
    if (
        script_parent is not None
        and "palette.json" in script_text
        and "palette.json" not in seen_extra_names
        and (script_parent / "palette.json").is_file()
    ):
        seen_extra_names.add("palette.json")
        staged_extras.append((script_parent / "palette.json").resolve())

    # Build in an isolated temporary directory first so failures never pollute the library.
    with tempfile.TemporaryDirectory(prefix=f"mw_lib_{clean_name}_") as tmp_str:
        tmp_root = Path(tmp_str)
        src_dir = tmp_root / "src"
        out_dir = tmp_root / "out"
        src_dir.mkdir()
        out_dir.mkdir()

        staged_script = src_dir / "asset.py"
        staged_script.write_text(script_text, encoding="utf-8")
        for ef_path in staged_extras:
            shutil.copy2(ef_path, src_dir / ef_path.name)
        # Slice 9c: the script's models/ and textures/ come along, so the build finds them.
        stage_script_folders(script_parent, src_dir)

        report, _ = run_build(
            staged_script,
            seed=seed,
            out_dir=out_dir,
            timeout=timeout,
            render="sheet",
            library_dir=lib_dir if lib_dir.is_dir() else None,
            entry_kind=kind,
            part_name=clean_name,
        )

        errors = list(report.get("errors") or [])
        warnings = list(report.get("warnings") or [])
        # kj could not keep his printable enclosure (7 December): print warnings depend on the process and size a
        # print is made at, so they are stored on the entry, as advice is, and never refuse a save.
        stored_classes = ("advice", "print")
        defect_warnings = [w for w in warnings if w.get("class") not in stored_classes]
        advice_warnings = [w for w in warnings if w.get("class") in stored_classes]
        sheet_str = (report.get("files") or {}).get("sheet")
        sheet_ok = isinstance(sheet_str, str) and Path(sheet_str).is_file()

        if not report.get("ok") or errors or defect_warnings or not sheet_ok:
            reasons: list[str] = []
            if errors:
                reasons.append(f"{len(errors)} error(s)")
            if defect_warnings:
                reasons.append(f"{len(defect_warnings)} defect warning(s)")
            if not sheet_ok and not errors:
                reasons.append("sheet image was not produced")
            return {
                "ok": False,
                "code": "unclean_build",
                "message": (
                    f"Refused to add {clean_name!r} to library: build is not clean "
                    f"({', '.join(reasons) or 'build failed'}). Fix all errors and defect warnings "
                    "first (or allow an intentional defect with mw.allow(...) and a reason)."
                ),
                "errors": errors,
                "warnings": warnings,
                "report": report,
            }

        # Slice 9c: the models and pictures the build used are copied into the entry.
        file_bases = [src_dir, Path.cwd()] + [
            lib_dir / str(u.get("name")) for u in (report.get("library") or []) if isinstance(u, dict)
        ]
        try:
            used_files = collect_used_files(report, file_bases)
        except LibraryFileError as exc:
            return {
                "ok": False,
                "code": "file_not_copied",
                "message": f"Refused to add {clean_name!r} to library: {exc}",
                "errors": [],
                "warnings": warnings,
            }

        # Derive metadata strictly from the accepted report.
        entry_meta: dict[str, Any] = {
            "name": clean_name,
            "kind": kind,
            "description": clean_desc,
            "tags": clean_tags,
            "size_m": report["size_m"],
            "triangles": report["triangles"],
            "parts": [p["name"] for p in (report.get("parts") or [])],
            "joints": [j["node"] for j in (report.get("joints") or [])],
            "sockets": [s["name"] for s in (report.get("sockets") or [])],
            "palette": _extract_palette_hexes(report),
            "added": datetime.date.today().isoformat(),
            "source": str(source or ""),
        }
        if advice_warnings:
            entry_meta["warnings"] = advice_warnings

        stored_report = dict(report)
        stored_report["files"] = {"report": "report.json", "sheet": "sheet.png"}

        lib_dir.mkdir(parents=True, exist_ok=True)
        stage_entry = Path(tempfile.mkdtemp(prefix=f".staging_{clean_name}_", dir=lib_dir))
        os.chmod(stage_entry, 0o755)
        try:
            (stage_entry / "entry.json").write_text(
                json.dumps(entry_meta, indent=2) + "\n", encoding="utf-8"
            )
            (stage_entry / "asset.py").write_text(script_text, encoding="utf-8")
            (stage_entry / "report.json").write_text(
                json.dumps(stored_report, indent=2) + "\n", encoding="utf-8"
            )
            shutil.copy2(Path(sheet_str), stage_entry / "sheet.png")
            for ef_path in staged_extras:
                shutil.copy2(ef_path, stage_entry / ef_path.name)
            carried = copy_used_files(used_files, stage_entry)

            if entry_dir.exists():
                shutil.rmtree(entry_dir)
            stage_entry.rename(entry_dir)
        except Exception:
            if stage_entry.exists():
                shutil.rmtree(stage_entry, ignore_errors=True)
            raise

    result_dict: dict[str, Any] = {
        "ok": True,
        "library": str(lib_dir),
        "entry": entry_meta,
        "files": {
            "entry": str(entry_dir / "entry.json"),
            "script": str(entry_dir / "asset.py"),
            "report": str(entry_dir / "report.json"),
            "sheet": str(entry_dir / "sheet.png"),
        },
    }
    if carried:
        result_dict["files"]["carried"] = [str(entry_dir / rel) for rel in carried]
    if advice_warnings:
        result_dict["warnings"] = advice_warnings
    return result_dict


class Library:
    """Handle to a meshwright library folder used from asset scripts via mw.library()."""

    def __init__(
        self,
        path: Path,
        *,
        usage_sink: list[dict[str, str]] | None = None,
    ) -> None:
        self._dir = Path(path).resolve()
        self._used: list[dict[str, str]] = [] if usage_sink is None else usage_sink
        self._loaded: dict[tuple[str, str], ModuleType] = {}
        self._loading: set[tuple[str, str]] = set()

    @property
    def path(self) -> Path:
        """Absolute path to the library folder."""
        return self._dir

    def used_entries(self) -> list[dict[str, str]]:
        """Return entries loaded during this build in first-use order."""
        return [dict(item) for item in self._used]

    def _record_usage(self, name: str, kind: str) -> None:
        entry = {"name": name, "kind": kind}
        if entry not in self._used:
            self._used.append(entry)

    def _load_module(self, name: str, expected_kind: str) -> ModuleType:
        if not self._dir.is_dir():
            raise FileNotFoundError(
                f"Library directory does not exist: {self._dir}. {no_library_message()}"
            )

        entries = _iter_entry_metadata(self._dir)
        meta = entries.get(name)
        if meta is None or meta.get("kind") != expected_kind:
            raise LibraryLookupError(
                _format_unknown_entry_error(name, requested_kind=expected_kind, entries=entries)
            )

        key = (expected_kind, name)
        if key in self._loaded:
            self._record_usage(name, expected_kind)
            return self._loaded[key]

        if key in self._loading:
            raise RuntimeError(f"Circular library import involving {expected_kind} {name!r}.")

        script_path = (self._dir / name / "asset.py").resolve()
        mod_name = f"_meshwright_lib_{expected_kind}_{name}"
        spec = importlib.util.spec_from_file_location(mod_name, script_path)
        if spec is None or spec.loader is None:
            raise ImportError(f"Could not load library {expected_kind} {name!r} from {script_path}.")
        module = importlib.util.module_from_spec(spec)
        self._loading.add(key)
        try:
            spec.loader.exec_module(module)
        finally:
            self._loading.discard(key)

        self._loaded[key] = module
        self._record_usage(name, expected_kind)
        return module

    def part(self, name: str) -> Callable[..., Any]:
        """Return the make(...) function of a 'part' entry in this library."""
        module = self._load_module(name, "part")
        make_fn = getattr(module, "make", None)
        if make_fn is None or not callable(make_fn):
            raise AttributeError(
                f"Library part {name!r} does not define a callable make(...) function."
            )

        @functools.wraps(make_fn)
        def _tagged_make(*args: Any, **kwargs: Any) -> Any:
            result = make_fn(*args, **kwargs)
            tag_fn = getattr(result, "_with_library_tag", None)
            if callable(tag_fn):
                geom_kwargs = sorted((k, v) for k, v in kwargs.items() if k != "name")
                sig_payload = f"{name}|{args!r}|{geom_kwargs!r}".encode("utf-8")
                digest = hashlib.sha256(sig_payload).digest()
                tag_u64 = int.from_bytes(digest[:8], "little") or 1
                result = tag_fn(tag_u64)
            # Slice 38b: advice on these parts folds as coming from the library.
            from meshwright import _core

            _core._record_library_part(name, result)
            return result

        return _tagged_make

    def asset(self, name: str) -> ModuleType:
        """Return the loaded module of an 'asset' entry in this library.

        Its `build(seed)` returns an Asset; give it to `mw.asset(...)` or `mw.group(...)`, or call
        `.group("name")` on it, to place it inside your own asset.
        """
        from meshwright._nest import tag_module

        return tag_module(self._load_module(name, "asset"), name)

    def mesh(self, entry: str, /, **kwargs: Any) -> Any:
        """Use a library entry's built glb as one mesh Part (when its script's pieces are not wanted).

        Takes the keyword arguments of `mw.mesh` (name, size, scale, material, materials, triangles, ...).
        """
        from meshwright._model import library_mesh

        part = library_mesh(self, entry, **kwargs)
        self._record_usage(entry, "mesh")
        return part

    def __repr__(self) -> str:
        return f"Library({str(self._dir)!r})"
