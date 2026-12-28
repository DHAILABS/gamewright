"""Slice 25: importing existing models (glb, OBJ) as parts and as references to fit.

Models reach a script only through `meshwright model import` / MCP `import_model`, which copy the
file into `models/` beside the script with `<name>.json` and a check image. `mw.mesh(...)` and
`mw.reference(...)` read only from there (or from a library entry's own folder); nothing is ever
fetched from the network.
"""

from __future__ import annotations

import base64
import binascii
import json
import os
import re
from pathlib import Path
from typing import Any, Mapping, Sequence

from meshwright._core import (
    Asset,
    Material,
    Part,
    Reference,
    _apply_reference,
    _build_asset_artifacts as _core_build_asset_artifacts,
    _mesh_from_bytes,
    _model_analyze,
    _model_info,
    _reference_from_bytes,
)

_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]*$")
MODEL_EXTS = (".glb", ".obj")
MODEL_MAX_BYTES = 64 * 1024 * 1024
MESH_SCALE_TOO_BIG_M = 50.0
MESH_SCALE_TOO_SMALL_M = 0.02
MESH_HEAVY_DEFAULT_TRIANGLES = 10_000
VALID_ORIGINS = ("center", "model")
VALID_PLACES = ("ground", "center", "model")


class ModelMissingError(FileNotFoundError):
    """Raised when `mw.mesh(name)` / `mw.reference(name)` cannot find the model beside the script."""

    def __init__(self, model_ref: str, models_dir: Path, detail: str = "") -> None:
        self.model_ref = model_ref
        self.models_dir = models_dir
        stem = Path(model_ref).stem or model_ref
        msg = (
            f"model {model_ref!r} not found in {str(models_dir)!r}{detail}; "
            f"import it with: meshwright model import PATH --name {stem} --source \"...\""
        )
        super().__init__(msg)


# ---------------------------------------------------------------------------
# Per-build state: models used and the active reference (read by the worker).
# ---------------------------------------------------------------------------

_MODEL_USAGE: list[dict[str, Any]] = []
_REFERENCE: dict[str, Any] | None = None


def reset_build_state() -> None:
    """Forget the models used and the reference (called when a new script starts)."""
    global _REFERENCE
    _MODEL_USAGE.clear()
    _REFERENCE = None


def models_used() -> list[dict[str, Any]]:
    return [dict(m) for m in _MODEL_USAGE]


def active_reference() -> dict[str, Any] | None:
    return None if _REFERENCE is None else dict(_REFERENCE)


def _record_usage(entry: dict[str, Any]) -> None:
    key = (entry.get("sha256"), entry.get("part"), entry.get("node"))
    for i, old in enumerate(_MODEL_USAGE):
        if (old.get("sha256"), old.get("part"), old.get("node")) == key:
            _MODEL_USAGE[i] = entry
            return
    _MODEL_USAGE.append(entry)


# ---------------------------------------------------------------------------
# Import
# ---------------------------------------------------------------------------


def validate_model_name(name: str) -> str:
    if not isinstance(name, str) or not name.strip():
        raise ValueError("name: model name must be a non-empty string")
    tok = name.strip()
    if not _NAME_RE.match(tok):
        raise ValueError(
            f"name: invalid model name {name!r}; use only letters, digits, '_' and '-' "
            "(starting with a letter or digit)"
        )
    return tok


def _positive_or_none(arg: str, value: float | None) -> float | None:
    if value is None:
        return None
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise TypeError(f"{arg}: expected a number > 0, got {type(value).__name__}")
    v = float(value)
    if not (v > 0.0 and v < float("inf")):
        raise ValueError(f"{arg}: invalid value {value!r}; must be a finite number > 0")
    return v


def _decode_data(data: bytes | bytearray | str) -> bytes:
    if isinstance(data, (bytes, bytearray)):
        return bytes(data)
    if isinstance(data, str):
        text = data.strip()
        if text.startswith("data:"):
            text = text.split(",", 1)[-1]
        try:
            return base64.b64decode(text, validate=True)
        except (binascii.Error, ValueError):
            # Not base64: treat as OBJ text.
            return data.encode("utf-8")
    raise TypeError(f"data: expected bytes or a base64 string, got {type(data).__name__}")


def _detect_ext(raw: bytes) -> str:
    return ".glb" if raw[:4] == b"glTF" else ".obj"


