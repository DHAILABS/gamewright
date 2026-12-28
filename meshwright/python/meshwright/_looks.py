"""Look dial helpers, preset resolution, mixing, and save/load for meshwright."""

from __future__ import annotations

import importlib.util
import json
import math
import os
import re
from pathlib import Path
from typing import Any, Mapping, Sequence

from meshwright._core import (
    Asset,
    Look,
    _look_broad_dials,
    _look_dials,
    _look_from_json,
    _look_mix,
    _look_shape_dials,
    _run_look_lab,
)
from meshwright._version import stamp as _stamp

LOOK_LAB_MAX_CELLS = 36
BUILTIN_LOOKS_DIR = Path(__file__).resolve().parent / "_looks_data"
_CORE_PRESET_NAMES = ("flat", "toon", "painted", "realistic")
_ACTIVE_LOOKS_DIR: Path | None = None


def set_looks_dir(path: str | Path | None) -> None:
    """Set the active account/project looks directory (e.g. from `--looks-dir`)."""
    global _ACTIVE_LOOKS_DIR
    _ACTIVE_LOOKS_DIR = Path(path).resolve() if path is not None else None


def get_looks_dir() -> Path | None:
    """Return the active looks directory, falling back to MESHWRIGHT_LOOKS_DIR if set."""
    if _ACTIVE_LOOKS_DIR is not None:
        return _ACTIVE_LOOKS_DIR
    env = os.environ.get("MESHWRIGHT_LOOKS_DIR", "").strip()
    if env:
        return Path(env).resolve()
    return None


def _extract_core_payload(raw: Mapping[str, Any]) -> dict[str, Any]:
    """Extract a core-compatible dial dict from either a catalogue entry or a flat dial dict."""
    payload: dict[str, Any] = {}
    preset_val = raw.get("preset")
    if isinstance(preset_val, str) and preset_val.strip().lower() in _CORE_PRESET_NAMES:
        payload["preset"] = preset_val.strip().lower()
    if isinstance(raw.get("broad"), Mapping) and raw["broad"]:
        payload["broad"] = {str(k): _coerce_look_value(v) for k, v in raw["broad"].items()}
    if isinstance(raw.get("dials"), Mapping):
        for k, v in raw["dials"].items():
            payload[str(k)] = _coerce_look_value(v)
    meta_keys = {
        "preset",
        "dials",
        "name",
        "labels",
        "description",
        "good_for",
        "look_measured",
        "own",
        "source",
        "pictures",
        "broad",
    }
    for k, v in raw.items():
        if str(k) in meta_keys:
            continue
        payload[str(k)] = _coerce_look_value(v)
    # Keep a catalogue look's own name (e.g. "storybook") when every fine dial is present,
    # so a turned catalogue look still reports the look it started from.
    if (
        "preset" not in payload
        and isinstance(preset_val, str)
        and preset_val.strip()
        and preset_val.strip().lower() not in ("custom", "neutral")
        and not preset_val.strip().lower().startswith("mix(")
        and all(d["name"] in payload for d in _look_dials())
    ):
        payload["preset"] = preset_val.strip()
    return payload


def _read_look_entry_file(path: Path, *, own: bool) -> dict[str, Any] | None:
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    if not isinstance(raw, Mapping):
        return None
    name = str(raw.get("name") or path.stem).strip()
    if not name or name.lower() == "neutral":
        return None
    # Validate and normalize dials through the Rust core
    lk = _look_from_json(json.dumps(_extract_core_payload(raw)))
    lk_dict = lk.to_dict()
    preset = str(raw.get("preset") or lk_dict.get("preset") or "realistic")
    dials = {k: v for k, v in lk_dict.items() if k not in ("preset", "broad")}
    labels_raw = raw.get("labels")
    labels = [str(x).strip() for x in labels_raw if str(x).strip()] if isinstance(labels_raw, list) else []
    entry: dict[str, Any] = {
        "name": name,
        "labels": labels,
        "description": str(raw.get("description") or "").strip(),
        "good_for": str(raw.get("good_for") or "").strip(),
        "own": bool(own),
        "preset": preset,
        "dials": dials,
        "look_measured": dict(raw["look_measured"]) if isinstance(raw.get("look_measured"), Mapping) else None,
        "source": str(path),
    }
    if isinstance(raw.get("broad"), Mapping):
        entry["broad"] = dict(raw["broad"])
    if isinstance(raw.get("pictures"), Mapping):
        # Stored relative to the entry file; returned as absolute paths (None if missing).
        resolved: dict[str, str | None] = {}
        for kind, rel in raw["pictures"].items():
            pic = (path.parent / str(rel)).resolve()
            resolved[str(kind)] = str(pic) if pic.is_file() else None
        entry["pictures"] = resolved
    return entry


