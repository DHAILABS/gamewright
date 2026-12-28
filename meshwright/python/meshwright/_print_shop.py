"""Slice 29b: the print shop. A shop's catalogue (a versioned JSON profile), offers chosen with
``process="shop:<offer id>"``, a quote at once, the order block a shop acts on, fits and holes
turned into clearances for the chosen material.

The profile (format ``meshwright.print_shop``, version 1) is found, in order: ``shop=`` (a path, a
dict, or ``"example"``), ``print_shop.json`` beside the script, the example profile shipped with
the engine (``_print_shops/example.json``, whose prices are examples and say so in every report).
The engine never promises strength, heat or food safety: those are the shop's own words.
"""

from __future__ import annotations

import hashlib
import json
from decimal import ROUND_HALF_UP, Decimal
from pathlib import Path
from typing import Any, Mapping, Sequence

FORMAT = "meshwright.print_shop"
FORMAT_VERSION = 1
FILE_NAME = "print_shop.json"
LIBRARY_KIND = "print_shop"
EXAMPLE_PATH = Path(__file__).with_name("_print_shops") / "example.json"

PROCESSES = ("resin", "resin_fine", "nylon", "fdm", "metal", "micro")
FIT_KINDS = ("slip", "press", "hinge_in_place", "snap")
FINISH_LOOKS = ("matte", "satin", "gloss", "grainy")
# Fit clearances (mm) when no shop offer gives them: a starting point per process, like slice 29's
# limits. Printed parts come out a little large, so even a press fit has a small clearance.
PROCESS_FITS: dict[str, dict[str, float]] = {
    "fdm": {"slip": 0.3, "press": 0.1, "hinge_in_place": 0.5, "snap": 0.25},
    "resin": {"slip": 0.15, "press": 0.05, "hinge_in_place": 0.3, "snap": 0.1},
    "resin_fine": {"slip": 0.1, "press": 0.03, "hinge_in_place": 0.2, "snap": 0.08},
    "nylon": {"slip": 0.4, "press": 0.15, "hinge_in_place": 0.6, "snap": 0.3},
    "metal": {"slip": 0.4, "press": 0.15, "hinge_in_place": 0.6, "snap": 0.3},
    "micro": {"slip": 0.004, "press": 0.001, "hinge_in_place": 0.008, "snap": 0.003},
}
PROCESS_HOLE_COMP: dict[str, float] = {"fdm": 0.2, "resin": 0.05, "resin_fine": 0.03, "nylon": 0.1, "metal": 0.1, "micro": 0.001}
PROCESS_LAYER: dict[str, float] = {"fdm": 0.2, "resin": 0.05, "resin_fine": 0.025, "nylon": 0.1, "metal": 0.05, "micro": 0.001}
PROCESS_FINISH: dict[str, str] = {"fdm": "matte", "resin": "satin", "resin_fine": "satin", "nylon": "grainy", "metal": "grainy", "micro": "satin"}
PROCESS_COLOUR: dict[str, str] = {"fdm": "#d9d6cf", "resin": "#8f9296", "resin_fine": "#8f9296", "nylon": "#c9c6bd", "metal": "#9a9ca0", "micro": "#b0b4b8"}


class ShopError(ValueError):
    """A shop profile that cannot be read, found or used."""


# ---------------------------------------------------------------------------------------------
# The profile
# ---------------------------------------------------------------------------------------------


def _num(v: Any, where: str, *, minimum: float = 0.0, allow_zero: bool = True) -> float:
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise ShopError(f"print shop: {where} must be a number, got {v!r}")
    f = float(v)
    if f != f or f < minimum or (not allow_zero and f == 0.0):
        raise ShopError(f"print shop: {where} must be {'above' if not allow_zero else 'at least'} {minimum}, got {v!r}")
    return f


def _hex(v: Any, where: str) -> str:
    s = str(v).strip().lstrip("#")
    if len(s) != 6 or any(c not in "0123456789abcdefABCDEF" for c in s):
        raise ShopError(f"print shop: {where} must be a colour '#rrggbb', got {v!r}")
    return "#" + s.lower()