def import_model(
    path: str | os.PathLike[str] | None = None,
    *,
    name: str,
    data: bytes | str | None = None,
    source: str = "",
    size: float | None = None,
    scale: float | None = None,
    to: str | os.PathLike[str] | None = None,
) -> dict[str, Any]:
    """Copy a glb or OBJ into `models/<name>.<ext>` (or `to`), analyse it, write json and check image.

    Reads only `path` (or the given `data`); never modifies the original and never fetches anything.
    """
    clean_name = validate_model_name(name)
    size_v = _positive_or_none("size", size)
    scale_v = _positive_or_none("scale", scale)
    if (path is None) == (data is None):
        raise ValueError("import_model: give exactly one of path or data")
    if path is not None:
        src = Path(path)
        if not src.is_file():
            raise FileNotFoundError(f"import_model: source model not found: {src}")
        if src.suffix.lower() not in MODEL_EXTS + (".gltf",):
            raise ValueError(
                f"import_model: {src.name!r} is not a .glb or .obj file"
            )
        if src.suffix.lower() == ".gltf":
            raise ValueError(
                "import_model: .gltf with separate files is not imported; export one self-contained .glb"
            )
        if src.stat().st_size > MODEL_MAX_BYTES:
            raise ValueError(f"import_model: {src.name!r} is larger than {MODEL_MAX_BYTES // (1024 * 1024)} MB")
        raw = src.read_bytes()
    else:
        raw = _decode_data(data)  # type: ignore[arg-type]
        if len(raw) > MODEL_MAX_BYTES:
            raise ValueError(f"import_model: data is larger than {MODEL_MAX_BYTES // (1024 * 1024)} MB")
    if not raw:
        raise ValueError("import_model: the model is empty")

    analyzed = _model_analyze(clean_name, raw, size=size_v, scale=scale_v)
    info = json.loads(analyzed["json"])
    ext = _detect_ext(raw)

    dest_dir = Path(to) if to is not None else (Path.cwd() / "models")
    dest_dir.mkdir(parents=True, exist_ok=True)
    dest_model = dest_dir / f"{clean_name}{ext}"
    dest_meta = dest_dir / f"{clean_name}.json"
    dest_check = dest_dir / f"{clean_name}_check.jpg"
    for other in MODEL_EXTS:
        stale = dest_dir / f"{clean_name}{other}"
        if other != ext and stale.is_file():
            stale.unlink()
    dest_model.write_bytes(raw)
    dest_check.write_bytes(analyzed["check_jpg"])

    factor = float(analyzed["scale"])
    longest = float(info["longest_side_m"])
    meta: dict[str, Any] = {
        "name": clean_name,
        "file": dest_model.name,
        "format": info["format"],
        "source": str(source or ""),
        "sha256": analyzed["sha256"],
        "bytes": len(raw),
        "scale": round(factor, 6),
        "size": size_v,
        "triangles": info["triangles"],
        "size_m": info["size_m"],
        "bounds_m": info["bounds_m"],
        "scaled_size_m": [round(v * factor, 4) for v in info["size_m"]],
        "open_edges": info["open_edges"],
        "nonmanifold_edges": info["nonmanifold_edges"],
        "has_normals": info["has_normals"],
        "has_uvs": info["has_uvs"],
        "nodes": info["nodes"],
        "materials": info["materials"],
        "ignored": info["ignored"],
        "problems": info["problems"],
    }
    del longest  # the core settles mesh_scale when a size or scale is given
    dest_meta.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
    return {
        "ok": True,
        **{k: v for k, v in meta.items() if k != "file"},
        "files": {"model": str(dest_model), "meta": str(dest_meta), "check": str(dest_check)},
    }


# ---------------------------------------------------------------------------
# Resolution beside the script
# ---------------------------------------------------------------------------


def _within(path: Path, base: Path) -> bool:
    try:
        path.resolve().relative_to(base.resolve())
        return True
    except ValueError:
        return False