def load_catalogue(looks_dir: str | Path | None = None) -> list[dict[str, Any]]:
    """Load built-in catalogue looks plus optional account looks from `looks_dir` (marked `own: True`)."""
    by_name: dict[str, dict[str, Any]] = {}

    if BUILTIN_LOOKS_DIR.is_dir():
        for p in sorted(BUILTIN_LOOKS_DIR.glob("*.json")):
            entry = _read_look_entry_file(p, own=False)
            if entry is not None:
                by_name[entry["name"].lower()] = entry

    eff_dir = Path(looks_dir).resolve() if looks_dir is not None else get_looks_dir()
    if eff_dir is not None and eff_dir.is_dir():
        for p in sorted(eff_dir.glob("*.json")):
            entry = _read_look_entry_file(p, own=True)
            if entry is not None:
                by_name[entry["name"].lower()] = entry

    core_rank = {n: i for i, n in enumerate(_CORE_PRESET_NAMES)}
    entries = list(by_name.values())
    entries.sort(key=lambda e: (0 if e["name"].lower() in core_rank else 1, core_rank.get(e["name"].lower(), 999), e["name"].lower()))
    return entries


def _lookup_catalogue_entry(name: str, looks_dir: str | Path | None = None) -> dict[str, Any] | None:
    key = name.strip().lower()
    if not key:
        return None
    for entry in load_catalogue(looks_dir=looks_dir):
        if entry["name"].lower() == key:
            return entry
    return None


def _expand_named_preset(name: str, looks_dir: str | Path | None = None) -> dict[str, Any]:
    key = name.strip().lower()
    if key == "neutral":
        # Let core emit the canonical error message for neutral
        _look_from_json(json.dumps("neutral"))
    if key in _CORE_PRESET_NAMES:
        return {"preset": key}
    entry = _lookup_catalogue_entry(name, looks_dir=looks_dir)
    if entry is not None:
        # The entry's dials are complete (normalised through the core), so the look keeps the
        # catalogue name as its `preset` and `report["look"]["preset"]` says e.g. "storybook".
        payload: dict[str, Any] = {"preset": entry["name"]}
        payload.update(entry["dials"])
        if entry.get("broad"):
            payload["broad"] = dict(entry["broad"])
        return payload
    avail = [e["name"] for e in load_catalogue(looks_dir=looks_dir)]
    raise ValueError(
        f"look: unknown look {name!r}; available looks are {', '.join(avail)}"
    )


def _coerce_look_value(value: Any) -> Any:
    """Convert Color or Path-like values inside dial kwargs to JSON-serializable primitives."""
    if hasattr(value, "hex") and isinstance(getattr(value, "hex"), str):
        return value.hex
    return value


