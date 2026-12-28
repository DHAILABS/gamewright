"""Subprocess worker that imports and runs a meshwright asset script."""

from __future__ import annotations

import argparse
import importlib.util
import inspect
import json

from meshwright._version import stamp as _version_stamp
import sys
import time
import traceback
from pathlib import Path
from typing import Any

import meshwright as mw
from meshwright._core import (
    _render_labeled_lineup_png,
    _render_lineup_png,
)
from meshwright._glb_bytes import glb_bytes
from meshwright._library import Library, resolve_library_dir
from meshwright._check_extras import explain_triangles as _explain_triangles
from meshwright._check_extras import finish_check as _finish_check
from meshwright._model import build_asset_artifacts as _build_asset_artifacts
from meshwright._runner import normalize_render_mode, render_file_slug, render_groups
from meshwright._notes import WorkerNotes

# Slice 30: `--locate`, `--marks`, `--locate-only` for the single-asset build (set by _main_build).
_NOTES: WorkerNotes | None = None
# Slice 29: print options from the command line, and whether `--render print` was asked.
_PRINT_CLI: dict[str, Any] | None = None
_PRINT_RENDER: bool = False
# Slice 29b: whether `--render "print preview"` was asked.
_PRINT_PREVIEW: bool = False

MEMORY_LIMIT_BYTES = 2 * 1024 * 1024 * 1024  # 2 GiB


def _round4(val: float) -> float:
    r = round(val, 4)
    return 0.0 if r == 0.0 else r


# Slice 35 (film findings 2, item 18): the 2 GiB limit is on memory a build writes (RLIMIT_DATA:
# the heap and private writable mappings), not on address space. Address space also counts what
# threads and allocator arenas only reserve, so a 111-part bake failed one run in two ("failed to
# spawn thread", or out_of_memory) though it used far less. Address space keeps a wide backstop.
ADDRESS_SPACE_BACKSTOP_BYTES = 16 * 1024 * 1024 * 1024  # 16 GiB


def _lower_limit(which: int, limit: int) -> None:
    import resource

    try:
        soft, hard = resource.getrlimit(which)
    except (OSError, ValueError):
        return
    if hard != resource.RLIM_INFINITY:
        limit = min(limit, hard)
    if soft == resource.RLIM_INFINITY or soft > limit:
        try:
            resource.setrlimit(which, (limit, hard))
        except (OSError, ValueError):
            pass


def _apply_memory_limit() -> None:
    """Set the 2 GiB limit and record which one holds (slice 38, item 1): `RLIMIT_DATA` where the
    kernel enforces it, else `RLIMIT_AS` at 2 GiB as before slice 35 (gVisor does not enforce
    `RLIMIT_DATA`, so the container's cap killed the build without the worker's own error)."""
    global _MEMORY_LIMIT
    # Windows has no such limits, so there the report names none.
    if sys.platform != "win32":
        from meshwright._memlimit import apply_memory_limit

        _MEMORY_LIMIT = apply_memory_limit(MEMORY_LIMIT_BYTES, ADDRESS_SPACE_BACKSTOP_BYTES, _lower_limit)

    # Slice 34: on an abort (memory) or the runner's SIGUSR1 (time), write the script's stack to
    # stderr, so the runner can name the call and the part that was running (meshwright._where).
    import faulthandler
    import signal

    faulthandler.enable(all_threads=True)
    if hasattr(signal, "SIGUSR1"):
        faulthandler.register(signal.SIGUSR1, all_threads=True)


# Which limit `_apply_memory_limit` set: {"kind": "data" | "address_space", "bytes": n}, written
# into every report the worker stamps as `report["memory_limit"]` (an addition, slice 38).
_MEMORY_LIMIT: dict[str, Any] | None = None


def _house_for_variant(
    rep: dict[str, Any], asset_obj: Any, check: dict[str, Any], style: str | None, look_json: str | None
) -> None:
    """Slice 38: a seed's or form's report gets the house style's entry and drift warning as a
    single build's does. Its report has no `look` or `atlas` keys, which the entry reads, so they
    come from the build's check without being added to the report."""
    from meshwright._house_worker import add_to_report

    view = dict(rep)
    for key in ("look", "atlas", "tiled"):
        if check.get(key) is not None:
            view.setdefault(key, check[key])
    add_to_report(view, asset_obj, style, look_json)
    for key in ("house_style", "clean", "warnings"):
        if key in view:
            rep[key] = view[key]


def _stamp(report: dict) -> dict:
    report = _version_stamp(report)
    if _MEMORY_LIMIT is not None:
        report.setdefault("memory_limit", dict(_MEMORY_LIMIT))
    return report


def _is_meshwright_frame(filename: str) -> bool:
    pkg_dir = str(Path(mw.__file__).resolve().parent)
    try:
        resolved = str(Path(filename).resolve())
    except OSError:
        resolved = filename
    return resolved.startswith(pkg_dir)


def _format_script_error(exc: BaseException, script_path: Path) -> dict[str, Any]:
    if isinstance(exc, mw.ImageMissingError):
        return {
            "code": "image_missing",
            "message": str(exc),
            "image": exc.image_name,
        }
    if isinstance(exc, mw.ModelMissingError):
        return {
            "code": "model_missing",
            "message": str(exc),
            "model": exc.model_ref,
        }
    script_resolved = str(script_path.resolve())
    exc_type = type(exc).__name__

    if isinstance(exc, SyntaxError):
        line = exc.lineno
        tb_lines = ["Traceback (most recent call last):"]
        if exc.filename:
            tb_lines.append(f'  File "{exc.filename}", line {line or "?"}')
        if exc.text:
            tb_lines.append(f"    {exc.text.rstrip()}")
        tb_lines.append(f"{exc_type}: {exc.msg}")
        return {
            "code": "script_error",
            "message": f"{exc_type}: {exc.msg}",
            "exception_type": exc_type,
            "line": line,
            "traceback": "\n".join(tb_lines),
        }

    frames = traceback.extract_tb(exc.__traceback__)
    script_frames: list[traceback.FrameSummary] = []
    last_mw_frame: traceback.FrameSummary | None = None
    last_script_line: int | None = None

    for frame in frames:
        try:
            frame_resolved = str(Path(frame.filename).resolve())
        except OSError:
            frame_resolved = frame.filename

        if frame_resolved == script_resolved:
            script_frames.append(frame)
            last_script_line = frame.lineno
            last_mw_frame = None
        elif _is_meshwright_frame(frame.filename):
            last_mw_frame = frame

    kept = list(script_frames)
    if last_mw_frame is not None:
        kept.append(last_mw_frame)

    if kept:
        tb_text = (
            "Traceback (most recent call last):\n"
            + "".join(traceback.format_list(kept))
            + f"{exc_type}: {exc}"
        )
    else:
        tb_text = f"{exc_type}: {exc}"

    return {
        "code": "script_error",
        "message": f"{exc_type}: {exc}",
        "exception_type": exc_type,
        "line": last_script_line,
        "traceback": tb_text,
    }


def _write_error_report(
    out_dir: Path,
    seed: int,
    error: dict[str, Any],
    script_ms: float,
    total_ms: float,
    library_used: list[dict[str, str]] | None = None,
) -> None:
    report_path = out_dir / "report.json"
    report = {
        "ok": False,
        "clean": False,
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
        "library": list(library_used or []),
        "errors": [error],
        "warnings": [],
        "files": {"report": str(report_path)},
        "timings_ms": {
            "script": _round4(script_ms),
            "mesh": 0.0,
            "bake": 0.0,
            "render": 0.0,
            "render_tiles": {},
            "encode": 0.0,
            "export": 0.0,
            "total": _round4(total_ms),
        },
    }
    report_path.write_text(json.dumps(_stamp(report), indent=2) + "\n", encoding="utf-8")


def _call_with_optional_seed(fn: Any, seed: int, form: str | None = None) -> Any:
    sig = inspect.signature(fn)
    params = sig.parameters
    if len(params) == 0:
        return fn()
    has_var_kw = any(p.kind == inspect.Parameter.VAR_KEYWORD for p in params.values())
    kwargs: dict[str, Any] = {}
    if "seed" in params or has_var_kw:
        kwargs["seed"] = seed
    if form is not None and ("form" in params or has_var_kw):
        kwargs["form"] = form
    if kwargs:
        return fn(**kwargs)
    return fn(seed)


def _resolve_module_forms(module: Any, requested_forms: list[str] | None) -> list[str] | None:
    raw_forms = getattr(module, "FORMS", None)
    if raw_forms is None:
        if requested_forms is not None:
            raise ValueError("forms: script does not declare FORMS")
        return None
    if not isinstance(raw_forms, (list, tuple)) or len(raw_forms) == 0:
        raise ValueError("FORMS: must be a non-empty tuple or list of unique non-empty form names")
    declared: list[str] = []
    seen: set[str] = set()
    for i, item in enumerate(raw_forms):
        if not isinstance(item, str) or not item.strip():
            raise ValueError(f"FORMS[{i}]: expected a non-empty string, got {item!r}")
        tok = item.strip()
        if tok in seen:
            raise ValueError(f"FORMS: duplicate form name {tok!r}")
        seen.add(tok)
        declared.append(tok)
    if requested_forms is None:
        return declared
    unknown = [f for f in requested_forms if f not in seen]
    if unknown:
        raise ValueError(
            f"forms: unknown form(s) {', '.join(repr(u) for u in unknown)}; "
            f"available FORMS are: {', '.join(declared)}"
        )
    return list(requested_forms)