def validate(profile: Any, source: str = "profile") -> dict[str, Any]:
    """Check a shop profile and return it with defaults filled in (a new dict)."""
    if not isinstance(profile, Mapping):
        raise ShopError(f"print shop: {source} must be a JSON object")
    if profile.get("format") != FORMAT:
        raise ShopError(f"print shop: {source}: format must be {FORMAT!r}")
    ver = profile.get("version")
    if not isinstance(ver, int) or ver < 1 or ver > FORMAT_VERSION:
        raise ShopError(f"print shop: {source}: version {ver!r} is not one this engine reads (1 to {FORMAT_VERSION})")
    cur = profile.get("currency")
    if not isinstance(cur, str) or not (3 <= len(cur.strip()) <= 4):
        raise ShopError(f"print shop: {source}: currency must be a code such as 'EUR' or 'NOK'")
    offers = profile.get("offers")
    if not isinstance(offers, list) or not offers:
        raise ShopError(f"print shop: {source}: offers must be a non-empty list")
    out = dict(profile)
    out["name"] = str(profile.get("name") or "shop")
    out["example_prices"] = bool(profile.get("example_prices", False))
    seen: set[str] = set()
    clean: list[dict[str, Any]] = []
    for i, o in enumerate(offers):
        if not isinstance(o, Mapping):
            raise ShopError(f"print shop: {source}: offer {i} must be an object")
        oid = o.get("id")
        if not isinstance(oid, str) or not oid.strip():
            raise ShopError(f"print shop: {source}: offer {i} needs an id")
        if oid in seen:
            raise ShopError(f"print shop: {source}: offer id {oid!r} is given twice")
        seen.add(oid)
        w = f"offer {oid!r}"
        proc = o.get("process")
        if proc not in PROCESSES:
            raise ShopError(f"print shop: {w}: process must be one of {', '.join(PROCESSES)}, got {proc!r}")
        c = dict(o)
        c["material"] = str(o.get("material") or oid)
        c["density_g_cm3"] = _num(o.get("density_g_cm3", 1.0), f"{w} density_g_cm3", allow_zero=False)
        lim = o.get("limits_mm") or {}
        if not isinstance(lim, Mapping):
            raise ShopError(f"print shop: {w}: limits_mm must be an object")
        lc: dict[str, Any] = {}
        for k in ("min_wall", "min_detail", "min_gap", "min_hole"):
            if k in lim:
                lc[k] = _num(lim[k], f"{w} limits_mm.{k}", allow_zero=False)
        if "max_size" in lim:
            ms = lim["max_size"]
            if not isinstance(ms, Sequence) or len(ms) != 3:
                raise ShopError(f"print shop: {w}: limits_mm.max_size must be three numbers (mm)")
            lc["max_size"] = [_num(x, f"{w} limits_mm.max_size", allow_zero=False) for x in ms]
        c["limits_mm"] = lc
        tol = o.get("tolerance", {})
        if isinstance(tol, (int, float)) and not isinstance(tol, bool):
            tol = {"mm": tol}
        if not isinstance(tol, Mapping):
            raise ShopError(f"print shop: {w}: tolerance must be an object such as {{'mm': 0.2, 'percent': 0.3}}")
        c["tolerance"] = {k: _num(tol[k], f"{w} tolerance.{k}") for k in ("mm", "percent") if k in tol}
        fits = o.get("fits_mm") or {}
        if not isinstance(fits, Mapping):
            raise ShopError(f"print shop: {w}: fits_mm must be an object")
        for k in fits:
            if k not in FIT_KINDS:
                raise ShopError(f"print shop: {w}: fits_mm.{k} is not a fit; fits are {', '.join(FIT_KINDS)}")
        c["fits_mm"] = {k: _num(v, f"{w} fits_mm.{k}") for k, v in fits.items()}
        for k in ("hole_compensation_mm", "layer_mm", "support_fill"):
            if k in o:
                c[k] = _num(o[k], f"{w} {k}")
        fill = o.get("fill")
        if fill is not None:
            if not isinstance(fill, Mapping):
                raise ShopError(f"print shop: {w}: fill must be an object such as {{'shell_mm': 1.2, 'infill': 0.2}}")
            c["fill"] = {"shell_mm": _num(fill.get("shell_mm", 0.0), f"{w} fill.shell_mm"), "infill": _num(fill.get("infill", 1.0), f"{w} fill.infill")}
            if c["fill"]["infill"] > 1.0:
                raise ShopError(f"print shop: {w}: fill.infill is a fraction from 0 to 1")
        cols = o.get("colours", o.get("colors")) or {}
        if isinstance(cols, list):
            cols = {str(x): PROCESS_COLOUR[proc] for x in cols}
        if not isinstance(cols, Mapping):
            raise ShopError(f"print shop: {w}: colours must map names to '#rrggbb'")
        c["colours"] = {str(k): _hex(v, f"{w} colours.{k}") for k, v in cols.items()}
        fin = o.get("finishes") or {"standard": PROCESS_FINISH[proc]}
        if isinstance(fin, list):
            fin = {str(x): PROCESS_FINISH[proc] for x in fin}
        if not isinstance(fin, Mapping):
            raise ShopError(f"print shop: {w}: finishes must map names to a look ({', '.join(FINISH_LOOKS)})")
        for k, v in fin.items():
            if v not in FINISH_LOOKS:
                raise ShopError(f"print shop: {w}: finish {k!r} looks {v!r}; looks are {', '.join(FINISH_LOOKS)}")
        c["finishes"] = dict(fin)
        price = o.get("price")
        if price is not None:
            if not isinstance(price, Mapping):
                raise ShopError(f"print shop: {w}: price must be an object")
            pc = {}
            for k in ("per_cm3", "per_print", "minimum", "per_box_cm3", "support_per_cm3", "round"):
                if k in price:
                    pc[k] = _num(price[k], f"{w} price.{k}")
            if "round" in pc and pc["round"] == 0.0:
                raise ShopError(f"print shop: {w}: price.round must be above 0 (0.01 for cents)")
            c["price"] = pc
        c["colour_printing"] = bool(o.get("colour_printing", False))
        notes = o.get("notes") or {}
        if isinstance(notes, str):
            notes = {"notes": notes}
        c["notes"] = {str(k): str(v) for k, v in dict(notes).items()}
        clean.append(c)
    out["offers"] = clean
    return out