def coerce_to_look(
    spec: Look | str | Mapping[str, Any],
    *,
    looks_dir: str | Path | None = None,
) -> Look:
    """Resolve a Look instance, preset/catalogue name, or dial dict into a validated Look."""
    if isinstance(spec, Look):
        return spec
    if isinstance(spec, str):
        key = spec.strip().lower()
        if key in _CORE_PRESET_NAMES or key == "neutral":
            return _look_from_json(json.dumps(spec))
        payload = _expand_named_preset(spec, looks_dir=looks_dir)
        return _look_from_json(json.dumps(payload))
    if isinstance(spec, Mapping):
        cleaned = {str(k): _coerce_look_value(v) for k, v in spec.items()}
        preset_val = cleaned.get("preset")
        if isinstance(preset_val, str) and preset_val.strip().lower() not in (*_CORE_PRESET_NAMES, "neutral", "custom") and not preset_val.strip().lower().startswith("mix("):
            expanded = _expand_named_preset(preset_val, looks_dir=looks_dir)
            dials_nested = cleaned.get("dials")
            for k, v in cleaned.items():
                if k in ("preset", "dials", "name", "labels", "description", "good_for", "look_measured", "own", "source", "pictures", "broad"):
                    continue
                expanded[k] = v
            if isinstance(dials_nested, Mapping):
                for k, v in dials_nested.items():
                    expanded[str(k)] = _coerce_look_value(v)
            return _look_from_json(json.dumps(expanded))
        if isinstance(cleaned.get("dials"), Mapping) or (
            isinstance(preset_val, str)
            and (preset_val.strip().lower() == "custom" or preset_val.strip().lower().startswith("mix("))
        ):
            return _look_from_json(json.dumps(_extract_core_payload(cleaned)))
        return _look_from_json(json.dumps(cleaned))
    raise TypeError(
        f"look: expected meshwright.Look, a preset/look name string, or a dial dict; got {type(spec).__name__}"
    )


def look_to_json(
    spec: Look | str | Mapping[str, Any],
    *,
    looks_dir: str | Path | None = None,
) -> str:
    """Normalize a Look, preset/catalogue name, or dial dict into validated canonical JSON."""
    return coerce_to_look(spec, looks_dir=looks_dir).to_json()


class _LookFactory:
    """Callable namespace exposed as `mw.look(...)`, with `.mix()`, `.load()`, and `.dials()`."""

    def __call__(
        self,
        preset: str | Look | Mapping[str, Any] | None = None,
        /,
        *,
        pipeline: str | None = None,
        **dials: Any,
    ) -> Look:
        """A look: a preset or catalogue look, then turned by `**dials`.

        `pipeline="dials"` keeps the look on the dial pipeline at every dial position, exact
        preset values included, so a slider never jumps; the default (`"auto"`) builds exact
        preset values with the old style pipelines, byte for byte as `style=`.
        """
        payload: dict[str, Any] = {}
        if preset is not None:
            if isinstance(preset, Look):
                payload.update(_extract_core_payload(preset.to_dict()))
            elif isinstance(preset, str):
                key = preset.strip().lower()
                if key in _CORE_PRESET_NAMES or key == "neutral":
                    payload["preset"] = preset
                else:
                    payload.update(_expand_named_preset(preset))
            elif isinstance(preset, Mapping):
                base_lk = coerce_to_look(preset)
                payload.update(_extract_core_payload(base_lk.to_dict()))
            else:
                raise TypeError(
                    f"look: preset must be a string, Look, or dict; got {type(preset).__name__}"
                )
        # If any broad dial is explicitly passed in **dials, clear its target fine dials from
        # the inherited base payload so the broad dial takes effect (while explicit fine dials
        # in **dials still override them afterwards).
        broad_specs = {b["name"]: set(b["targets"].keys()) for b in _look_broad_dials()}
        for k, v in dials.items():
            if v is None:
                continue
            nk = str(k).strip().lower().replace("-", "_")
            if nk == "stylize":
                nk = "stylise"
            if nk in broad_specs:
                for fine_k in broad_specs[nk]:
                    payload.pop(fine_k, None)
        for k, v in dials.items():
            if v is None:
                continue
            payload[str(k)] = _coerce_look_value(v)
        if pipeline is not None:
            payload["pipeline"] = pipeline
        return _look_from_json(json.dumps(payload))

    def mix(
        self,
        a: Look | str | Mapping[str, Any],
        b: Look | str | Mapping[str, Any],
        t: float,
    ) -> Look:
        """Linearly interpolate every dial between look `a` and look `b` at factor `t` in [0, 1]."""
        if isinstance(t, bool) or not isinstance(t, (int, float)):
            raise TypeError(f"t: expected a number in [0.0, 1.0], got {type(t).__name__}")
        la = coerce_to_look(a)
        lb = coerce_to_look(b)
        return _look_mix(la, lb, float(t))

    def load(self, path: str | Path) -> Look:
        """Load a saved look JSON file (e.g. a house look `looks/my_world.json`)."""
        p = Path(path)
        if not p.is_file():
            raise FileNotFoundError(f"look.load: file not found: {p}")
        raw = json.loads(p.read_text(encoding="utf-8"))
        if isinstance(raw, Mapping):
            return coerce_to_look(raw)
        return _look_from_json(json.dumps(raw))

    def dials(self) -> list[dict[str, Any]]:
        """Return metadata (name, min, max, default, switch_point, description) for every fine dial."""
        return _look_dials()

    def broad_dials(self) -> list[dict[str, Any]]:
        """Return metadata and fine-dial targets for every broad dial (`realism`, `age`, `stylise`)."""
        return _look_broad_dials()

    def shape_dials(self) -> list[dict[str, Any]]:
        """Return metadata for the shape dials (`wobble`, `chunkiness`, `softness`, `faceting`,
        `detail_scale`), which change the geometry rather than the surface."""
        return _look_shape_dials()