def _run_worker_multi_seeds(
    script_path: Path,
    seeds: list[int],
    out_dir: Path,
    render: str,
    library_dir: str | None = None,
    requested_forms: list[str] | None = None,
    beside_path: str | None = None,
    style: str | None = None,
    quality: str = "standard",
    lineup_view: str | None = None,
    look_json: str | None = None,
) -> int:
    t_total = time.perf_counter()
    out_dir.mkdir(parents=True, exist_ok=True)
    report_path = out_dir / "report.json"

    _apply_memory_limit()
    mw._set_script_dir(script_path.resolve().parent)

    usage_sink: list[dict[str, str]] = []
    resolved_lib = resolve_library_dir(library_dir)
    active_lib = (
        Library(resolved_lib, usage_sink=usage_sink)
        if resolved_lib is not None and resolved_lib.is_dir()
        else None
    )
    mw._set_active_library(active_lib, usage_sink)

    t_script = time.perf_counter()
    try:
        try:
            spec = importlib.util.spec_from_file_location("_meshwright_user_script", script_path)
            if spec is None or spec.loader is None:
                raise ImportError(f"Could not load Python module from {script_path}")
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
        except MemoryError:
            now = time.perf_counter()
            _write_error_report(
                out_dir,
                seeds[0],
                {"code": "out_of_memory", "message": "Script exceeded memory limit of 2 GiB."},
                (now - t_script) * 1000.0,
                (now - t_total) * 1000.0,
                usage_sink,
            )
            return 1
        except Exception as exc:
            now = time.perf_counter()
            _write_error_report(
                out_dir,
                seeds[0],
                _format_script_error(exc, script_path),
                (now - t_script) * 1000.0,
                (now - t_total) * 1000.0,
                usage_sink,
            )
            return 1

        build_fn = getattr(module, "build", None)
        if build_fn is None or not callable(build_fn):
            now = time.perf_counter()
            _write_error_report(
                out_dir,
                seeds[0],
                {
                    "code": "no_build",
                    "message": f"Script '{script_path}' does not define a callable build(seed) function.",
                },
                (now - t_script) * 1000.0,
                (now - t_total) * 1000.0,
                usage_sink,
            )
            return 1

        far_fn = getattr(module, "far", None)
        if far_fn is not None and not callable(far_fn):
            far_fn = None

        try:
            selected_forms = _resolve_module_forms(module, requested_forms)
        except ValueError as exc:
            now = time.perf_counter()
            _write_error_report(
                out_dir,
                seeds[0],
                {"code": "invalid_forms", "message": str(exc)},
                (now - t_script) * 1000.0,
                (now - t_total) * 1000.0,
                usage_sink,
            )
            return 1

        form_loop: list[str | None] = (
            list(selected_forms) if selected_forms is not None else [None]
        )

        variants: list[dict[str, Any]] = []
        flagged_seeds: list[dict[str, Any]] = []
        all_errors: list[dict[str, Any]] = []
        all_warnings: list[dict[str, Any]] = []
        seed_house_entry: dict[str, Any] | None = None
        lineup_items: list[tuple[str, mw.Asset]] = []
        seed_lineup_items: list[tuple[int, mw.Asset]] = []
        glbs_map: dict[str, str] = {}
        far_glbs_map: dict[str, str] = {}
        reports_map: dict[str, str] = {}
        first_asset_name: str | None = None

        total_script_ms = 0.0
        total_mesh_ms = 0.0
        total_bake_ms = 0.0
        total_export_ms = 0.0

        for form_name in form_loop:
            for s in seeds:
                mw._set_build_seed(s)
                ts0 = time.perf_counter()
                seed_err: dict[str, Any] | None = None
                asset_obj: Any = None
                far_obj: Any = None
                key_label = f"{form_name}_s{s}" if form_name is not None else str(s)
                file_tag = f"_{form_name}_s{s}" if form_name is not None else f"_s{s}"

                try:
                    mw._reset_pending_checks()
                    asset_obj = _call_with_optional_seed(build_fn, s, form=form_name)
                    if not isinstance(asset_obj, mw.Asset):
                        got_type = type(asset_obj).__name__
                        seed_err = {
                            "code": "bad_return",
                            "message": f"build(seed={s}) returned {got_type}, expected meshwright.Asset.",
                            "got_type": got_type,
                        }
                    elif far_fn is not None:
                        mw._reset_pending_checks()
                        far_obj = _call_with_optional_seed(far_fn, s, form=form_name)
                        if not isinstance(far_obj, mw.Asset):
                            got_type = type(far_obj).__name__
                            seed_err = {
                                "code": "bad_return",
                                "message": f"far(seed={s}) returned {got_type}, expected meshwright.Asset.",
                                "got_type": got_type,
                            }
                except MemoryError:
                    seed_err = {
                        "code": "out_of_memory",
                        "message": f"Script exceeded memory limit of 2 GiB on seed {s}.",
                    }
                except Exception as exc:
                    seed_err = _format_script_error(exc, script_path)

                s_script_ms = (time.perf_counter() - ts0) * 1000.0
                total_script_ms += s_script_ms

                if seed_err is not None:
                    stem = first_asset_name or script_path.stem
                    seed_report_path = out_dir / f"{stem}{file_tag}_report.json"
                    seed_report = {
                        "ok": False,
                        "clean": False,
                        "asset": first_asset_name,
                        "seed": s,
                        "triangles": 0,
                        "budget": None,
                        "size_m": None,
                        "bounds_m": None,
                        "parts": [],
                        "joints": [],
                        "sockets": [],
                        "textures": [],
                        "texture_bytes": 0,
                        "library": list(usage_sink),
                        "errors": [seed_err],
                        "warnings": [],
                        "files": {"report": str(seed_report_path)},
                        "timings_ms": {
                            "script": _round4(s_script_ms),
                            "mesh": 0.0,
                            "bake": 0.0,
                            "render": 0.0,
                            "render_tiles": {},
                            "encode": 0.0,
                            "export": 0.0,
                            "total": _round4(s_script_ms),
                        },
                    }
                    if form_name is not None:
                        seed_report["form"] = form_name
                    seed_report_path.write_text(
                        json.dumps(_stamp(seed_report), indent=2) + "\n", encoding="utf-8"
                    )
                    reports_map[key_label] = str(seed_report_path)
                    var_entry: dict[str, Any] = {
                        "seed": s,
                        "ok": False,
                        "clean": False,
                        "triangles": 0,
                        "budget": None,
                        "size_m": None,
                        "errors": [seed_err],
                        "warnings": [],
                        "files": {"report": str(seed_report_path)},
                    }
                    if form_name is not None:
                        var_entry["form"] = form_name
                    variants.append(var_entry)
                    flagged: dict[str, Any] = {"seed": s, "errors": [seed_err], "warnings": []}
                    if form_name is not None:
                        flagged["form"] = form_name
                    flagged_seeds.append(flagged)
                    tagged_err = {**seed_err, "seed": s}
                    if form_name is not None:
                        tagged_err["form"] = form_name
                    all_errors.append(tagged_err)
                    continue

                artifacts = _build_asset_artifacts(
                    asset_obj,
                    render="none",
                    far_asset=far_obj,
                    style=style,
                    quality=quality,
                    look_json=look_json,
                )
                check = _finish_check(json.loads(artifacts["check_json"]))
                s_ok: bool = artifacts["ok"]
                asset_name: str = check["asset"]
                if first_asset_name is None:
                    first_asset_name = asset_name

                total_mesh_ms += artifacts["mesh_ms"]
                total_bake_ms += artifacts.get("bake_ms", 0.0)
                total_export_ms += artifacts["export_ms"]

                seed_report_path = out_dir / f"{asset_name}{file_tag}_report.json"
                seed_files: dict[str, str] = {}
                if s_ok:
                    glb_path = out_dir / f"{asset_name}{file_tag}.glb"
                    glb_path.write_bytes(artifacts["glb"])
                    seed_files["glb"] = str(glb_path)
                    glbs_map[key_label] = str(glb_path)
                    if artifacts.get("far_glb") is not None:
                        far_glb_path = out_dir / f"{asset_name}{file_tag}_far.glb"
                        far_glb_path.write_bytes(artifacts["far_glb"])
                        seed_files["far_glb"] = str(far_glb_path)
                        far_glbs_map[key_label] = str(far_glb_path)
                    lod_glbs = artifacts.get("lod_glbs") or {}
                    if lod_glbs:
                        lod_paths: dict[str, str] = {}
                        for suffix, lbytes in lod_glbs.items():
                            lod_path = out_dir / f"{asset_name}{file_tag}{suffix}.glb"
                            lod_path.write_bytes(lbytes)
                            lod_paths[suffix.lstrip("_")] = str(lod_path)
                        seed_files["lods"] = lod_paths
                    if form_name is not None:
                        lineup_items.append((f"{form_name} s{s}", asset_obj))
                    else:
                        seed_lineup_items.append((s, asset_obj))
                seed_files["report"] = str(seed_report_path)
                reports_map[key_label] = str(seed_report_path)

                seed_report = {
                    "ok": s_ok,
                    "clean": bool(s_ok and not check["errors"] and not check["warnings"]),
                    "asset": asset_name,
                    "seed": s,
                    "triangles": check["triangles"],
                    "budget": check["budget"],
                    "size_m": check["size_m"],
                    "bounds_m": check["bounds_m"],
                    "parts": check["parts"],
                    "joints": check["joints"],
                    "sockets": check["sockets"],
                    "textures": check.get("textures", []),
                    "texture_bytes": check.get("texture_bytes", 0),
                    "clips": check.get("clips", []),
                    "library": list(usage_sink),
                    "errors": check["errors"],
                    "warnings": check["warnings"],
                    "files": seed_files,
                    "timings_ms": {
                        "script": _round4(s_script_ms),
                        "mesh": _round4(artifacts["mesh_ms"]),
                        **(
                            {"apparel_fit": _round4(float(artifacts["apparel_fit_ms"]))}
                            if artifacts.get("apparel_fit_ms") is not None
                            else {}
                        ),
                        "bake": _round4(artifacts.get("bake_ms", 0.0)),
                        **(
                            {
                                "bake_stages": {
                                    k: _round4(v)
                                    for k, v in (artifacts.get("bake_stages_ms") or {}).items()
                                }
                            }
                            if artifacts.get("bake_stages_ms")
                            else {}
                        ),
                        "render": 0.0,
                        "render_tiles": {},
                        "encode": 0.0,
                        "export": _round4(artifacts["export_ms"]),
                        "total": _round4(
                            s_script_ms
                            + artifacts["mesh_ms"]
                            + artifacts.get("bake_ms", 0.0)
                            + artifacts["export_ms"]
                        ),
                    },
                }
                if form_name is not None:
                    seed_report["form"] = form_name
                if check.get("rig") is not None:
                    seed_report["rig"] = check["rig"]
                if check.get("notes"):
                    seed_report["notes"] = check["notes"]
                if check.get("cover_shells") is not None:
                    seed_report["cover_shells"] = check["cover_shells"]
                if check.get("person") is not None:
                    seed_report["person"] = check["person"]
                if check.get("apparel") is not None:
                    seed_report["apparel"] = check["apparel"]
                if check.get("tile") is not None:
                    seed_report["tile"] = check["tile"]
                if check.get("far") is not None:
                    seed_report["far"] = check["far"]
                if check.get("style") is not None:
                    seed_report["style"] = check["style"]
                if check.get("materials") is not None:
                    seed_report["materials"] = check["materials"]
                if check.get("masks") is not None:
                    seed_report["masks"] = check["masks"]
                if check.get("toon") is not None:
                    seed_report["toon"] = check["toon"]
                if check.get("omitted_parts"):
                    seed_report["omitted_parts"] = check["omitted_parts"]
                if check.get("images"):
                    seed_report["images"] = check["images"]
                for _game_key in ("collision", "lod", "morphs", "lightmap_uv", "instancing", "models", "reference", "scatter", "shape", "budget_triangles", "look_set_aside"):
                    if check.get(_game_key) is not None:
                        seed_report[_game_key] = check[_game_key]
                if check.get("expectations"):
                    seed_report["expectations"] = check["expectations"]
                if check.get("allowances"):
                    seed_report["allowances"] = check["allowances"]
                if check.get("cards"):
                    seed_report["cards"] = check["cards"]
                if check.get("holes"):
                    seed_report["holes"] = check["holes"]
                # Slice 38: the house style's entry and drift warning, as a single build gets them
                # (the warning joins check["warnings"], so the summary and the variant see it too).
                _house_for_variant(seed_report, asset_obj, check, style, look_json)
                if seed_house_entry is None and seed_report.get("house_style") is not None:
                    seed_house_entry = seed_report["house_style"]
                seed_report_path.write_text(
                    json.dumps(_stamp(seed_report), indent=2) + "\n", encoding="utf-8"
                )

                variant_entry: dict[str, Any] = {
                    "seed": s,
                    "ok": s_ok,
                    "clean": bool(s_ok and not check["errors"] and not check["warnings"]),
                    "triangles": check["triangles"],
                    "budget": check["budget"],
                    "size_m": check["size_m"],
                    "errors": check["errors"],
                    "warnings": check["warnings"],
                    "files": seed_files,
                }
                if form_name is not None:
                    variant_entry["form"] = form_name
                if check.get("clips"):
                    variant_entry["clips"] = check["clips"]
                if check.get("far") is not None:
                    variant_entry["far"] = check["far"]
                variants.append(variant_entry)

                if check["errors"] or check["warnings"]:
                    fl: dict[str, Any] = {
                        "seed": s,
                        "errors": check["errors"],
                        "warnings": check["warnings"],
                    }
                    if form_name is not None:
                        fl["form"] = form_name
                    flagged_seeds.append(fl)
                for err in check["errors"]:
                    te = {**err, "seed": s}
                    if form_name is not None:
                        te["form"] = form_name
                    all_errors.append(te)
                for warn in check["warnings"]:
                    tw = {**warn, "seed": s}
                    if form_name is not None:
                        tw["form"] = form_name
                    all_warnings.append(tw)
    finally:
        mw._set_active_library(None, None)
        mw._set_build_seed(0)
        mw._set_script_dir(None)

    expected_count = len(seeds) * len(form_loop)
    all_ok = all(v["ok"] for v in variants) and len(variants) == expected_count
    summary_name = first_asset_name or script_path.stem
    summary_files: dict[str, Any] = {
        "report": str(report_path),
        "glbs": glbs_map,
        "reports": reports_map,
    }
    if far_glbs_map:
        summary_files["far_glbs"] = far_glbs_map

    beside_bytes: bytes | None = None
    if beside_path is not None:
        bp = Path(beside_path)
        if not bp.is_file():
            total_ms = (time.perf_counter() - t_total) * 1000.0
            _write_error_report(
                out_dir,
                seeds[0] if seeds else 0,
                {
                    "code": "render_error",
                    "message": f"beside: reference image not found: {beside_path!r}",
                },
                total_script_ms,
                total_ms,
                usage_sink,
            )
            return 1
        beside_bytes = bp.read_bytes()

    render_ms = 0.0
    if render != "none":
        if selected_forms is not None and lineup_items:
            t_ren = time.perf_counter()
            try:
                lineup_png = _render_labeled_lineup_png(
                    lineup_items,
                    None,
                    beside_png=beside_bytes,
                    view=lineup_view,
                    style=style,
                    quality=quality,
                    build_seed=seeds[0] if seeds else 0,
                    look_json=look_json,
                )
            except ValueError as exc:
                total_ms = (time.perf_counter() - t_total) * 1000.0
                _write_error_report(
                    out_dir,
                    seeds[0] if seeds else 0,
                    {"code": "render_error", "message": str(exc)},
                    total_script_ms,
                    total_ms,
                    usage_sink,
                )
                return 1
            render_ms = (time.perf_counter() - t_ren) * 1000.0
            lineup_path = out_dir / f"{summary_name}_lineup.png"
            lineup_path.write_bytes(lineup_png)
            summary_files["lineup"] = str(lineup_path)
        elif seed_lineup_items:
            t_ren = time.perf_counter()
            try:
                lineup_png = _render_lineup_png(
                    seed_lineup_items,
                    beside_png=beside_bytes,
                    view=lineup_view or "front",
                    style=style,
                    quality=quality,
                    look_json=look_json,
                )
            except ValueError as exc:
                total_ms = (time.perf_counter() - t_total) * 1000.0
                _write_error_report(
                    out_dir,
                    seeds[0] if seeds else 0,
                    {"code": "render_error", "message": str(exc)},
                    total_script_ms,
                    total_ms,
                    usage_sink,
                )
                return 1
            render_ms = (time.perf_counter() - t_ren) * 1000.0
            lineup_path = out_dir / f"{summary_name}_lineup.png"
            lineup_path.write_bytes(lineup_png)
            summary_files["lineup"] = str(lineup_path)

    total_ms = (time.perf_counter() - t_total) * 1000.0
    summary_report: dict[str, Any] = {
        "ok": all_ok,
        "clean": bool(all_ok and not all_errors and not all_warnings),
        "asset": summary_name,
        "seeds": list(seeds),
        "variants": variants,
        "flagged_seeds": flagged_seeds,
        "library": usage_sink,
        "errors": all_errors,
        "warnings": all_warnings,
        "files": summary_files,
        "timings_ms": {
            "script": _round4(total_script_ms),
            "mesh": _round4(total_mesh_ms),
            "bake": _round4(total_bake_ms),
            "render": _round4(render_ms),
            "render_tiles": {"lineup": _round4(render_ms)} if render_ms > 0.0 else {},
            "encode": 0.0,
            "export": _round4(total_export_ms),
            "total": _round4(total_ms),
        },
    }
    if selected_forms is not None:
        summary_report["forms"] = list(selected_forms)
    if seed_house_entry is not None:
        # Slice 38: the first seed's house style entry (each seed's drift warning is in `warnings`).
        summary_report["house_style"] = seed_house_entry
    report_path.write_text(json.dumps(_stamp(summary_report), indent=2) + "\n", encoding="utf-8")
    return 0 if all_ok else 1