def resolve_model_file(
    model_ref: str | os.PathLike[str], search_bases: Sequence[Path]
) -> tuple[Path, dict[str, Any] | None]:
    """Find a model by name (`models/<name>.glb|obj`) or by a path inside the script's folder."""
    if isinstance(model_ref, os.PathLike):
        model_ref = os.fspath(model_ref)
    if not isinstance(model_ref, str) or not model_ref.strip():
        raise ValueError("model: expected a model name or a path such as 'models/statue.glb'")
    ref = model_ref.strip()
    as_path = Path(ref)
    is_path = ("/" in ref) or ("\\" in ref) or as_path.suffix.lower() in MODEL_EXTS
    paths = [Path(b) for b in search_bases]
    bases = [b for i, b in enumerate(paths) if b not in paths[:i]]
    primary = (bases[0] if bases else Path.cwd()) / "models"
    if is_path:
        if as_path.suffix.lower() not in MODEL_EXTS:
            raise ValueError(f"model: {ref!r} is not a .glb or .obj file")
        for base in bases:
            candidates = [base / as_path] if not as_path.is_absolute() else [as_path]
            # A library entry stores its files flat beside asset.py.
            candidates.append(base / as_path.name)
            # Slice 9c: an entry carries its models in models/ inside the entry.
            candidates.append(base / "models" / as_path.name)
            for cand in candidates:
                if cand.is_file():
                    if not _within(cand, base):
                        raise ValueError(
                            f"model: {ref!r} is outside the script's folder; import it into models/ with "
                            f"meshwright model import PATH --name {as_path.stem}"
                        )
                    return cand, _load_meta(cand.with_suffix(".json"))
        raise ModelMissingError(ref, primary)
    name = validate_model_name(ref)
    for base in bases:
        for folder in (base / "models", base):
            for ext in MODEL_EXTS:
                cand = folder / f"{name}{ext}"
                if cand.is_file():
                    return cand, _load_meta(folder / f"{name}.json")
    raise ModelMissingError(ref, primary)


def _load_meta(path: Path) -> dict[str, Any] | None:
    if not path.is_file():
        return None
    try:
        loaded = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    return loaded if isinstance(loaded, dict) else None


# ---------------------------------------------------------------------------
# mw.mesh / mw.reference
# ---------------------------------------------------------------------------


def _material_pairs(materials: Mapping[str, Material] | None) -> list[tuple[str, Material]] | None:
    if materials is None:
        return None
    if not isinstance(materials, Mapping):
        raise TypeError(
            f"materials: expected a dict of model material name -> mw.material(...), got {type(materials).__name__}"
        )
    out: list[tuple[str, Material]] = []
    for key in sorted(materials):
        val = materials[key]
        if not isinstance(val, Material):
            raise TypeError(f"materials[{key!r}]: expected mw.material(...), got {type(val).__name__}")
        out.append((str(key), val))
    return out


def mesh_from_bytes(
    raw: bytes,
    *,
    label: str,
    file: str,
    meta: dict[str, Any] | None,
    node: str | None = None,
    name: str | None = None,
    size: float | None = None,
    scale: float | None = None,
    origin: str = "center",
    material: Material | None = None,
    materials: Mapping[str, Material] | None = None,
    triangles: int | None = None,
    source: str | None = None,
    checks: bool = True,
) -> Part:
    size_v = _positive_or_none("size", size)
    scale_v = _positive_or_none("scale", scale)
    if origin not in VALID_ORIGINS:
        raise ValueError(f"origin: unknown value {origin!r}; use 'center' or 'model'")
    if material is not None and not isinstance(material, Material):
        raise TypeError(f"material: expected mw.material(...), got {type(material).__name__}")
    if material is not None and materials is not None:
        raise ValueError("material and materials: give one; material= replaces every material")
    if triangles is not None and (isinstance(triangles, bool) or not isinstance(triangles, int) or triangles < 4):
        raise ValueError(f"triangles: invalid value {triangles!r}; must be an int >= 4")
    explicit = size_v is not None or scale_v is not None
    if not explicit and meta is not None:
        if isinstance(meta.get("size"), (int, float)) and meta["size"]:
            size_v = float(meta["size"])
        elif isinstance(meta.get("scale"), (int, float)) and meta["scale"] and meta["scale"] != 1.0:
            scale_v = float(meta["scale"])
    part_name = name or (node if node else label)
    part = _mesh_from_bytes(
        raw,
        part_name,
        node=node,
        size=size_v,
        scale=scale_v,
        center=(origin == "center"),
        material=material,
        materials=_material_pairs(materials),
    )
    info = json.loads(_model_info(raw, node=node))
    longest_raw = float(info["longest_side_m"])
    sx, sy, sz = part.size
    longest_scaled = max(sx, sy, sz)
    used_triangles = int(info["triangles"]) - int(info.get("degenerate_triangles") or 0)
    if triangles is not None and used_triangles > triangles:
        part = part.reduce(triangles)
        used_triangles = triangles
    entry: dict[str, Any] = {
        "name": label,
        "file": file,
        "sha256": (meta or {}).get("sha256") or _sha256(raw),
        "source": source if source is not None else str((meta or {}).get("source") or ""),
        "part": part_name,
        "node": node,
        "format": info["format"],
        "triangles": info["triangles"],
        "used_triangles": used_triangles,
        "scale": round(longest_scaled / longest_raw, 6) if longest_raw > 0 else 1.0,
        "size_m": [round(v, 4) for v in (sx, sy, sz)],
        "open_edges": info["open_edges"],
        "materials": [m["name"] for m in info["materials"]],
        "replaced": (
            ["*"] if material is not None else sorted((materials or {}).keys())
        ),
        "sized": bool(explicit or (meta or {}).get("size") or ((meta or {}).get("scale") not in (None, 1.0))),
        "checks": checks,
    }
    if longest_scaled > MESH_SCALE_TOO_BIG_M or longest_scaled < MESH_SCALE_TOO_SMALL_M:
        entry["scale_problem"] = round(longest_scaled, 4)
    _record_usage(entry)
    return part