look = _LookFactory()


def _diff_label(item: Look, raw_spec: Any, base_look: Look | None, fallback: str) -> str:
    if isinstance(raw_spec, str):
        return raw_spec.strip()
    if isinstance(raw_spec, Mapping) and isinstance(raw_spec.get("label"), str) and raw_spec["label"].strip():
        return raw_spec["label"].strip()
    if base_look is None:
        return item.preset or fallback
    bd = base_look.to_dict()
    cd = item.to_dict()
    if bd == cd:
        return item.preset or fallback
    if item.preset != bd.get("preset") and isinstance(raw_spec, Mapping) and set(raw_spec.keys()) == {"preset"}:
        return item.preset
    diffs: list[str] = []
    for k, v in cd.items():
        if k in ("preset", "broad", "light_dir", "outline_color", "key"):
            continue
        bv = bd.get(k)
        if isinstance(v, float) and isinstance(bv, float):
            if abs(v - bv) > 1e-4:
                diffs.append(f"{k} {v:g}")
        elif v != bv:
            diffs.append(f"{k} {v}")
    if not diffs:
        return item.preset or fallback
    text = ", ".join(diffs[:2])
    if len(diffs) > 2:
        text += f" (+{len(diffs) - 2})"
    return text


def _load_subject_asset(subject_path: Path, seed: int) -> Asset:
    import meshwright as mw

    if not subject_path.is_file():
        raise FileNotFoundError(f"look_lab: subject script not found: {subject_path}")
    mw._set_script_dir(subject_path.resolve().parent)
    mw._set_build_seed(seed)
    spec = importlib.util.spec_from_file_location("meshwright_look_lab_subject", subject_path)
    if spec is None or spec.loader is None:
        raise ValueError(f"look_lab: failed to load subject script: {subject_path}")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    build_fn = getattr(mod, "build", None)
    if not callable(build_fn):
        raise ValueError(f"look_lab: subject script {subject_path} has no build() function")
    res = build_fn(seed) if build_fn.__code__.co_argcount >= 1 else build_fn()
    if not isinstance(res, Asset):
        raise TypeError(f"look_lab: subject build() returned {type(res).__name__}, expected Asset")
    return res


