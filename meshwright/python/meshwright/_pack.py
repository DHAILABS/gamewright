"""Slice 28: `--pack web` (worker, command line) and `pack="web"` (MCP build tool).

Runs after a build, on every glb the report lists: `KHR_mesh_quantization` for normals, UVs,
colours, joints and weights; tangents only where a material has a normal map; PNG normal maps as
JPEG. Positions stay 32-bit floats. The report gains a `"pack"` entry with the sizes before and
after (an addition to `report.json`; nothing else changes).
"""

from __future__ import annotations

import json
import time
from pathlib import Path
from typing import Any

from meshwright import _core

PACK_MODES = ("none", "web")
WEB_JPEG_QUALITY = 88


def normalize_pack(pack: str | None) -> str | None:
    """`None`/`"none"` -> None; `"web"` -> `"web"`; anything else raises ValueError."""
    if pack is None:
        return None
    norm = str(pack).strip().lower()
    if norm in ("", "none", "off"):
        return None
    if norm == "web":
        return "web"
    raise ValueError(f"pack: unknown mode {pack!r}; valid modes are 'none' and 'web'")


def _glb_paths(files: Any, out: list[str]) -> None:
    if isinstance(files, str):
        if files.endswith(".glb") and files not in out:
            out.append(files)
    elif isinstance(files, dict):
        for v in files.values():
            _glb_paths(v, out)
    elif isinstance(files, list):
        for v in files:
            _glb_paths(v, out)


def pack_file(path: Path, mode: str = "web", jpeg_quality: int = WEB_JPEG_QUALITY) -> dict[str, Any]:
    """Pack one glb in place; returns the stats dict from the engine."""
    data = path.read_bytes()
    packed, stats = _core._pack_glb(data, mode, jpeg_quality)
    path.write_bytes(packed)
    return dict(stats)


def apply_pack(out_dir: Path, mode: str | None, jpeg_quality: int = WEB_JPEG_QUALITY) -> None:
    """Pack every glb named in `out_dir/report.json` and record `report["pack"]`."""
    if mode is None:
        return
    report_path = out_dir / "report.json"
    if not report_path.is_file():
        return
    try:
        report = json.loads(report_path.read_text())
    except (OSError, ValueError):
        return
    t0 = time.perf_counter()
    paths: list[str] = []
    _glb_paths(report.get("files"), paths)
    per_file: dict[str, dict[str, int]] = {}
    entry: dict[str, Any] = {"mode": mode, "jpeg_quality": jpeg_quality, "positions": "float32"}
    for p in paths:
        path = Path(p)
        if not path.is_file():
            continue
        try:
            stats = pack_file(path, mode, jpeg_quality)
        except (OSError, ValueError) as exc:
            entry.setdefault("errors", []).append(f"{path.name}: {exc}")
            continue
        per_file[path.name] = {
            "bytes_before": int(stats["bytes_before"]),
            "bytes_after": int(stats["bytes_after"]),
            "vertices": int(stats["vertices"]),
        }
    main_glb = (report.get("files") or {}).get("glb")
    main_name = Path(main_glb).name if isinstance(main_glb, str) else None
    if main_name in per_file:
        entry["bytes_before"] = per_file[main_name]["bytes_before"]
        entry["bytes_after"] = per_file[main_name]["bytes_after"]
        entry["vertices"] = per_file[main_name]["vertices"]
    entry["files"] = per_file
    entry["ms"] = round((time.perf_counter() - t0) * 1000.0, 2)
    report["pack"] = entry
    report_path.write_text(json.dumps(report, indent=2) + "\n")