def _run_worker(
    script_path: Path,
    seed: int,
    out_dir: Path,
    render: str,
    library_dir: str | None = None,
    entry_kind: str = "asset",
    part_name: str | None = None,
    requested_forms: list[str] | None = None,
    beside_path: str | None = None,
    beside_view: str = "front left",
    style: str | None = None,
    quality: str = "standard",
    lineup_view: str | None = None,
    look_json: str | None = None,
    only: str | None = None,
) -> int:
    t_total = time.perf_counter()
    out_dir.mkdir(parents=True, exist_ok=True)
    report_path = out_dir / "report.json"

    # A comma-separated --render ("film walk, film attack", "sheet, focus: knob"): all films are
    # drawn by one pass; every other mode gets its own extra pass after the main build. Forms
    # builds take one pass (a list of films, or one mode).
    extra_renders: list[str] = []
    only_form: str | None = None  # slice 39c: the form `only` builds on a script with FORMS
    if "," in render:
        try:
            groups = render_groups(normalize_render_mode(render))
        except ValueError as exc:
            _write_error_report(
                out_dir,
                seed,
                {"code": "render_error", "message": str(exc)},
                0.0,
                (time.perf_counter() - t_total) * 1000.0,
                [],
            )
            return 1
        render, extra_renders = groups[0], groups[1:]

    _apply_memory_limit()
    mw._set_script_dir(script_path.resolve().parent)
    mw._set_build_seed(seed)

    usage_sink: list[dict[str, str]] = []
    resolved_lib = resolve_library_dir(library_dir)
    active_lib = (
        Library(resolved_lib, usage_sink=usage_sink)
        if resolved_lib is not None and resolved_lib.is_dir()
        else None
    )
    mw._set_active_library(active_lib, usage_sink)
    if _NOTES is not None:
        _NOTES.begin(script_path, resolved_lib)

    t_script = time.perf_counter()
    far_result: Any = None
    has_far_fn = False
    try:
        try:
            spec = importlib.util.spec_from_file_location("_meshwright_user_script", script_path)
            if spec is None or spec.loader is None:
                raise ImportError(f"Could not load Python module from {script_path}")
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
        except MemoryError:
            now = time.perf_counter()
            _write_error_report(
                out_dir,
                seed,
                {
                    "code": "out_of_memory",
                    "message": "Script exceeded memory limit of 2 GiB.",
                },
                (now - t_script) * 1000.0,
                (now - t_total) * 1000.0,
                usage_sink,
            )
            return 1
        except Exception as exc:
            now = time.perf_counter()
            _write_error_report(
                out_dir,
                seed,
                _format_script_error(exc, script_path),
                (now - t_script) * 1000.0,
                (now - t_total) * 1000.0,
                usage_sink,
            )
            return 1

        if entry_kind == "part":
            make_fn = getattr(module, "make", None)
            if make_fn is None or not callable(make_fn):
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    {
                        "code": "no_make",
                        "message": f"Part script '{script_path}' does not define a callable make(...) function.",
                    },
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1

            try:
                mw._reset_pending_checks()
                raw_part = make_fn()
            except MemoryError:
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    {
                        "code": "out_of_memory",
                        "message": "Script exceeded memory limit of 2 GiB.",
                    },
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1
            except Exception as exc:
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    _format_script_error(exc, script_path),
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1

            if not isinstance(raw_part, (mw.Part, mw.Group)):
                now = time.perf_counter()
                got_type = type(raw_part).__name__
                _write_error_report(
                    out_dir,
                    seed,
                    {
                        "code": "bad_return",
                        "message": f"make() returned {got_type}, expected meshwright.Part or meshwright.Group.",
                        "got_type": got_type,
                    },
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1

            try:
                grounded = raw_part.place("bottom", at=mw.ORIGIN)
                result = mw.asset(part_name or script_path.stem, grounded)
            except Exception as exc:
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    _format_script_error(exc, script_path),
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1
        else:
            build_fn = getattr(module, "build", None)
            if build_fn is None or not callable(build_fn):
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    {
                        "code": "no_build",
                        "message": f"Script '{script_path}' does not define a callable build(seed) function.",
                    },
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1

            try:
                selected_forms = _resolve_module_forms(module, requested_forms)
            except ValueError as exc:
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    {"code": "invalid_forms", "message": str(exc)},
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1

            if selected_forms is not None and only is not None:
                # Slice 39c: `only` on a script with FORMS builds one form: the one `forms=` names, else
                # the first (testers wanted a close-up of a part, and were refused).
                if requested_forms is not None and len(selected_forms) != 1:
                    now = time.perf_counter()
                    _write_error_report(
                        out_dir,
                        seed,
                        {
                            "code": "invalid_only",
                            "message": "only: builds one asset, so name one form with it (forms=['"
                            + selected_forms[0]
                            + "']), or none for the first form",
                        },
                        (now - t_script) * 1000.0,
                        (now - t_total) * 1000.0,
                        usage_sink,
                    )
                    return 1
                only_form = selected_forms[0]
                selected_forms = None

            if selected_forms is not None and extra_renders:
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    {
                        "code": "render_error",
                        "message": (
                            "render: a forms build takes one render mode or a list of films "
                            f"('film walk, film attack'); got {', '.join([render, *extra_renders])!r}"
                        ),
                    },
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1

            if selected_forms is not None:
                return _run_worker_forms(
                    module=module,
                    build_fn=build_fn,
                    selected_forms=selected_forms,
                    script_path=script_path,
                    seed=seed,
                    out_dir=out_dir,
                    render=render,
                    usage_sink=usage_sink,
                    t_total=t_total,
                    t_script=t_script,
                    beside_path=beside_path,
                    beside_view=beside_view,
                    style=style,
                    quality=quality,
                    lineup_view=lineup_view,
                    look_json=look_json,
                )

            try:
                mw._reset_pending_checks()
                result = _call_with_optional_seed(build_fn, seed, form=only_form)
            except MemoryError:
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    {
                        "code": "out_of_memory",
                        "message": "Script exceeded memory limit of 2 GiB.",
                    },
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1
            except Exception as exc:
                now = time.perf_counter()
                _write_error_report(
                    out_dir,
                    seed,
                    _format_script_error(exc, script_path),
                    (now - t_script) * 1000.0,
                    (now - t_total) * 1000.0,
                    usage_sink,
                )
                return 1

            far_fn = getattr(module, "far", None)
            if far_fn is not None and callable(far_fn):
                has_far_fn = True
                try:
                    mw._reset_pending_checks()
                    far_result = _call_with_optional_seed(far_fn, seed, form=only_form)
                except MemoryError:
                    now = time.perf_counter()
                    _write_error_report(
                        out_dir,
                        seed,
                        {
                            "code": "out_of_memory",
                            "message": "Script exceeded memory limit of 2 GiB.",
                        },
                        (now - t_script) * 1000.0,
                        (now - t_total) * 1000.0,
                        usage_sink,
                    )
                    return 1
                except Exception as exc:
                    now = time.perf_counter()
                    _write_error_report(
                        out_dir,
                        seed,
                        _format_script_error(exc, script_path),
                        (now - t_script) * 1000.0,
                        (now - t_total) * 1000.0,
                        usage_sink,
                    )
                    return 1
    finally:
        if _NOTES is not None:
            _NOTES.end()
        mw._set_active_library(None, None)
        mw._set_build_seed(0)
        mw._set_script_dir(None)

    script_ms = (time.perf_counter() - t_script) * 1000.0

    if not isinstance(result, mw.Asset):
        total_ms = (time.perf_counter() - t_total) * 1000.0
        got_type = type(result).__name__
        _write_error_report(
            out_dir,
            seed,
            {
                "code": "bad_return",
                "message": f"build() returned {got_type}, expected meshwright.Asset.",
                "got_type": got_type,
            },
            script_ms,
            total_ms,
            usage_sink,
        )
        return 1

    if has_far_fn and not isinstance(far_result, mw.Asset):
        total_ms = (time.perf_counter() - t_total) * 1000.0
        got_type = type(far_result).__name__
        _write_error_report(
            out_dir,
            seed,
            {
                "code": "bad_return",
                "message": f"far() returned {got_type}, expected meshwright.Asset.",
                "got_type": got_type,
            },
            script_ms,
            total_ms,
            usage_sink,
        )
        return 1

    if only is not None:
        try:
            result = mw._core._asset_only(result, only)
        except ValueError as exc:
            _write_error_report(
                out_dir,
                seed,
                {"code": "invalid_only", "message": str(exc)},
                script_ms,
                (time.perf_counter() - t_total) * 1000.0,
                usage_sink,
            )
            return 1
        far_result = None

    located: list[dict[str, Any]] | None = None
    if _NOTES is not None and _NOTES.active:
        # Slice 30 (addition): locate notes' points; place marks so `focus: mark N` can frame them.
        t_loc = time.perf_counter()
        try:
            located = _NOTES.located(result, style, look_json)
            if not _NOTES.locate_only:
                _NOTES.prepare(result, style, look_json)
        except ValueError as exc:
            _write_error_report(
                out_dir,
                seed,
                {"code": "invalid_notes", "message": str(exc)},
                script_ms,
                (time.perf_counter() - t_total) * 1000.0,
                usage_sink,
            )
            return 1
        locate_ms = (time.perf_counter() - t_loc) * 1000.0
        if _NOTES.locate_only:
            loc_report: dict[str, Any] = {
                "ok": True,
                "asset": result.name,
                "seed": seed,
                "located": located,
                "library": usage_sink,
                "files": {"report": str(report_path)},
                "timings_ms": {
                    "script": _round4(script_ms),
                    "locate": _round4(locate_ms),
                    "total": _round4((time.perf_counter() - t_total) * 1000.0),
                },
            }
            report_path.write_text(json.dumps(_stamp(loc_report), indent=2) + "\n", encoding="utf-8")
            return 0

    beside_bytes: bytes | None = None
    if beside_path is not None:
        bp = Path(beside_path)
        if not bp.is_file():
            total_ms = (time.perf_counter() - t_total) * 1000.0
            _write_error_report(
                out_dir,
                seed,
                {
                    "code": "render_error",
                    "message": f"beside: reference image not found: {beside_path!r}",
                },
                script_ms,
                total_ms,
                usage_sink,
            )
            return 1
        beside_bytes = bp.read_bytes()

    try:
        artifacts = _build_asset_artifacts(
            result,
            render=render,
            far_asset=far_result,
            beside_png=beside_bytes,
            beside_view=beside_view,
            style=style,
            quality=quality,
            look_json=look_json,
        )
    except MemoryError:
        total_ms = (time.perf_counter() - t_total) * 1000.0
        _write_error_report(
            out_dir,
            seed,
            {
                "code": "out_of_memory",
                "message": "Build exceeded memory limit of 2 GiB.",
            },
            script_ms,
            total_ms,
            usage_sink,
        )
        return 1
    except ValueError as exc:
        total_ms = (time.perf_counter() - t_total) * 1000.0
        _write_error_report(
            out_dir,
            seed,
            {
                "code": "render_error",
                "message": str(exc),
            },
            script_ms,
            total_ms,
            usage_sink,
        )
        return 1

    check = _finish_check(json.loads(artifacts["check_json"]))
    ok: bool = artifacts["ok"]
    asset_name: str = check["asset"]

    files: dict[str, Any]
    if ok:
        glb_path = out_dir / f"{asset_name}.glb"
        glb_path.write_bytes(artifacts["glb"])
        files = {"glb": str(glb_path)}
        if artifacts.get("far_glb") is not None:
            far_glb_path = out_dir / f"{asset_name}_far.glb"
            far_glb_path.write_bytes(artifacts["far_glb"])
            files["far_glb"] = str(far_glb_path)
        lod_glbs = artifacts.get("lod_glbs") or {}
        if lod_glbs:
            lod_paths: dict[str, str] = {}
            for suffix, lbytes in lod_glbs.items():
                lod_path = out_dir / f"{asset_name}{suffix}.glb"
                lod_path.write_bytes(lbytes)
                lod_paths[suffix.lstrip("_")] = str(lod_path)
            files["lods"] = lod_paths
        if artifacts["png"] is not None:
            png_path = out_dir / f"{asset_name}.png"
            png_path.write_bytes(artifacts["png"])
            files["png"] = str(png_path)
        if artifacts["sheet_png"] is not None:
            sheet_path = out_dir / f"{asset_name}_sheet.png"
            sheet_path.write_bytes(artifacts["sheet_png"])
            files["sheet"] = str(sheet_path)
        filmstrips = artifacts.get("filmstrips") or {}
        if filmstrips:
            film_paths: dict[str, str] = {}
            for clip_name, png_bytes in filmstrips.items():
                film_path = out_dir / f"{asset_name}_{clip_name}_film.png"
                film_path.write_bytes(png_bytes)
                film_paths[clip_name] = str(film_path)
            files["films"] = film_paths
        if extra_renders:
            extra_ms = _run_extra_renders(
                result,
                asset_name,
                out_dir,
                render,
                extra_renders,
                files,
                far_result,
                beside_bytes,
                beside_view,
                style,
                quality,
                look_json=look_json,
            )
            if isinstance(extra_ms, str):
                total_ms = (time.perf_counter() - t_total) * 1000.0
                _write_error_report(
                    out_dir,
                    seed,
                    {"code": "render_error", "message": extra_ms},
                    script_ms,
                    total_ms,
                    usage_sink,
                )
                return 1
            artifacts["render_ms"] = artifacts["render_ms"] + sum(extra_ms.values())
            artifacts["render_tiles_ms"] = {
                **dict(artifacts.get("render_tiles_ms") or {}),
                **{f"pass {k}": v for k, v in extra_ms.items()},
            }
        elif files.get("png") and render not in ("sheet", "none") and not render.startswith("film "):
            # Slice 34 (addition): a single view (`--render "back right"`) also writes a file named by
            # what it shows, as each picture of a list does; `<asset>.png` stays as before.
            named = out_dir / f"{asset_name}_{render_file_slug(render)}.png"
            named.write_bytes(Path(files["png"]).read_bytes())
            files["views"] = {render: str(named)}
        files["report"] = str(report_path)
        if check.get("person") is not None and artifacts.get("glb") is not None:
            from meshwright import _core as _mw_core
            from meshwright._person import extract_glb_point_map

            pmap = extract_glb_point_map(bytes(artifacts["glb"]))
            if pmap is not None:
                pmeta = dict(check["person"])
                pmap["detail"] = pmeta.get("detail")
                pmap["cage_points"] = pmeta.get("cage_points")
                pmap["surface_points"] = pmeta.get("surface_points")
                pmap["body_point_count"] = pmeta.get("body_point_count")
                pmap["crotch_point_count"] = pmeta.get("crotch_point_count")
                if pmeta.get("smooth_cap_body_point_start") is not None:
                    pmap["smooth_cap_body_point_start"] = pmeta["smooth_cap_body_point_start"]
                anchors = list(_mw_core._asset_person_anchors(result))
                if anchors:
                    pmap["crotch_anchors"] = anchors
                moved = list(_mw_core._asset_person_moved_by_anatomy(result))
                if moved:
                    pmap["moved_by_anatomy"] = moved
                detail_s = pmeta.get("detail") or "medium"
                pmap["old_to_new"] = list(_mw_core._person_old_to_new_body_points(str(detail_s)))
                points_path = out_dir / f"{asset_name}.points.json"
                points_path.write_text(json.dumps(pmap, separators=(",", ":")), encoding="utf-8")
                files["points"] = str(points_path)
                check["person"] = {**pmeta, "glb_vertices": pmap["glb_vertices"]}
    else:
        files = {"report": str(report_path)}

    marks_report: list[dict[str, Any]] | None = None
    if ok and _NOTES is not None and _NOTES.marks_raw is not None:
        try:
            marks_report = _NOTES.draw(result, files, render, style, look_json)
        except ValueError as exc:
            marks_report = [{"error": str(exc)}]

    total_ms = (time.perf_counter() - t_total) * 1000.0
    render_tiles = {
        k: _round4(v) for k, v in (artifacts.get("render_tiles_ms") or {}).items()
    }
    report: dict[str, Any] = {
        "ok": ok,
        "clean": bool(ok and not check["errors"] and not check["warnings"]),
        "asset": asset_name,
        "seed": seed,
        "triangles": check["triangles"],
        "budget": check["budget"],
        "size_m": check["size_m"],
        "bounds_m": check["bounds_m"],
        "parts": check["parts"],
        "joints": check["joints"],
        "sockets": check["sockets"],
        "textures": check.get("textures", []),
        "texture_bytes": check.get("texture_bytes", 0),
        "clips": check.get("clips", []),
        "library": usage_sink,
        "errors": check["errors"],
        "warnings": check["warnings"],
        "files": files,
        "timings_ms": {
            "script": _round4(script_ms),
            "mesh": _round4(artifacts["mesh_ms"]),
            **(
                {"apparel_fit": _round4(float(artifacts["apparel_fit_ms"]))}
                if artifacts.get("apparel_fit_ms") is not None
                else {}
            ),
            "bake": _round4(artifacts.get("bake_ms", 0.0)),
            **(
                {
                    "bake_stages": {
                        k: _round4(v)
                        for k, v in (artifacts.get("bake_stages_ms") or {}).items()
                    }
                }
                if artifacts.get("bake_stages_ms")
                else {}
            ),
            "render": _round4(artifacts["render_ms"]),
            "render_tiles": render_tiles,
            "encode": _round4(artifacts.get("encode_ms", 0.0)),
            "export": _round4(artifacts["export_ms"]),
            "total": _round4(total_ms),
        },
    }
    if check.get("rig") is not None:
        report["rig"] = check["rig"]
    if check.get("notes"):
        report["notes"] = check["notes"]
    if check.get("cover_shells") is not None:
        report["cover_shells"] = check["cover_shells"]
    if check.get("person") is not None:
        report["person"] = check["person"]
    if check.get("apparel") is not None:
        report["apparel"] = check["apparel"]
    if check.get("tile") is not None:
        report["tile"] = check["tile"]
    if check.get("far") is not None:
        report["far"] = check["far"]
    if check.get("style") is not None:
        report["style"] = check["style"]
    if check.get("materials") is not None:
        report["materials"] = check["materials"]
    if check.get("masks") is not None:
        report["masks"] = check["masks"]
    if check.get("atlas") is not None:
        report["atlas"] = check["atlas"]
    if check.get("tiled") is not None:
        report["tiled"] = check["tiled"]
    if check.get("toon") is not None:
        report["toon"] = check["toon"]
    if check.get("outline_triangles") is not None:
        report["outline_triangles"] = check["outline_triangles"]
        _explain_triangles(report)
    if check.get("look") is not None:
        report["look"] = check["look"]
    if check.get("look_measured") is not None:
        report["look_measured"] = check["look_measured"]
    if check.get("omitted_parts") is not None and (
        check.get("omitted_parts") or check.get("style") == "toon"
    ):
        report["omitted_parts"] = check["omitted_parts"]
    if check.get("images"):
        report["images"] = check["images"]
    for _game_key in ("collision", "lod", "morphs", "lightmap_uv", "instancing", "models", "reference", "scatter", "shape", "budget_triangles", "look_set_aside"):
        if check.get(_game_key) is not None:
            report[_game_key] = check[_game_key]
    if check.get("expectations"):
        report["expectations"] = check["expectations"]
    if check.get("allowances"):
        report["allowances"] = check["allowances"]
    if check.get("cards"):
        # Slice 24: fur, hair and feather card parts (an addition to the worker's report).
        report["cards"] = check["cards"]
    if check.get("holes"):
        # Slice 29c: holes drilled with part.drill, with their declared sizes (an addition).
        report["holes"] = check["holes"]
    if ok and artifacts.get("glb") is not None:
        # Slice 23c: where the glb's bytes go, by mesh and by texture (an addition).
        report["bytes"] = glb_bytes(artifacts["glb"])
    if only is not None:
        # Slice 9c: a partial build for views (`--only`); its numbers speak of those parts alone.
        report["only"] = only
        if only_form is not None:
            # Slice 39c (addition): the form `only` built on a script declaring FORMS.
            report["only_form"] = only_form
    if located is not None:
        # Slice 30 (addition): the notes' points located on the parts (`--locate`).
        report["located"] = located
    if marks_report is not None:
        # Slice 30 (addition): where each mark landed and the views it is seen in (`--marks`).
        report["marks"] = marks_report
    # Slice 37 (addition): the house style's numbers and the drift warning.
    from meshwright._house_worker import add_to_report as _house_report

    _house_report(report, result, style, look_json)
    if ok:
        # Slice 29 (addition): the printable files, report["print"] and the print warnings.
        from meshwright import _print as _print_step

        t_print = time.perf_counter()
        print_err = _print_step.add_to_report(report, result, out_dir, _PRINT_CLI, _PRINT_RENDER, _PRINT_PREVIEW)
        if print_err is not None:
            _write_error_report(
                out_dir,
                seed,
                {"code": "invalid_print", "message": print_err},
                script_ms,
                (time.perf_counter() - t_total) * 1000.0,
                usage_sink,
            )
            return 1
        if "print" in report:
            report["timings_ms"]["print"] = _round4((time.perf_counter() - t_print) * 1000.0)
            report["timings_ms"]["total"] = _round4((time.perf_counter() - t_total) * 1000.0)
    report_path.write_text(json.dumps(_stamp(report), indent=2) + "\n", encoding="utf-8")
    return 0 if ok else 1


def _run_extra_renders(
    result: Any,
    asset_name: str,
    out_dir: Path,
    first_render: str,
    extra_renders: list[str],
    files: dict[str, Any],
    far_result: Any,
    beside_bytes: bytes | None,
    beside_view: str,
    style: str | None,
    quality: str,
    look_json: str | None = None,
) -> dict[str, float] | str:
    """Render the extra passes of a comma-separated --render after the main build.

    Adds (by addition to `files`): `"renders"`, a map from each mode of the list that draws one
    picture to its file (`<asset>_<mode>.png` for extra passes; the main pass keeps its own
    `<asset>.png` or `<asset>_sheet.png`), and every pass's filmstrips under `"films"`. Returns
    each pass's time in ms, or an error message.
    """
    renders: dict[str, str] = {}
    views: dict[str, str] = {}
    if first_render == "sheet" and files.get("sheet"):
        renders["sheet"] = files["sheet"]
    elif not first_render.startswith("film ") and files.get("png"):
        # Slice 35: the first picture of a list also gets a file named by what it shows
        # (`<asset>.png` keeps it as before, unless the list holds the sheet).
        named = out_dir / f"{asset_name}_{render_file_slug(first_render)}.png"
        named.write_bytes(Path(files["png"]).read_bytes())
        views[first_render] = str(named)
        renders[first_render] = str(named) if "sheet" in extra_renders else files["png"]
    timings: dict[str, float] = {}
    for mode in extra_renders:
        t0 = time.perf_counter()
        try:
            extra = _build_asset_artifacts(
                result,
                render=mode,
                far_asset=far_result,
                beside_png=beside_bytes,
                beside_view=beside_view,
                style=style,
                quality=quality,
                look_json=look_json,
            )
        except ValueError as exc:
            return str(exc)
        if extra.get("sheet_png") is not None:
            if files.get("sheet") is None:
                path = out_dir / f"{asset_name}_sheet.png"
                path.write_bytes(extra["sheet_png"])
                files["sheet"] = str(path)
            renders[mode] = files["sheet"]
        if extra.get("png") is not None and mode != "sheet":
            path = out_dir / f"{asset_name}_{render_file_slug(mode)}.png"
            path.write_bytes(extra["png"])
            renders[mode] = str(path)
            views[mode] = str(path)
        if extra.get("png") is not None and mode == "sheet" and first_render != "sheet":
            # Slice 35: `<asset>.png` is the sheet's picture whenever the list asks for the sheet.
            png_path = out_dir / f"{asset_name}.png"
            png_path.write_bytes(extra["png"])
            files["png"] = str(png_path)
        films = extra.get("filmstrips") or {}
        if films:
            film_paths = dict(files.get("films") or {})
            for clip_name, png_bytes in films.items():
                film_path = out_dir / f"{asset_name}_{clip_name}_film.png"
                film_path.write_bytes(png_bytes)
                film_paths[clip_name] = str(film_path)
            files["films"] = film_paths
        timings[mode] = (time.perf_counter() - t0) * 1000.0
    if renders:
        files["renders"] = renders
    if views:
        # Slice 35 (addition): every picture of the list but the sheet, in a file named by what
        # it shows (`<asset>_focus_microwave_from_back.png`).
        files["views"] = views
    return timings


def _run_worker_forms(
    *,
    module: Any,
    build_fn: Any,
    selected_forms: list[str],
    script_path: Path,
    seed: int,
    out_dir: Path,
    render: str,
    usage_sink: list[dict[str, str]],
    t_total: float,
    t_script: float,
    beside_path: str | None = None,
    beside_view: str = "front left",
    style: str | None = None,
    quality: str = "standard",
    lineup_view: str | None = None,
    look_json: str | None = None,
) -> int:
    """Build every selected form for a script declaring `FORMS`, writing `<name>_<form>.glb`
    (with `<name>.glb` equal to the first form), per-form report entries, and a forms lineup."""
    report_path = out_dir / "report.json"
    beside_bytes: bytes | None = None
    if beside_path is not None and render != "none":
        bp = Path(beside_path)
        if not bp.is_file():
            now = time.perf_counter()
            _write_error_report(
                out_dir,
                seed,
                {
                    "code": "render_error",
                    "message": f"beside: reference image not found: {beside_path!r}",
                },
                (now - t_script) * 1000.0,
                (now - t_total) * 1000.0,
                usage_sink,
            )
            return 1
        beside_bytes = bp.read_bytes()
    far_fn = getattr(module, "far", None)
    if far_fn is not None and not callable(far_fn):
        far_fn = None

    form_entries: list[dict[str, Any]] = []
    house_entry: dict[str, Any] | None = None
    all_errors: list[dict[str, Any]] = []
    all_warnings: list[dict[str, Any]] = []
    glbs_map: dict[str, str] = {}
    far_glbs_map: dict[str, str] = {}
    reports_map: dict[str, str] = {}
    lineup_items: list[tuple[str, mw.Asset]] = []

    first_asset_name: str | None = None
    first_asset_obj: mw.Asset | None = None
    first_check: dict[str, Any] | None = None
    first_artifacts: dict[str, Any] | None = None

    total_script_ms = (time.perf_counter() - t_script) * 1000.0
    total_mesh_ms = 0.0
    total_bake_ms = 0.0
    total_render_ms = 0.0
    total_encode_ms = 0.0
    total_export_ms = 0.0
    render_tiles: dict[str, float] = {}

    for idx, form_name in enumerate(selected_forms):
        mw._set_build_seed(seed)
        tf0 = time.perf_counter()
        form_err: dict[str, Any] | None = None
        asset_obj: Any = None
        far_obj: Any = None
        try:
            mw._reset_pending_checks()
            asset_obj = _call_with_optional_seed(build_fn, seed, form=form_name)
            if not isinstance(asset_obj, mw.Asset):
                got_type = type(asset_obj).__name__
                form_err = {
                    "code": "bad_return",
                    "message": f"build(seed={seed}, form={form_name!r}) returned {got_type}, expected meshwright.Asset.",
                    "got_type": got_type,
                }
            elif far_fn is not None:
                mw._reset_pending_checks()
                far_obj = _call_with_optional_seed(far_fn, seed, form=form_name)
                if not isinstance(far_obj, mw.Asset):
                    got_type = type(far_obj).__name__
                    form_err = {
                        "code": "bad_return",
                        "message": f"far(seed={seed}, form={form_name!r}) returned {got_type}, expected meshwright.Asset.",
                        "got_type": got_type,
                    }
        except MemoryError:
            form_err = {
                "code": "out_of_memory",
                "message": f"Script exceeded memory limit of 2 GiB on form {form_name!r}.",
            }
        except Exception as exc:
            form_err = _format_script_error(exc, script_path)

        f_script_ms = (time.perf_counter() - tf0) * 1000.0
        total_script_ms += f_script_ms

        if form_err is not None:
            stem = first_asset_name or script_path.stem
            f_rep_path = out_dir / f"{stem}_{form_name}_report.json"
            f_rep = {
                "ok": False,
                "clean": False,
                "asset": first_asset_name,
                "seed": seed,
                "form": form_name,
                "triangles": 0,
                "budget": None,
                "size_m": None,
                "bounds_m": None,
                "parts": [],
                "joints": [],
                "sockets": [],
                "textures": [],
                "texture_bytes": 0,
                "library": list(usage_sink),
                "errors": [form_err],
                "warnings": [],
                "files": {"report": str(f_rep_path)},
            }
            f_rep_path.write_text(json.dumps(_stamp(f_rep), indent=2) + "\n", encoding="utf-8")
            reports_map[form_name] = str(f_rep_path)
            form_entries.append(
                {
                    "form": form_name,
                    "ok": False,
                    "clean": False,
                    "triangles": 0,
                    "budget": None,
                    "size_m": None,
                    "errors": [form_err],
                    "warnings": [],
                    "files": {"report": str(f_rep_path)},
                }
            )
            all_errors.append({**form_err, "form": form_name})
            continue

        form_render = render if idx == 0 else "none"
        try:
            artifacts = _build_asset_artifacts(
                asset_obj,
                render=form_render,
                far_asset=far_obj,
                beside_png=beside_bytes if idx == 0 else None,
                beside_view=beside_view,
                style=style,
                quality=quality,
                look_json=look_json,
            )
        except ValueError as exc:
            form_err = {"code": "render_error", "message": str(exc)}
            all_errors.append({**form_err, "form": form_name})
            form_entries.append(
                {
                    "form": form_name,
                    "ok": False,
                    "clean": False,
                    "triangles": 0,
                    "budget": None,
                    "size_m": None,
                    "errors": [form_err],
                    "warnings": [],
                    "files": {},
                }
            )
            continue

        check = _finish_check(json.loads(artifacts["check_json"]))
        f_ok: bool = artifacts["ok"]
        asset_name: str = check["asset"]
        if first_asset_name is None:
            first_asset_name = asset_name
        if idx == 0:
            first_asset_obj = asset_obj
            first_check = check
            first_artifacts = artifacts

        total_mesh_ms += artifacts["mesh_ms"]
        total_bake_ms += artifacts.get("bake_ms", 0.0)
        total_render_ms += artifacts["render_ms"]
        total_encode_ms += artifacts.get("encode_ms", 0.0)
        total_export_ms += artifacts["export_ms"]
        if idx == 0:
            render_tiles = {
                k: _round4(v) for k, v in (artifacts.get("render_tiles_ms") or {}).items()
            }

        f_rep_path = out_dir / f"{asset_name}_{form_name}_report.json"
        f_files: dict[str, str] = {"report": str(f_rep_path)}
        if f_ok:
            glb_path = out_dir / f"{asset_name}_{form_name}.glb"
            glb_path.write_bytes(artifacts["glb"])
            f_files["glb"] = str(glb_path)
            glbs_map[form_name] = str(glb_path)
            if artifacts.get("far_glb") is not None:
                far_glb_path = out_dir / f"{asset_name}_{form_name}_far.glb"
                far_glb_path.write_bytes(artifacts["far_glb"])
                f_files["far_glb"] = str(far_glb_path)
                far_glbs_map[form_name] = str(far_glb_path)
            lod_glbs = artifacts.get("lod_glbs") or {}
            if lod_glbs:
                lod_paths: dict[str, str] = {}
                for suffix, lbytes in lod_glbs.items():
                    lod_path = out_dir / f"{asset_name}_{form_name}{suffix}.glb"
                    lod_path.write_bytes(lbytes)
                    lod_paths[suffix.lstrip("_")] = str(lod_path)
                f_files["lods"] = lod_paths
            lineup_items.append((form_name, asset_obj))
        reports_map[form_name] = str(f_rep_path)

        f_rep = {
            "ok": f_ok,
            "clean": bool(f_ok and not check["errors"] and not check["warnings"]),
            "asset": asset_name,
            "seed": seed,
            "form": form_name,
            "triangles": check["triangles"],
            "budget": check["budget"],
            "size_m": check["size_m"],
            "bounds_m": check["bounds_m"],
            "parts": check["parts"],
            "joints": check["joints"],
            "sockets": check["sockets"],
            "textures": check.get("textures", []),
            "texture_bytes": check.get("texture_bytes", 0),
            "clips": check.get("clips", []),
            "library": list(usage_sink),
            "errors": check["errors"],
            "warnings": check["warnings"],
            "files": f_files,
            "timings_ms": {
                "script": _round4(f_script_ms),
                "mesh": _round4(artifacts["mesh_ms"]),
                **(
                    {"apparel_fit": _round4(float(artifacts["apparel_fit_ms"]))}
                    if artifacts.get("apparel_fit_ms") is not None
                    else {}
                ),
                "bake": _round4(artifacts.get("bake_ms", 0.0)),
                **(
                    {
                        "bake_stages": {
                            k: _round4(v)
                            for k, v in (artifacts.get("bake_stages_ms") or {}).items()
                        }
                    }
                    if artifacts.get("bake_stages_ms")
                    else {}
                ),
                "render": _round4(artifacts["render_ms"]),
                "encode": _round4(artifacts.get("encode_ms", 0.0)),
                "export": _round4(artifacts["export_ms"]),
                "total": _round4(
                    f_script_ms
                    + artifacts["mesh_ms"]
                    + artifacts.get("bake_ms", 0.0)
                    + artifacts["render_ms"]
                    + artifacts["export_ms"]
                ),
            },
        }
        if check.get("rig") is not None:
            f_rep["rig"] = check["rig"]
        if check.get("notes"):
            f_rep["notes"] = check["notes"]
        if check.get("cover_shells") is not None:
            f_rep["cover_shells"] = check["cover_shells"]
        if check.get("person") is not None:
            f_rep["person"] = check["person"]
        if check.get("apparel") is not None:
            f_rep["apparel"] = check["apparel"]
        if check.get("tile") is not None:
            f_rep["tile"] = check["tile"]
        if check.get("far") is not None:
            f_rep["far"] = check["far"]
        if check.get("style") is not None:
            f_rep["style"] = check["style"]
        if check.get("materials") is not None:
            f_rep["materials"] = check["materials"]
        if check.get("masks") is not None:
            f_rep["masks"] = check["masks"]
        if check.get("toon") is not None:
            f_rep["toon"] = check["toon"]
        if check.get("omitted_parts"):
            f_rep["omitted_parts"] = check["omitted_parts"]
        if check.get("images"):
            f_rep["images"] = check["images"]
        for _game_key in ("collision", "lod", "morphs", "lightmap_uv", "instancing", "models", "reference", "scatter", "shape", "budget_triangles", "look_set_aside"):
            if check.get(_game_key) is not None:
                f_rep[_game_key] = check[_game_key]
        if check.get("expectations"):
            f_rep["expectations"] = check["expectations"]
        if check.get("allowances"):
            f_rep["allowances"] = check["allowances"]
        if check.get("holes"):
            f_rep["holes"] = check["holes"]
        # Slice 38: the house style's entry and drift warning, as a single build gets them.
        _house_for_variant(f_rep, asset_obj, check, style, look_json)
        if house_entry is None and f_rep.get("house_style") is not None:
            house_entry = f_rep["house_style"]
        f_rep_path.write_text(json.dumps(_stamp(f_rep), indent=2) + "\n", encoding="utf-8")

        entry: dict[str, Any] = {
            "form": form_name,
            "ok": f_ok,
            "clean": bool(f_ok and not check["errors"] and not check["warnings"]),
            "triangles": check["triangles"],
            "budget": check["budget"],
            "size_m": check["size_m"],
            "bounds_m": check["bounds_m"],
            "textures": check.get("textures", []),
            "texture_bytes": check.get("texture_bytes", 0),
            "errors": check["errors"],
            "warnings": check["warnings"],
            "files": f_files,
        }
        if check.get("rig") is not None:
            entry["rig"] = check["rig"]
        if check.get("cover_shells") is not None:
            entry["cover_shells"] = check["cover_shells"]
        if check.get("person") is not None:
            entry["person"] = check["person"]
        if check.get("apparel") is not None:
            entry["apparel"] = check["apparel"]
        if check.get("clips"):
            entry["clips"] = check["clips"]
        if check.get("far") is not None:
            entry["far"] = check["far"]
        form_entries.append(entry)

        for err in check["errors"]:
            all_errors.append({**err, "form": form_name})
        for warn in check["warnings"]:
            all_warnings.append({**warn, "form": form_name})

    all_ok = all(e["ok"] for e in form_entries) and len(form_entries) == len(selected_forms)
    summary_name = first_asset_name or script_path.stem
    files: dict[str, Any] = {
        "report": str(report_path),
        "glbs": glbs_map,
        "reports": reports_map,
    }
    if far_glbs_map:
        files["far_glbs"] = far_glbs_map

    # `<name>.glb` stays the first form (and primary png/sheet belong to the first form).
    if first_artifacts is not None and first_artifacts["ok"]:
        primary_glb = out_dir / f"{summary_name}.glb"
        primary_glb.write_bytes(first_artifacts["glb"])
        files["glb"] = str(primary_glb)
        if first_artifacts.get("far_glb") is not None:
            primary_far = out_dir / f"{summary_name}_far.glb"
            primary_far.write_bytes(first_artifacts["far_glb"])
            files["far_glb"] = str(primary_far)
        first_lods = first_artifacts.get("lod_glbs") or {}
        if first_lods:
            lod_paths = {}
            for suffix, lbytes in first_lods.items():
                lod_path = out_dir / f"{summary_name}{suffix}.glb"
                lod_path.write_bytes(lbytes)
                lod_paths[suffix.lstrip("_")] = str(lod_path)
            files["lods"] = lod_paths
        if first_artifacts.get("png") is not None:
            png_path = out_dir / f"{summary_name}.png"
            png_path.write_bytes(first_artifacts["png"])
            files["png"] = str(png_path)
        if first_artifacts.get("sheet_png") is not None:
            sheet_path = out_dir / f"{summary_name}_sheet.png"
            sheet_path.write_bytes(first_artifacts["sheet_png"])
            files["sheet"] = str(sheet_path)
        filmstrips = first_artifacts.get("filmstrips") or {}
        if filmstrips:
            films_map: dict[str, str] = {}
            for cname, fbytes in filmstrips.items():
                film_path = out_dir / f"{summary_name}_{cname}_film.png"
                film_path.write_bytes(fbytes)
                films_map[cname] = str(film_path)
            files["films"] = films_map

    # Render forms lineup (when tiled, middle copy is each form flanked by the first form).
    if render != "none" and lineup_items:
        t_lu = time.perf_counter()
        tiled_flank = None
        if (
            first_check is not None
            and first_check.get("tile") is not None
            and first_asset_obj is not None
        ):
            tiled_flank = (first_asset_obj, float(first_check["tile"]))
        lineup_png = _render_labeled_lineup_png(
            lineup_items,
            tiled_flank,
            beside_png=beside_bytes,
            view=lineup_view,
            style=style,
            quality=quality,
            build_seed=seed,
            look_json=look_json,
        )
        lu_ms = (time.perf_counter() - t_lu) * 1000.0
        total_render_ms += lu_ms
        render_tiles["lineup"] = _round4(lu_ms)
        lineup_path = out_dir / f"{summary_name}_lineup.png"
        lineup_path.write_bytes(lineup_png)
        files["lineup"] = str(lineup_path)

    total_ms = (time.perf_counter() - t_total) * 1000.0
    fc = first_check or {}
    report: dict[str, Any] = {
        "ok": all_ok,
        "clean": bool(all_ok and not all_errors and not all_warnings),
        "asset": summary_name,
        "seed": seed,
        "triangles": fc.get("triangles", 0),
        "budget": fc.get("budget"),
        "size_m": fc.get("size_m"),
        "bounds_m": fc.get("bounds_m"),
        "parts": fc.get("parts", []),
        "joints": fc.get("joints", []),
        "sockets": fc.get("sockets", []),
        "textures": fc.get("textures", []),
        "texture_bytes": fc.get("texture_bytes", 0),
        "forms": form_entries,
        "library": list(usage_sink),
        "errors": all_errors,
        "warnings": all_warnings,
        "files": files,
        "timings_ms": {
            "script": _round4(total_script_ms),
            "mesh": _round4(total_mesh_ms),
            "bake": _round4(total_bake_ms),
            "render": _round4(total_render_ms),
            "render_tiles": render_tiles,
            "encode": _round4(total_encode_ms),
            "export": _round4(total_export_ms),
            "total": _round4(total_ms),
        },
    }
    if fc.get("rig") is not None:
        report["rig"] = fc["rig"]
    if fc.get("cover_shells") is not None:
        report["cover_shells"] = fc["cover_shells"]
    if fc.get("person") is not None:
        report["person"] = fc["person"]
    if fc.get("apparel") is not None:
        report["apparel"] = fc["apparel"]
    if fc.get("tile") is not None:
        report["tile"] = fc["tile"]
    if fc.get("far") is not None:
        report["far"] = fc["far"]
    if fc.get("style") is not None:
        report["style"] = fc["style"]
    if fc.get("materials") is not None:
        report["materials"] = fc["materials"]
    if fc.get("masks") is not None:
        report["masks"] = fc["masks"]
    if fc.get("atlas") is not None:
        report["atlas"] = fc["atlas"]
    if fc.get("tiled") is not None:
        report["tiled"] = fc["tiled"]
    if fc.get("toon") is not None:
        report["toon"] = fc["toon"]
    if fc.get("outline_triangles") is not None:
        report["outline_triangles"] = fc["outline_triangles"]
        _explain_triangles(report)
    if fc.get("look") is not None:
        report["look"] = fc["look"]
    if fc.get("look_measured") is not None:
        report["look_measured"] = fc["look_measured"]
    if fc.get("omitted_parts"):
        report["omitted_parts"] = fc["omitted_parts"]
    for _game_key in ("collision", "lod", "morphs", "lightmap_uv", "instancing", "models", "reference", "scatter", "shape", "budget_triangles", "look_set_aside"):
        if fc.get(_game_key) is not None:
            report[_game_key] = fc[_game_key]
    if house_entry is not None:
        # Slice 38: the first form's house style entry (its drift warnings are in `warnings`).
        report["house_style"] = house_entry
    report_path.write_text(json.dumps(_stamp(report), indent=2) + "\n", encoding="utf-8")
    return 0 if all_ok else 1


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m meshwright._worker")
    parser.add_argument("--script", default=None)
    parser.add_argument("--look-lab", default=None)
    parser.add_argument("--list-looks", action="store_true", default=False)
    parser.add_argument("--query", default=None)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--seeds", default=None)
    parser.add_argument("--forms", default=None)
    parser.add_argument("--out", required=True)
    parser.add_argument("--render", default="sheet")
    parser.add_argument("--library", default=None)
    parser.add_argument("--looks-dir", default=None)
    parser.add_argument("--entry-kind", choices=("asset", "part"), default="asset")
    parser.add_argument("--part-name", default=None)
    parser.add_argument("--beside", default=None)
    parser.add_argument("--beside-view", default="front left")
    parser.add_argument("--style", default=None)
    parser.add_argument("--look", default=None)
    parser.add_argument("--quality", default="standard")
    parser.add_argument("--lineup-view", default=None)
    # Slice 28 (addition): pack every written glb for the web after the build.
    parser.add_argument("--pack", choices=("none", "web"), default="none")
    # Slice 9c (addition): build and render only the named parts and groups.
    parser.add_argument("--only", default=None)
    # Slice 30 (additions): notes on a model. Locate points (a JSON file or text) into
    # report["located"]; draw numbered marks on the pictures (report["marks"]); with
    # --locate-only, run the script and locate without building, baking or rendering.
    parser.add_argument("--locate", default=None)
    parser.add_argument("--marks", default=None)
    parser.add_argument("--locate-only", action="store_true", default=False)
    # Slice 37 (additions): the house style for a build (a library entry, a file, or none), and
    # the interview's steps (looks, tune, palette, save) and the critic's check.
    parser.add_argument("--house-style", default=None)
    parser.add_argument("--house-style-step", choices=("looks", "tune", "palette", "save", "check"), default=None)
    parser.add_argument("--house-style-spec", default=None)
    # Slice 29 (additions): print files beside the glb (`--print 3mf,stl`), the other print
    # options as a JSON object (`--print-options '{"height_mm": 32}'`), and `--render print`.
    parser.add_argument("--print", dest="print_formats", default=None)
    parser.add_argument("--print-options", default=None)
    # Slice 31 (addition): the copy-back block for a chat app: report["for_chat"] and for_chat.txt.
    parser.add_argument("--for-chat", action="store_true", default=False)
    args = parser.parse_args(argv)
    global _PRINT_CLI, _PRINT_RENDER
    if args.print_formats is not None or args.print_options is not None:
        from meshwright._print import parse_cli_options

        try:
            _PRINT_CLI = parse_cli_options(args.print_formats, args.print_options)
        except (ValueError, OSError) as exc:
            out = Path(args.out)
            out.mkdir(parents=True, exist_ok=True)
            _write_error_report(out, args.seed, {"code": "invalid_print", "message": str(exc)}, 0.0, 0.0)
            if args.for_chat:
                from meshwright._chat import apply_for_chat

                apply_for_chat(out, args.script)
            return 1
    _render_items = [tok.strip() for tok in str(args.render).split(",")]
    # Slice 29b (addition): `--render "print preview"`, the print as the customer gets it.
    global _PRINT_PREVIEW
    if any(" ".join(tok.lower().split()) == "print preview" for tok in _render_items):
        _PRINT_PREVIEW = True
        _render_items = [tok for tok in _render_items if " ".join(tok.lower().split()) != "print preview"]
        args.render = ", ".join(_render_items) if _render_items else "none"
    if "print" in _render_items:
        _PRINT_RENDER = True
        _render_items = [tok for tok in _render_items if tok and tok != "print"]
        args.render = ", ".join(_render_items) if _render_items else "none"
    if args.house_style_step is not None:
        from meshwright._house_worker import run_step_cli

        return run_step_cli(args.house_style_step, args.house_style_spec, args.out, args.library)
    if args.looks_dir is not None:
        mw._set_looks_dir(args.looks_dir)
    if args.list_looks:
        from meshwright._looks import list_looks

        res = list_looks(
            query=args.query,
            looks_dir=args.looks_dir,
            out_dir=Path(args.out),
        )
        out_dir = Path(args.out)
        out_dir.mkdir(parents=True, exist_ok=True)
        (out_dir / "looks.json").write_text(json.dumps(res, indent=2) + "\n", encoding="utf-8")
        sys.stdout.write(json.dumps(res, indent=2) + "\n")
        return 0
    if args.look_lab is not None:
        from meshwright._looks import run_look_lab

        raw_spec = args.look_lab.strip()
        spec_path = Path(raw_spec)
        spec = json.loads(spec_path.read_text(encoding="utf-8")) if spec_path.is_file() else json.loads(raw_spec)
        run_look_lab(
            looks=spec.get("looks"),
            base=spec.get("base"),
            sweep=spec.get("sweep"),
            materials=spec.get("materials"),
            subject=spec.get("subject"),
            out_dir=Path(args.out),
            looks_dir=args.looks_dir,
            seed=int(spec.get("seed", args.seed)),
        )
        return 0
    if args.script is None:
        parser.error("--script is required unless --look-lab or --list-looks is given")
    from meshwright import _house_worker

    try:
        _house_worker.begin(args.house_style, args.script, args.library)
    except ValueError as exc:
        out = Path(args.out)
        out.mkdir(parents=True, exist_ok=True)
        _write_error_report(out, args.seed, {"code": "invalid_house_style", "message": str(exc)}, 0.0, 0.0)
        if args.for_chat:
            from meshwright._chat import apply_for_chat

            apply_for_chat(out, args.script)
        return 1
    try:
        code = _main_build(args)
    finally:
        _house_worker.end()
    if args.pack != "none":
        from meshwright._pack import apply_pack

        apply_pack(Path(args.out), args.pack)
    if args.for_chat:
        from meshwright._chat import apply_for_chat

        apply_for_chat(Path(args.out), args.script)
    return code


def _main_build(args: argparse.Namespace) -> int:
    global _NOTES
    if args.locate is not None or args.marks is not None:
        try:
            _NOTES = WorkerNotes(args.locate, args.marks, args.locate_only)
        except (ValueError, OSError) as exc:
            out = Path(args.out)
            out.mkdir(parents=True, exist_ok=True)
            _write_error_report(out, args.seed, {"code": "invalid_notes", "message": f"locate/marks: {exc}"}, 0.0, 0.0)
            return 1
    resolved_look_json: str | None = None
    if args.look is not None:
        # Slice 27c: a name the catalogue does not know may be one of the script's own LOOKS.
        from meshwright._script_looks import resolve_look_for_script

        try:
            resolved_look_json = resolve_look_for_script(args.look, args.script, looks_dir=args.looks_dir)
        except ValueError as exc:
            out = Path(args.out)
            out.mkdir(parents=True, exist_ok=True)
            _write_error_report(out, args.seed, {"code": "render_error", "message": str(exc)}, 0.0, 0.0)
            return 1
    form_list = (
        [tok.strip() for tok in args.forms.split(",") if tok.strip()]
        if args.forms is not None
        else None
    )
    if args.seeds is not None:
        seed_list = [int(tok.strip()) for tok in args.seeds.split(",") if tok.strip()]
        return _run_worker_multi_seeds(
            Path(args.script),
            seed_list,
            Path(args.out),
            args.render,
            library_dir=args.library,
            requested_forms=form_list,
            beside_path=args.beside,
            style=args.style,
            quality=args.quality,
            lineup_view=args.lineup_view,
            look_json=resolved_look_json,
        )
    return _run_worker(
        Path(args.script),
        args.seed,
        Path(args.out),
        args.render,
        library_dir=args.library,
        entry_kind=args.entry_kind,
        part_name=args.part_name,
        requested_forms=form_list,
        beside_path=args.beside,
        beside_view=args.beside_view,
        style=args.style,
        quality=args.quality,
        lineup_view=args.lineup_view,
        look_json=resolved_look_json,
        only=args.only,
    )


if __name__ == "__main__":
    sys.exit(main())