def run_look_lab(
    *,
    looks: Sequence[Look | str | Mapping[str, Any]] | None = None,
    base: Look | str | Mapping[str, Any] | None = None,
    sweep: Mapping[str, Sequence[float]] | None = None,
    materials: Sequence[str] | str | None = None,
    subject: str | Path | None = None,
    out_dir: str | Path | None = None,
    looks_dir: str | Path | None = None,
    seed: int = 0,
    cell_px: int = 256,
) -> dict[str, Any]:
    """Render a looks-lab comparison sheet (`look_lab.png`) and JSON report (`look_lab.json`)."""
    prev_looks_dir = _ACTIVE_LOOKS_DIR
    if looks_dir is not None:
        set_looks_dir(looks_dir)
    try:
        return _run_look_lab_impl(
            looks=looks,
            base=base,
            sweep=sweep,
            materials=materials,
            subject=subject,
            out_dir=out_dir,
            seed=seed,
            cell_px=cell_px,
        )
    finally:
        if looks_dir is not None:
            set_looks_dir(prev_looks_dir)


def _run_look_lab_impl(
    *,
    looks: Sequence[Look | str | Mapping[str, Any]] | None = None,
    base: Look | str | Mapping[str, Any] | None = None,
    sweep: Mapping[str, Sequence[float]] | None = None,
    materials: Sequence[str] | str | None = None,
    subject: str | Path | None = None,
    out_dir: str | Path | None = None,
    seed: int = 0,
    cell_px: int = 256,
) -> dict[str, Any]:
    if looks is not None and sweep is not None:
        raise ValueError("look_lab: pass either looks=[...] or sweep={...}, not both")
    if looks is None and sweep is None:
        raise ValueError("look_lab: pass either looks=[...] or sweep={...}")

    cell_specs: list[dict[str, Any]] = []
    col_headers: list[str] | None = None
    row_headers: list[str] | None = None
    axes_meta: dict[str, Any] | None = None

    if sweep is not None:
        if not isinstance(sweep, Mapping) or len(sweep) == 0 or len(sweep) > 2:
            raise ValueError("look_lab: sweep must map 1 or 2 dial names to value lists")
        base_look = coerce_to_look(base) if base is not None else look("realistic")
        items = list(sweep.items())
        d_x, vals_x_raw = items[0]
        vals_x = [float(v) for v in vals_x_raw]
        if not vals_x:
            raise ValueError(f"look_lab: sweep[{d_x!r}] must not be empty")
        if len(items) == 1:
            cols = len(vals_x)
            rows = 1
            if cols > LOOK_LAB_MAX_CELLS:
                raise ValueError(
                    f"look_lab: sweep requests {cols} cells (maximum is {LOOK_LAB_MAX_CELLS})"
                )
            col_headers = [f"{d_x} {v:g}" for v in vals_x]
            axes_meta = {"x": {"dial": d_x, "values": vals_x}}
            for c, vx in enumerate(vals_x):
                lk = look(base_look, **{d_x: vx})
                cell_specs.append(
                    {
                        "row": 0,
                        "col": c,
                        "label": f"{d_x} {vx:g}",
                        "look": json.loads(lk.to_json()),
                    }
                )
        else:
            d_y, vals_y_raw = items[1]
            vals_y = [float(v) for v in vals_y_raw]
            if not vals_y:
                raise ValueError(f"look_lab: sweep[{d_y!r}] must not be empty")
            cols = len(vals_x)
            rows = len(vals_y)
            total = rows * cols
            if total > LOOK_LAB_MAX_CELLS:
                raise ValueError(
                    f"look_lab: sweep requests {total} cells ({rows}x{cols}; maximum is {LOOK_LAB_MAX_CELLS})"
                )
            col_headers = [f"{d_x} {v:g}" for v in vals_x]
            row_headers = [f"{d_y} {v:g}" for v in vals_y]
            axes_meta = {
                "x": {"dial": d_x, "values": vals_x},
                "y": {"dial": d_y, "values": vals_y},
            }
            for r, vy in enumerate(vals_y):
                for c, vx in enumerate(vals_x):
                    lk = look(base_look, **{d_x: vx, d_y: vy})
                    cell_specs.append(
                        {
                            "row": r,
                            "col": c,
                            "label": f"{d_x} {vx:g}, {d_y} {vy:g}",
                            "look": json.loads(lk.to_json()),
                        }
                    )
    else:
        assert looks is not None
        look_list = list(looks)
        n = len(look_list)
        if n == 0:
            raise ValueError("look_lab: looks must contain at least one look")
        if n > LOOK_LAB_MAX_CELLS:
            raise ValueError(
                f"look_lab: requested {n} cells (maximum is {LOOK_LAB_MAX_CELLS})"
            )
        cols = min(n, 4) if n <= 16 else math.ceil(math.sqrt(n))
        rows = math.ceil(n / cols)
        base_look = coerce_to_look(base) if base is not None else None
        resolved_looks: list[Look] = []
        for raw in look_list:
            if isinstance(raw, Mapping) and "label" in raw:
                cleaned = {k: v for k, v in raw.items() if k != "label"}
                lk = coerce_to_look(cleaned)
            else:
                lk = coerce_to_look(raw)
            resolved_looks.append(lk)
        if base_look is None and len(resolved_looks) > 1:
            base_look = resolved_looks[0]
        for idx, (raw, lk) in enumerate(zip(look_list, resolved_looks)):
            r = idx // cols
            c = idx % cols
            lbl = _diff_label(lk, raw, None if (base is None and idx == 0) else base_look, f"cell {idx}")
            cell_specs.append(
                {
                    "row": r,
                    "col": c,
                    "label": lbl,
                    "look": json.loads(lk.to_json()),
                }
            )

    mat_list: list[str]
    if materials is None:
        mat_list = ["oak", "iron", "linen"]
    elif isinstance(materials, str):
        mat_list = [tok.strip() for tok in materials.split(",") if tok.strip()]
    else:
        mat_list = [str(m).strip() for m in materials]
    if len(mat_list) > 3:
        raise ValueError(f"look_lab: at most 3 materials supported (got {len(mat_list)})")

    subject_asset: Asset | None = None
    subject_name = "probe"
    if subject is not None:
        spath = Path(subject)
        subject_asset = _load_subject_asset(spath, seed)
        subject_name = str(spath)

    raw_out = _run_look_lab(
        json.dumps(cell_specs),
        rows,
        cols,
        col_headers=col_headers,
        row_headers=row_headers,
        materials=mat_list,
        subject_asset=subject_asset,
        cell_px=int(cell_px),
        seed=int(seed),
    )

    target_dir = Path(out_dir) if out_dir is not None else Path.cwd() / "out" / "look_lab"
    target_dir.mkdir(parents=True, exist_ok=True)
    png_path = target_dir / "look_lab.png"
    json_path = target_dir / "look_lab.json"
    png_path.write_bytes(raw_out["png"])

    cells_data = json.loads(raw_out["cells_json"])
    payload: dict[str, Any] = {
        "ok": True,
        "subject": subject_name,
        "materials": mat_list,
        "layout": {
            "rows": rows,
            "cols": cols,
            "cell_px": int(cell_px),
            **({"axes": axes_meta} if axes_meta is not None else {}),
        },
        "cells": cells_data,
        "files": {
            "png": str(png_path),
            "json": str(json_path),
        },
        "timings_ms": {
            "total": round(float(raw_out["total_ms"]), 4),
        },
    }
    json_path.write_text(json.dumps(_stamp(payload), indent=2) + "\n", encoding="utf-8")
    return payload