def _sha256(raw: bytes) -> str:
    import hashlib

    return hashlib.sha256(raw).hexdigest()


def mesh(
    model: str | os.PathLike[str],
    search_bases: Sequence[Path],
    **kwargs: Any,
) -> Part:
    path, meta = resolve_model_file(model, search_bases)
    raw = path.read_bytes()
    label = str((meta or {}).get("name") or path.stem)
    return mesh_from_bytes(raw, label=label, file=path.name, meta=meta, **kwargs)


def reference(
    model: str | os.PathLike[str],
    search_bases: Sequence[Path],
    *,
    node: str | None = None,
    size: float | None = None,
    scale: float | None = None,
    place: str = "ground",
    at: Sequence[float] | None = None,
    name: str | None = None,
) -> Reference:
    global _REFERENCE
    if place not in VALID_PLACES:
        raise ValueError(f"place: unknown value {place!r}; use 'ground', 'center' or 'model'")
    path, meta = resolve_model_file(model, search_bases)
    raw = path.read_bytes()
    size_v = _positive_or_none("size", size)
    scale_v = _positive_or_none("scale", scale)
    if size_v is None and scale_v is None and meta is not None:
        if isinstance(meta.get("size"), (int, float)) and meta["size"]:
            size_v = float(meta["size"])
        elif isinstance(meta.get("scale"), (int, float)) and meta["scale"] and meta["scale"] != 1.0:
            scale_v = float(meta["scale"])
    at_t: tuple[float, float, float] | None = None
    if at is not None:
        vals = [float(v) for v in at]  # Point is iterable too
        if len(vals) != 3:
            raise ValueError("at: expected (x, y, z)")
        at_t = (vals[0], vals[1], vals[2])
    label = name or str((meta or {}).get("name") or path.stem)
    ref = _reference_from_bytes(
        raw, label, node=node, size=size_v, scale=scale_v, place=place, at=at_t
    )
    _REFERENCE = {
        "object": ref,
        "name": label,
        "file": path.name,
        "sha256": ref.sha256,
        "source": str((meta or {}).get("source") or ""),
    }
    return ref


def library_mesh(lib: Any, entry: str, **kwargs: Any) -> Part:
    """Build a library entry once (neutral style, no render) and use its glb as a mesh."""
    from meshwright._library import _iter_entry_metadata, LibraryLookupError, _format_unknown_entry_error

    entries = _iter_entry_metadata(lib.path)
    meta = entries.get(entry)
    if meta is None:
        raise LibraryLookupError(
            _format_unknown_entry_error(entry, requested_kind="asset", entries=entries)
        )
    cache_key = (str(lib.path), entry, (lib.path / entry / "asset.py").read_bytes())
    raw = _LIB_GLB_CACHE.get(cache_key)
    if raw is None:
        import meshwright as mw

        if meta.get("kind") == "part":
            made = lib.part(entry)()
            built = mw.asset(entry, made.place("bottom", at=mw.ORIGIN))
        else:
            module = lib.asset(entry)
            build_fn = getattr(module, "build")
            try:
                built = build_fn(0)
            except TypeError:
                built = build_fn()
        arts = _core_build_asset_artifacts(built, render="none", style="neutral", quality="draft")
        if not arts.get("glb"):
            check = json.loads(arts["check_json"])
            raise ValueError(
                f"lib.mesh({entry!r}): the entry did not build: "
                + "; ".join(e.get("message", "") for e in check.get("errors", []))
            )
        raw = bytes(arts["glb"])
        _LIB_GLB_CACHE[cache_key] = raw
    kwargs.setdefault("source", f"library entry {entry}")
    return mesh_from_bytes(
        raw,
        label=entry,
        file=f"library:{entry}",
        meta={"sha256": _sha256(raw)},
        checks=False,
        **kwargs,
    )