_CACHE: dict[str, tuple[float, dict[str, Any]]] = {}


def load(path: str | Path) -> dict[str, Any]:
    p = Path(path)
    if p.is_dir():
        p = p / FILE_NAME
    if not p.is_file():
        raise ShopError(f"print shop: profile {str(path)!r} not found")
    key = str(p.resolve())
    mtime = p.stat().st_mtime
    hit = _CACHE.get(key)
    if hit is not None and hit[0] == mtime:
        return hit[1]
    try:
        data = json.loads(p.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise ShopError(f"print shop: {p.name} is not JSON: {exc}") from exc
    prof = validate(data, p.name)
    _CACHE[key] = (mtime, prof)
    return prof


def _script_dir() -> Path | None:
    import meshwright as mw

    d = getattr(mw, "_SCRIPT_DIR", None)
    return Path(d) if d is not None else None


def find(shop: Any = None, script_dir: Path | None = None) -> tuple[dict[str, Any], str]:
    """The profile in force and where it came from (``script_dir``: the script's folder)."""
    if script_dir is None:
        script_dir = _script_dir()
    if isinstance(shop, Mapping):
        return validate(shop, "shop"), "given"
    if isinstance(shop, str) and shop.strip():
        s = shop.strip()
        if s == "example":
            return load(EXAMPLE_PATH), "example"
        if s.startswith("{"):
            try:
                return validate(json.loads(s), "shop"), "given"
            except json.JSONDecodeError as exc:
                raise ShopError(f"print shop: shop is not JSON: {exc}") from exc
        p = Path(s)
        sd = script_dir
        if not p.is_absolute() and not p.exists() and sd is not None:
            p = sd / p
        return load(p), str(p.name)
    sd = script_dir
    if sd is not None and (sd / FILE_NAME).is_file():
        return load(sd / FILE_NAME), FILE_NAME
    return load(EXAMPLE_PATH), "example"


def offer(profile: Mapping[str, Any], oid: str) -> dict[str, Any]:
    for o in profile["offers"]:
        if o["id"] == oid:
            return o
    ids = ", ".join(o["id"] for o in profile["offers"])
    raise ShopError(f"print shop: no offer {oid!r} in {profile['name']!r}; offers are {ids}")


def tolerance_mm(off: Mapping[str, Any], size_mm: float = 0.0) -> float:
    t = off.get("tolerance") or {}
    return max(float(t.get("mm", 0.0)), float(t.get("percent", 0.0)) * 0.01 * size_mm)


# ---------------------------------------------------------------------------------------------
# Fits and holes in scripts
# ---------------------------------------------------------------------------------------------


def _names(x: Any, what: str) -> list[str]:
    if isinstance(x, str):
        return [x]
    if isinstance(x, (list, tuple)):
        out: list[str] = []
        for y in x:
            out.extend(_names(y, what))
        return out
    n = getattr(x, "name", None)
    if isinstance(n, str) and n:
        return [n]
    raise ValueError(f"fit: {what} must be a named part or group (or its name), got {type(x).__name__}")


class Fit(dict):
    """``mw.fit(kind, a, b)``: how part (or group) ``a`` fits ``b`` when printed. ``a`` is cut back
    by the chosen material's clearance where it meets ``b``."""

    def __repr__(self) -> str:
        return f"mw.fit({self['kind']!r}, {self['a']!r}, {self['b']!r})"


class Hole(dict):
    """``mw.hole(diameter_mm, at=..., axis=...)``: a round hole printed true to size."""

    def __repr__(self) -> str:
        return f"mw.hole({self['diameter_mm']!r}, at={self['at']!r}, axis={self['axis']!r})"


def fit(kind: str, a: Any, b: Any, *, clearance_mm: float | None = None) -> Fit:
    """A fit between two parts for printing: ``"slip"`` (a lid that slips on), ``"press"`` (a pin
    that presses in), ``"hinge_in_place"`` (printed assembled, with its gap) or ``"snap"``.

    Pass it to ``mw.asset(...)`` beside the parts (like ``mw.allow``) or in ``mw.print(fits=[...])``.
    The print cuts ``a`` back from ``b`` by the offer's clearance (``clearance_mm=`` overrides it)
    and reports the clearance built. The glb is not changed.
    """
    k = str(kind).strip().lower().replace(" ", "_").replace("-", "_")
    if k == "hinge":
        k = "hinge_in_place"
    if k not in FIT_KINDS:
        raise ValueError(f"fit: unknown kind {kind!r}; fits are {', '.join(FIT_KINDS)}")
    out = Fit(kind=k, a=_names(a, "a"), b=_names(b, "b"))
    if clearance_mm is not None:
        out["clearance_mm"] = _num(clearance_mm, "fit clearance_mm")
    return out


_DIRS = {
    "up": (0.0, 1.0, 0.0), "down": (0.0, -1.0, 0.0), "front": (0.0, 0.0, 1.0), "back": (0.0, 0.0, -1.0),
    "left": (1.0, 0.0, 0.0), "right": (-1.0, 0.0, 0.0),
}


def hole(diameter_mm: float, *, at: Any, axis: Any = "up", part: Any = None, depth_mm: float | None = None) -> Hole:
    """A round hole that must come out ``diameter_mm`` across in the print (a 2 mm centre hole for
    a pin). ``at``: a point on its axis in the model's metres; ``axis``: a named direction ('up',
    'front', 'left') or a vector. It is cut through ``part`` (all of it along the axis, or
    ``depth_mm`` from ``at``) at the diameter plus the offer's compensation, and the report says
    what was applied and what was measured. The glb is not changed.
    """
    d = _num(diameter_mm, "hole diameter_mm", allow_zero=False)
    pt = at
    if hasattr(pt, "x") and hasattr(pt, "y") and hasattr(pt, "z"):
        pt = (pt.x, pt.y, pt.z)
    if not isinstance(pt, Sequence) or len(pt) != 3:
        raise ValueError("hole: at must be a point (x, y, z) in metres")
    if isinstance(axis, str):
        ax = _DIRS.get(axis.strip().lower())
        if ax is None:
            raise ValueError(f"hole: unknown axis {axis!r}; use up, down, front, back, left, right or a vector")
    else:
        ax = tuple(float(x) for x in axis)
        if len(ax) != 3 or sum(x * x for x in ax) == 0.0:
            raise ValueError("hole: axis must be a named direction or a non-zero vector")
    out = Hole(diameter_mm=d, at=[float(x) for x in pt], axis=[float(x) for x in ax])
    if part is not None:
        out["part"] = _names(part, "part")
    if depth_mm is not None:
        out["depth_mm"] = _num(depth_mm, "hole depth_mm", allow_zero=False)
    return out


# ---------------------------------------------------------------------------------------------
# From print options to the core's options
# ---------------------------------------------------------------------------------------------

# Keys only Python reads (taken out before the core sees the options).
PY_KEYS = ("shop", "colour", "color", "finish", "text_relief", "relief")


def resolve(opts: dict[str, Any], script_dir: Path | None = None) -> tuple[dict[str, Any], dict[str, Any] | None]:
    """Turn ``process="shop:<id>"``, colour, finish, fits and holes into the core's options.
    Returns (options for the core, the shop context or None)."""
    core = {k: v for k, v in opts.items() if k not in PY_KEYS}
    proc = str(opts.get("process") or "resin")
    ctx: dict[str, Any] | None = None
    off: dict[str, Any] | None = None
    if proc.strip().lower().startswith("shop:"):
        oid = proc.split(":", 1)[1].strip()
        prof, src = find(opts.get("shop"), script_dir)
        off = offer(prof, oid)
        core["process"] = off["process"]
        for k, v in off["limits_mm"].items():
            if k != "max_size" and k not in opts:
                core[k] = v
        colours = off["colours"] or {"natural": PROCESS_COLOUR[off["process"]]}
        colour = opts.get("colour", opts.get("color"))
        if colour is None:
            colour = next(iter(colours))
        if colour not in colours:
            raise ShopError(f"print shop: offer {oid!r} has no colour {colour!r}; colours are {', '.join(colours)}")
        finish = opts.get("finish")
        if finish is None:
            finish = next(iter(off["finishes"]))
        if finish not in off["finishes"]:
            raise ShopError(f"print shop: offer {oid!r} has no finish {finish!r}; finishes are {', '.join(off['finishes'])}")
        ctx = {"profile": prof, "source": src, "offer": off, "colour": colour, "rgb": colours[colour], "finish": finish}
    elif opts.get("colour", opts.get("color")) is not None or opts.get("finish") is not None:
        raise ShopError("print: colour and finish come from a shop offer; use process='shop:<offer id>'")
    base = str(core.get("process") or "resin").strip().lower()
    base = {"sla": "resin", "dlp": "resin", "sls": "nylon", "mjf": "nylon", "pa12": "nylon", "pla": "fdm", "filament": "fdm", "steel": "metal"}.get(base, base)
    # Fits: each kind's clearance for this material.
    fits = core.get("fits")
    if fits:
        table = dict(PROCESS_FITS.get(base, PROCESS_FITS["resin"]))
        tol = 0.0
        if off is not None:
            table.update(off["fits_mm"])
            tol = tolerance_mm(off)
        out = []
        for f in fits:
            f = dict(f)
            if "clearance_mm" not in f:
                f["clearance_mm"] = table[f["kind"]] if f["kind"] in table else max(tol, 0.0)
            out.append(f)
        core["fits"] = out
    holes = core.get("holes")
    if holes:
        comp = off.get("hole_compensation_mm") if off is not None else None
        if comp is None:
            comp = PROCESS_HOLE_COMP.get(base, 0.05)
        core["holes"] = [dict(h, compensation_mm=h.get("compensation_mm", comp)) for h in holes]
    # Relief: painted detail becomes relief through a shop offer (or relief=True); text decals
    # are raised by text_relief (mm, negative cuts them), by default the height that works.
    want = opts.get("relief")
    materials = bool(want) if want is not None else ctx is not None
    text = opts.get("text_relief")
    if text is None and materials:
        text = "auto"
    if materials or text is not None:
        core["relief"] = {"materials": materials, "text_mm": text, "colour": bool(off and off["colour_printing"])}
    # The preview's material.
    finish_look = (off["finishes"][ctx["finish"]] if ctx else PROCESS_FINISH.get(base, "matte"))
    layer = (off.get("layer_mm") if off is not None else None) or PROCESS_LAYER.get(base, 0.1)
    rgb = ctx["rgb"] if ctx else PROCESS_COLOUR.get(base, "#b2b2b2")
    label = f"{off['material']} {ctx['colour']} {ctx['finish']}" if ctx else f"{base} (no shop offer)"
    core["preview"] = {"rgb": rgb, "finish": finish_look, "layer_mm": layer, "label": label}
    return core, ctx


# ---------------------------------------------------------------------------------------------
# The quote and the order
# ---------------------------------------------------------------------------------------------


def _money(x: float, step: float) -> float:
    q = Decimal(str(step))
    v = (Decimal(repr(x)) / q).quantize(Decimal(1), rounding=ROUND_HALF_UP) * q
    return float(v.quantize(Decimal("0.01"), rounding=ROUND_HALF_UP))


def quote(prep: Mapping[str, Any], off: Mapping[str, Any], profile: Mapping[str, Any]) -> dict[str, Any] | None:
    """``report["print"]["quote"]``: material volume (shell and infill, or solid), support, size
    and price with its parts, in the offer's currency."""
    price = off.get("price")
    if not price:
        return None
    vol = float(prep.get("volume_mm3", 0.0))
    area = float(prep.get("area_mm2", 0.0))
    fill = off.get("fill")
    if fill:
        shell = min(vol, area * fill["shell_mm"])
        mat = shell + fill["infill"] * max(0.0, vol - shell)
        how = f"shell {fill['shell_mm']} mm (surface area x shell, at most the volume) plus {round(fill['infill'] * 100)}% infill of the rest"
    else:
        mat = vol
        how = "solid" + (" (hollowed)" if prep.get("hollow") else "")
    sup = prep.get("support") or {}
    sfill = float(off.get("support_fill", 0.0)) if prep.get("supports") else 0.0
    sup_mm3 = float(sup.get("column_volume_mm3", 0.0)) * sfill
    size = [float(x) for x in prep.get("size_mm", [0, 0, 0])]
    box_cm3 = size[0] * size[1] * size[2] / 1000.0
    step = float(price.get("round", 0.01))
    per = float(price.get("per_cm3", 0.0))
    sper = float(price.get("support_per_cm3", per))
    parts = []
    m_cost = mat / 1000.0 * per
    parts.append({"item": "material", "cm3": round(mat / 1000.0, 4), "per_cm3": per, "amount": round(m_cost, 4)})
    s_cost = sup_mm3 / 1000.0 * sper
    if sup_mm3 > 0.0:
        parts.append({"item": "supports", "cm3": round(sup_mm3 / 1000.0, 4), "per_cm3": sper, "amount": round(s_cost, 4)})
    b_cost = 0.0
    if price.get("per_box_cm3"):
        b_cost = box_cm3 * float(price["per_box_cm3"])
        parts.append({"item": "bounding box", "cm3": round(box_cm3, 4), "per_cm3": price["per_box_cm3"], "amount": round(b_cost, 4)})
    p_cost = float(price.get("per_print", 0.0))
    if p_cost:
        parts.append({"item": "per print", "amount": p_cost})
    subtotal = m_cost + s_cost + b_cost + p_cost
    minimum = float(price.get("minimum", 0.0))
    total = max(subtotal, minimum)
    q: dict[str, Any] = {
        "currency": profile["currency"],
        "price": _money(total, step),
        "subtotal": round(subtotal, 4),
        "minimum": minimum,
        "minimum_applied": subtotal < minimum,
        "rounded_to": step,
        "parts": parts,
        "material_cm3": round(mat / 1000.0, 4),
        "material_method": how,
        "solid_cm3": round(vol / 1000.0, 4),
        "support_cm3": round(sup_mm3 / 1000.0, 4),
        "support_method": (f"{round(sfill * 100)}% of the support columns' volume (report['print']['support'])" if sfill else "none: this process needs no supports"),
        "size_mm": [round(x, 2) for x in size],
        "mass_g": round((mat + sup_mm3) / 1000.0 * off["density_g_cm3"], 3),
        "quantity": 1,
    }
    if profile.get("example_prices"):
        q["example_prices"] = True
        q["note"] = "example prices: not a real shop's"
    return q


def _sha256(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def finish(prep: dict[str, Any], ctx: dict[str, Any] | None, files: Mapping[str, str]) -> None:
    """Add the shop's numbers to ``report["print"]``: the offer, mass in its material, size
    against its build volume, the quote and the order block."""
    if ctx is None:
        return
    from meshwright import __version__

    off, prof = ctx["offer"], ctx["profile"]
    size = [float(x) for x in prep.get("size_mm", [0, 0, 0])]
    prep["shop"] = {
        "name": prof["name"],
        "title": prof.get("title"),
        "profile": ctx["source"],
        "example_prices": prof.get("example_prices", False),
        "offer": off["id"],
        "offer_title": off.get("title"),
        "process": off["process"],
        "material": off["material"],
        "colour": ctx["colour"],
        "colour_rgb": ctx["rgb"],
        "finish": ctx["finish"],
        "finish_look": off["finishes"][ctx["finish"]],
        "tolerance_mm": round(tolerance_mm(off, max(size) if size else 0.0), 4),
        "layer_mm": off.get("layer_mm"),
        "colour_printing": off["colour_printing"],
        "notes": off["notes"],
        "notes_are": "the shop's own words; the engine promises nothing about strength, heat or food contact",
    }
    prep["material"] = off["material"]
    prep["density_g_cm3"] = off["density_g_cm3"]
    vol = float(prep.get("volume_mm3", 0.0))
    prep["mass_g"] = round(vol / 1000.0 * off["density_g_cm3"], 6)
    warns = prep.setdefault("warnings", [])
    mx = off["limits_mm"].get("max_size")
    if mx:
        objs = prep.get("objects") or []
        too_big = []
        for o in objs:
            s = sorted(float(x) for x in o.get("size", [0, 0, 0]))
            if prep.get("unit") == "micron":
                s = [x / 1000.0 for x in s]
            if any(a > b + 1e-9 for a, b in zip(s, sorted(mx))):
                too_big.append(o.get("name"))
        if too_big:
            warns.append({
                "code": "print_too_big",
                "class": "print",
                "advice": False,
                "message": f"print: {', '.join(map(str, too_big))} will not fit the {off['id']} build volume {' x '.join(f'{x:g}' for x in mx)} mm; print smaller or split it",
                "parts": too_big,
            })
    q = quote(prep, off, prof)
    if q is not None:
        prep["quote"] = q
    defects = sorted({w.get("code") for w in warns if not w.get("advice")})
    order_files = []
    for _, path in sorted(files.items()):
        order_files.append({"name": Path(path).name, "sha256": _sha256(path), "bytes": Path(path).stat().st_size})
    prep["order"] = {
        "format": "meshwright.print_order",
        "version": 1,
        "files": order_files,
        "unit": prep.get("unit"),
        "size": prep.get("size"),
        "size_mm": [round(x, 3) for x in size],
        "objects": len(prep.get("objects") or []),
        "shop": prof["name"],
        "offer": off["id"],
        "process": off["process"],
        "material": off["material"],
        "colour": ctx["colour"],
        "finish": ctx["finish"],
        "quantity": 1,
        "quote": ({k: q[k] for k in ("currency", "price", "material_cm3", "support_cm3", "mass_g")} | ({"example_prices": True} if q.get("example_prices") else {})) if q else None,
        "engine": __version__,
        "checks": {"printable": not defects, "problems": defects},
    }