_TOKEN_RE = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")


def _query_tokens(text: str) -> list[str]:
    seen: set[str] = set()
    out: list[str] = []
    for raw in _TOKEN_RE.findall(text.lower()):
        if raw not in seen:
            seen.add(raw)
            out.append(raw)
    return out


def _score_look_entry(entry: Mapping[str, Any], tokens: list[str]) -> tuple[int, float]:
    name_l = str(entry.get("name") or "").lower()
    name_parts = set(re.split(r"[-_\s]+", name_l))
    labels_l = [str(lb).lower() for lb in (entry.get("labels") or [])]
    label_parts: set[str] = set()
    for lb in labels_l:
        label_parts.add(lb)
        label_parts.update(re.split(r"[-_\s]+", lb))
    desc_l = str(entry.get("description") or "").lower()
    good_l = str(entry.get("good_for") or "").lower()
    desc_words = set(re.findall(r"[a-z0-9]+", desc_l))
    good_words = set(re.findall(r"[a-z0-9]+", good_l))

    matched = 0
    score = 0.0
    for tok in tokens:
        sub_toks = [t for t in tok.split("-") if t]
        tok_score = 0.0
        if tok == name_l:
            tok_score = max(tok_score, 10.0)
        elif tok in name_parts or (len(tok) >= 3 and tok in name_l):
            tok_score = max(tok_score, 7.0)

        if tok in labels_l:
            tok_score = max(tok_score, 6.0)
        elif tok in label_parts or any(tok in lb for lb in labels_l if len(tok) >= 3):
            tok_score = max(tok_score, 4.5)
        elif len(sub_toks) > 1 and all(st in label_parts for st in sub_toks):
            tok_score = max(tok_score, 5.0)

        if tok in desc_words or (len(tok) >= 3 and tok in desc_l):
            tok_score = max(tok_score, 2.5)
        if tok in good_words or (len(tok) >= 3 and tok in good_l):
            tok_score = max(tok_score, 2.0)

        if tok_score > 0.0:
            matched += 1
            score += tok_score
    return matched, score


