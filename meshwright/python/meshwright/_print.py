"""Slice 29: printing through a print service (3MF, STL, OBJ with MTL).

``mw.print(...)`` gives an asset its print settings (``mw.asset(..., print=mw.print(...))``); the
command line (``--print 3mf --height-mm 32 ...``), the worker (``--print`` and ``--print-options``)
and MCP (``build(..., print=...)``) pass the same keys, which win over the script's.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Mapping

from meshwright import _core

# Keys mw.print and --print-options take (the Rust core validates values).
KEYS = (
    "format",
    "height_mm",
    "scale",
    "unit",
    "process",
    "min_wall",
    "min_detail",
    "min_gap",
    "min_hole",
    "clip",
    "time",
    "base",
    "hollow",
    "drain_holes",
    "drain_hole_mm",
    "colours",
    "thicken",
    "resolution_mm",
    "morphs",
    # Slice 29d (addition): False always prints on the grid.
    "exact",
    "separate",
    # Slice 39c, round 2 (addition): the face of each printed object that goes on the bed.
    "down",
    # Slice 29b (additions): a shop's offer and its choices, fits, holes and relief.
    "shop",
    "colour",
    "color",
    "finish",
    "fits",
    "holes",
    "relief",
    "text_relief",
)


class PrintOptions(dict):
    """Print settings: a dict of ``mw.print`` keys, plus a pose (``mw.pose(...)``) if given."""

    pose: Any = None

    def __repr__(self) -> str:
        extra = ", pose=..." if self.pose is not None else ""
        return f"mw.print({', '.join(f'{k}={v!r}' for k, v in self.items())}{extra})"


def print_options(
    format: str | list[str] | None = None,
    *,
    height_mm: float | None = None,
    scale: str | float | None = None,
    unit: str | None = None,
    process: str | None = None,
    pose: Any = None,
    clip: str | None = None,
    time: float | None = None,
    morphs: Mapping[str, float] | None = None,
    base: str | None = None,
    hollow: float | None = None,
    drain_holes: int | None = None,
    drain_hole_mm: float | None = None,
    colours: bool | int | None = None,
    colors: bool | int | None = None,
    min_wall: float | None = None,
    min_detail: float | None = None,
    min_gap: float | None = None,
    min_hole: float | None = None,
    thicken: bool | None = None,
    resolution_mm: float | None = None,
    exact: bool | None = None,
    separate: bool | None = None,
    down: str | Mapping[str, str] | None = None,
    shop: Any = None,
    colour: str | None = None,
    color: str | None = None,
    finish: str | None = None,
    fits: list[Any] | None = None,
    holes: list[Any] | None = None,
    relief: bool | None = None,
    text_relief: float | None = None,
) -> PrintOptions:
    """Print settings for ``mw.asset(..., print=mw.print(...))``.

    ``format``: '3mf', 'stl', 'obj' or a list (default 3MF and STL). ``height_mm=32`` (the model's
    height), ``scale='1:56'`` or real size (default). ``unit``: 'millimeter' or 'micron'.
    ``process``: 'resin', 'resin_fine', 'nylon', 'fdm', 'metal' or 'micro'; ``min_wall=`` etc.
    replace its limits (mm). ``pose=mw.pose(...)`` or ``clip='strike', time=0.4``; ``morphs=``.
    ``base``: 'round25', 'round32', 'round40' or 'square25'. ``hollow=1.2`` (wall, mm) with
    ``drain_holes=2``. ``colours=True`` (each part's colour) or a number to merge to.
    Slice 29b: ``process='shop:pla'`` takes an offer from a shop profile (``shop=`` a path, else
    ``print_shop.json`` beside the script, else the example shop), with ``colour=`` and ``finish=``
    from its lists; ``fits=[mw.fit(...)]``, ``holes=[mw.hole(...)]``; ``relief=`` turns painted
    detail into relief (on by default through a shop); ``text_relief=`` raises text (mm, < 0 cuts).
    Slice 29d: a model whose parts are already closed solids that neither overlap nor touch prints
    its own triangles (``report["print"]["method"] == "exact"``); ``exact=False`` forces the grid.
    ``separate=True``: each top-level part or group given to ``mw.asset`` prints as its own object
    (no joints needed), laid out side by side, with one STL more per object (``files["stl:<name>"]``).
    Slice 39c, round 2: ``down="top"`` turns every printed object so that face lies on the bed;
    ``down={"lid": "top"}`` turns one object (faces: bottom, top, front, back, left, right).
    """
    if colour is None and color is not None:
        colour = color
    if height_mm is not None and scale is not None:
        raise ValueError("print: give height_mm or scale, not both")
    if pose is not None and clip is not None:
        raise ValueError("print: give pose or clip, not both")
    if colours is None and colors is not None:
        colours = colors
    raw = {
        "format": format,
        "height_mm": height_mm,
        "scale": scale,
        "unit": unit,
        "process": process,
        "clip": clip,
        "time": time,
        "morphs": dict(morphs) if morphs is not None else None,
        "base": base,
        "hollow": hollow,
        "drain_holes": drain_holes,
        "drain_hole_mm": drain_hole_mm,
        "colours": colours,
        "min_wall": min_wall,
        "min_detail": min_detail,
        "min_gap": min_gap,
        "min_hole": min_hole,
        "thicken": thicken,
        "resolution_mm": resolution_mm,
        "exact": exact,
        "separate": separate,
        "down": dict(down) if isinstance(down, Mapping) else down,
        "shop": shop,
        "colour": colour,
        "finish": finish,
        "fits": [dict(f) for f in fits] if fits is not None else None,
        "holes": [dict(h) for h in holes] if holes is not None else None,
        "relief": relief,
        "text_relief": text_relief,
    }
    opts = PrintOptions({k: v for k, v in raw.items() if v is not None})
    opts.pose = pose
    # Validate now, so a bad value fails where the script wrote it.
    _core_check(opts)
    return opts


def _core_check(opts: PrintOptions) -> None:
    from meshwright._core import _print_check_options  # type: ignore[attr-defined]
    from meshwright._print_shop import resolve

    core, _ = resolve(dict(opts))
    _print_check_options(json.dumps(core))


# Slice 29b: fits and holes given to mw.asset beside the parts (like mw.allow), per asset.
_FITS: list[tuple[Any, list[dict[str, Any]], list[dict[str, Any]]]] = []


def take_fits(parts: tuple[Any, ...]) -> tuple[tuple[Any, ...], list[dict[str, Any]], list[dict[str, Any]]]:
    """Called by ``mw.asset``: take ``mw.fit(...)`` and ``mw.hole(...)`` out of the parts."""
    from meshwright._print_shop import Fit, Hole

    fits = [dict(p) for p in parts if isinstance(p, Fit)]
    holes = [dict(p) for p in parts if isinstance(p, Hole)]
    if not fits and not holes:
        return parts, fits, holes
    return tuple(p for p in parts if not isinstance(p, (Fit, Hole))), fits, holes


def drilled_holes(asset: Any) -> list[dict[str, Any]]:
    """Slice 29c: the holes ``part.drill`` made, as hole records for the print: ``at`` where the hole
    enters, ``axis`` pointing out of the part (as ``mw.hole``'s does), the model diameter (the print
    scales it), ``made_by="drill"``."""
    get = getattr(asset, "_drilled_holes", None)
    if get is None:
        return []
    out: list[dict[str, Any]] = []
    for h in json.loads(get()):
        rec: dict[str, Any] = {
            "made_by": "drill",
            "model_diameter_m": h["diameter_m"],
            "diameter_mm": h["diameter_mm"],
            "at": h["at_m"],
            "axis": [-a for a in h["axis"]],
        }
        if h.get("part"):
            rec["part"] = [h["part"]]
        if h.get("depth_m") is not None:
            rec["depth_mm"] = h["depth_m"] * 1000.0
        out.append(rec)
    return out


def remember_fits(asset: Any, fits: list[dict[str, Any]], holes: list[dict[str, Any]]) -> None:
    if fits or holes:
        _FITS.append((asset, fits, holes))
        del _FITS[:-64]
    # The script's folder (where print_shop.json is looked for); the worker clears it later.
    import meshwright as mw

    d = getattr(mw, "_SCRIPT_DIR", None)
    if d is not None:
        _DIRS.append((asset, Path(d)))
        del _DIRS[:-64]


_DIRS: list[tuple[Any, Path]] = []


def dir_for(asset: Any) -> Path | None:
    for a, d in reversed(_DIRS):
        if a is asset:
            return d
    return None


def fits_for(asset: Any) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    for a, f, h in reversed(_FITS):
        if a is asset:
            return f, h
    return [], []


_ASSETS: list[tuple[Any, PrintOptions]] = []


def take_from_kwargs(kwargs: dict[str, Any]) -> PrintOptions | None:
    """Called by ``mw.asset``: remove ``print=`` from the keyword arguments."""
    p = kwargs.pop("print", None)
    if p is None:
        return None
    if isinstance(p, PrintOptions):
        return p
    if isinstance(p, Mapping):
        d = dict(p)
        pose = d.pop("pose", None)
        return print_options(**d, pose=pose)
    if isinstance(p, str):
        return print_options(p)
    raise TypeError(f"print: expected mw.print(...), a dict or a format name, got {type(p).__name__}")


def remember(asset: Any, opts: PrintOptions) -> None:
    _ASSETS.append((asset, opts))
    del _ASSETS[:-64]


def options_for(asset: Any) -> PrintOptions | None:
    for a, o in reversed(_ASSETS):
        if a is asset:
            return o
    return None


def parse_cli_options(fmt: str | None, raw: str | None) -> dict[str, Any] | None:
    """The worker's ``--print FORMATS`` and ``--print-options JSON`` (or a file holding it)."""
    if fmt is None and raw is None:
        return None
    opts: dict[str, Any] = {}
    if raw:
        p = Path(raw)
        text = p.read_text(encoding="utf-8") if not raw.lstrip().startswith("{") and p.is_file() else raw
        data = json.loads(text)
        if not isinstance(data, dict):
            raise ValueError("print: --print-options must be a JSON object")
        unknown = sorted(set(data) - set(KEYS) - {"formats", "colors"})
        if unknown:
            raise ValueError(f"print: unknown option(s) {', '.join(unknown)}; options are {', '.join(KEYS)}")
        opts.update(data)
    if fmt:
        opts["format"] = fmt
    return opts


def add_cli_args(build_p: Any) -> None:
    """`meshwright build`'s print flags (slice 29)."""
    g = build_p.add_argument_group("printing (slice 29)")
    g.add_argument("--print", dest="print_format", default=None, help="Write print files: 3mf, stl, obj, or a list such as 3mf,stl.")
    g.add_argument("--height-mm", type=float, default=None, help="The model's height in the print (mm).")
    g.add_argument("--scale", dest="print_scale", default=None, help="Print scale, such as 1:56 (default: real size).")
    g.add_argument("--unit", dest="print_unit", default=None, help="millimeter (default) or micron.")
    g.add_argument("--process", dest="print_process", default=None, help="resin, resin_fine, nylon, fdm, metal or micro.")
    g.add_argument("--base", dest="print_base", default=None, help="round25, round32, round40 or square25.")
    g.add_argument("--clip", dest="print_clip", default=None, help="Print posed at this clip (with --time).")
    g.add_argument("--time", dest="print_time", type=float, default=None, help="Seconds into --clip.")
    g.add_argument("--hollow", dest="print_hollow", type=float, default=None, help="Hollow with this wall (mm).")
    g.add_argument("--drain-holes", dest="print_drain_holes", type=int, default=None, help="Drain holes when hollow (default 2).")
    g.add_argument("--colours", "--colors", dest="print_colours", default=None, help="'all' for each part's colour, or a number to merge to.")
    g.add_argument("--print-options", dest="print_options_json", default=None, help="Other print options as a JSON object (min_wall, resolution_mm, morphs, ...).")


def cli_options(args: Any) -> dict[str, Any] | None:
    """The print options `meshwright build`'s flags give, or None when none was given."""
    opts: dict[str, Any] = {}
    if getattr(args, "print_options_json", None):
        data = json.loads(args.print_options_json)
        if not isinstance(data, dict):
            raise ValueError("print: --print-options must be a JSON object")
        opts.update(data)
    pairs = {
        "format": args.print_format,
        "height_mm": args.height_mm,
        "scale": args.print_scale,
        "unit": args.print_unit,
        "process": args.print_process,
        "base": args.print_base,
        "clip": args.print_clip,
        "time": args.print_time,
        "hollow": args.print_hollow,
        "drain_holes": args.print_drain_holes,
    }
    opts.update({k: v for k, v in pairs.items() if v is not None})
    c = args.print_colours
    if c is not None:
        low = str(c).strip().lower()
        opts["colours"] = True if low in ("all", "true", "yes", "on") else False if low in ("false", "no", "off", "none") else int(low)
    if not opts:
        return None
    return opts


def run(
    asset: Any,
    out_dir: Path,
    cli: Mapping[str, Any] | None,
    render: bool,
    preview: bool = False,
) -> tuple[dict[str, str], dict[str, Any], str | None]:
    """Print ``asset``: write its files into ``out_dir``. Returns (files, report["print"], picture
    path or None). Options: the script's ``mw.print(...)``, then the command line's.
    Slice 29b: ``preview=True`` also draws ``<asset>_print_preview.png`` (its path in
    ``report["print"]["preview"]``)."""
    from meshwright import _print_shop

    own = options_for(asset)
    merged: dict[str, Any] = dict(own) if own is not None else {}
    pose = own.pose if own is not None else None
    # Slice 29b: fits and holes given to mw.asset, before the options' own.
    fits, holes = fits_for(asset)
    if fits and "fits" not in merged:
        merged["fits"] = fits
    if holes and "holes" not in merged:
        merged["holes"] = holes
    # Slice 29c: holes `part.drill` made in the model go through the same compensation and
    # measurement (widened once, by the compensation; never cut a second time at their size).
    drilled = drilled_holes(asset)
    if drilled:
        merged["holes"] = [dict(h) for h in (merged.get("holes") or [])] + drilled
    if cli:
        if cli.get("clip") is not None:
            pose = None
        if cli.get("height_mm") is not None:
            merged.pop("scale", None)
        if cli.get("scale") is not None:
            merged.pop("height_mm", None)
        if cli.get("process") is not None and not str(cli["process"]).startswith("shop:"):
            for k in ("colour", "color", "finish"):
                merged.pop(k, None)
        merged.update({k: v for k, v in cli.items() if v is not None})
    try:
        core, ctx = _print_shop.resolve(merged, dir_for(asset))
    except _print_shop.ShopError as exc:
        raise ValueError(str(exc)) from exc
    views = (["print"] if render else []) + (["preview"] if preview else [])
    files_raw, report_json, pics = _core._print_asset_views(asset, json.dumps(core), pose, views)
    report = json.loads(report_json)
    files: dict[str, str] = {}
    # Slice 29d, round 2: separate=True adds one STL per object, keyed "stl:<object>".
    of_file = {o["file"]: o["name"] for o in report.get("objects", []) if o.get("file")}
    for name, data in files_raw:
        path = out_dir / name
        path.write_bytes(bytes(data))
        key = f"stl:{of_file[name]}" if name in of_file else name.rsplit(".", 1)[-1]
        files[key] = str(path)
    pic: str | None = None
    for view, png in pics:
        suffix = "print" if view == "print" else "print_preview"
        pic_path = out_dir / f"{asset.name}_{suffix}.png"
        pic_path.write_bytes(bytes(png))
        if view == "print":
            pic = str(pic_path)
        else:
            report["preview"] = str(pic_path)
    _print_shop.finish(report, ctx, files)
    return files, report, pic


def add_to_report(
    report: dict[str, Any],
    asset: Any,
    out_dir: Path,
    cli: Mapping[str, Any] | None,
    render: bool,
    preview: bool = False,
) -> str | None:
    """The worker's print step (an addition): files["print"], report["print"], and the print
    warnings that are not advice in report["warnings"]. Returns an error message, or None.
    Slice 29b: ``preview`` draws the print preview (``files["views"]["print preview"]``)."""
    if cli is None and not render and not preview and options_for(asset) is None:
        return None
    try:
        files, prep, pic = run(asset, out_dir, cli, render, preview)
    except ValueError as exc:
        return str(exc)
    report.setdefault("files", {})["print"] = files
    if pic is not None:
        report["files"].setdefault("views", {})["print"] = pic
    if prep.get("preview"):
        report["files"].setdefault("views", {})["print preview"] = prep["preview"]
    report["print"] = prep
    real = [w for w in prep.get("warnings", []) if not w.get("advice")]
    if real:
        report["warnings"] = list(report.get("warnings", [])) + real
        report["clean"] = False
    return None