_LIB_GLB_CACHE: dict[tuple[str, str, bytes], bytes] = {}


# ---------------------------------------------------------------------------
# Build wrapper used by the worker: report keys `models` / `reference`, checks, ghost.
# ---------------------------------------------------------------------------


def _issue(code: str, message: str, part: str | None = None) -> dict[str, Any]:
    out: dict[str, Any] = {"code": code, "message": message}
    if part:
        out["part"] = part
    return out


def model_warnings(check: dict[str, Any]) -> list[dict[str, Any]]:
    """mesh_open, mesh_scale and mesh_heavy for the models used in this build."""
    out: list[dict[str, Any]] = []
    budget = check.get("budget")
    limit = int(budget) if isinstance(budget, int) and budget > 0 else MESH_HEAVY_DEFAULT_TRIANGLES
    part_tris = {p.get("name"): p.get("triangles", 0) for p in check.get("parts") or []}
    for m in _MODEL_USAGE:
        pname = m.get("part")
        if pname not in part_tris:
            continue
        if m.get("checks"):
            if m.get("open_edges", 0) > 0:
                out.append(
                    _issue(
                        "mesh_open",
                        f"model {m['name']!r} has {m['open_edges']} open edges (holes); hide them against "
                        "another part or close the model in the tool that made it",
                        pname,
                    )
                )
            if "scale_problem" in m:
                out.append(
                    _issue(
                        "mesh_scale",
                        f"model {m['name']!r} is {m['scale_problem']:g} m on its longest side; it is probably in "
                        "another unit: give mw.mesh(..., size=<longest side in metres>)",
                        pname,
                    )
                )
        tris = int(part_tris.get(pname) or 0)
        if tris > limit:
            out.append(
                _issue(
                    "mesh_heavy",
                    f"model {m['name']!r} uses {tris} triangles, over the {limit} "
                    f"{'budget' if limit == budget else 'an imported part should use'}; "
                    f"give mw.mesh(..., triangles={max(limit // 2, 4)}) or call .reduce(n)",
                    pname,
                )
            )
    return out


def _models_report() -> list[dict[str, Any]]:
    keep = (
        "name", "file", "sha256", "source", "part", "node", "format", "triangles",
        "used_triangles", "scale", "size_m", "open_edges", "materials", "replaced",
    )
    return [{k: m.get(k) for k in keep} for m in _MODEL_USAGE]


def build_asset_artifacts(asset: Asset, **kwargs: Any) -> dict[str, Any]:
    """`_core._build_asset_artifacts` plus slice 25's additions (unchanged when no model is used)."""
    arts = _core_build_asset_artifacts(asset, **kwargs)
    if not _MODEL_USAGE and _REFERENCE is None:
        return arts
    out = dict(arts)
    check = json.loads(arts["check_json"])
    if _MODEL_USAGE:
        check["models"] = _models_report()
        # An imported model's tessellation is the model's, not the script's: `faceted_curve`
        # (which asks for more sides) cannot be acted on for it.
        imported_parts = {m.get("part") for m in _MODEL_USAGE}
        kept = [
            w
            for w in (check.get("warnings") or [])
            if not (w.get("code") == "faceted_curve" and w.get("part") in imported_parts)
        ]
        check["warnings"] = kept + model_warnings(check)
    if _REFERENCE is not None:
        render = str(kwargs.get("render", "sheet"))
        want_view = render in ("sheet", "view")
        res = _apply_reference(
            asset,
            _REFERENCE["object"],
            style=kwargs.get("style"),
            look_json=kwargs.get("look_json"),
            sheet_png=arts.get("sheet_png") if render == "sheet" else None,
            view_png=arts.get("png") if want_view else None,
        )
        rep = json.loads(res["report_json"])
        rep = {
            "name": _REFERENCE["name"],
            "file": _REFERENCE["file"],
            "sha256": _REFERENCE["sha256"],
            "source": _REFERENCE["source"],
            **{k: v for k, v in rep.items() if k != "name"},
        }
        check["reference"] = rep
        if res.get("sheet_png") is not None:
            out["sheet_png"] = res["sheet_png"]
        if res.get("png") is not None:
            out["png"] = res["png"]
    out["check_json"] = json.dumps(check)
    return out