def list_looks(
    query: str | None = None,
    *,
    looks_dir: str | Path | None = None,
    out_dir: str | Path | None = None,
    materials: Sequence[str] | str | None = None,
    render_sheet: bool = True,
) -> dict[str, Any]:
    """List or search catalogue looks (and optional `--looks-dir` account looks) with a probe contact sheet."""
    entries = load_catalogue(looks_dir=looks_dir)
    tokens = _query_tokens(query or "") if query else []

    if tokens:
        scored: list[tuple[int, float, int, dict[str, Any]]] = []
        for idx, entry in enumerate(entries):
            m, s = _score_look_entry(entry, tokens)
            if m > 0:
                scored.append((-m, -s, idx, entry))
        scored.sort(key=lambda item: (item[0], item[1], item[2]))
        matched = [item[3] for item in scored]
    else:
        matched = entries

    contact_sheet_png: str | None = None
    files_out: dict[str, str] = {}
    if render_sheet and matched:
        sheet_dir = Path(out_dir) if out_dir is not None else Path.cwd() / "out" / "looks"
        lab_specs = [
            {
                "label": f"{e['name']} (own)" if e.get("own") else e["name"],
                "preset": e["preset"],
                **e["dials"],
            }
            for e in matched[:LOOK_LAB_MAX_CELLS]
        ]
        lab_res = run_look_lab(
            looks=lab_specs,
            materials=materials,
            out_dir=sheet_dir,
            looks_dir=looks_dir,
        )
        contact_sheet_png = lab_res["files"]["png"]
        files_out = dict(lab_res["files"])
        # Keep measured values fresh from the rendered probe cells when entry didn't record them
        for entry, cell in zip(matched, lab_res["cells"]):
            if entry.get("look_measured") is None:
                entry["look_measured"] = cell["look_measured"]

    public_entries = [
        {
            "name": e["name"],
            "labels": list(e["labels"]),
            "description": e["description"],
            "good_for": e["good_for"],
            "own": bool(e["own"]),
            "preset": e["preset"],
            "dials": dict(e["dials"]),
            "look_measured": e["look_measured"],
            "pictures": dict(e.get("pictures") or {}),
        }
        for e in matched
    ]

    result: dict[str, Any] = {
        "ok": True,
        "query": query or "",
        "count": len(public_entries),
        "looks": public_entries,
        "contact_sheet": contact_sheet_png,
        "files": files_out,
    }
    return _stamp(result)


