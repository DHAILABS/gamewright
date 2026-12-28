"""MCP stdio server for meshwright."""

from __future__ import annotations

import argparse
import base64
import json
from importlib import resources
from pathlib import Path
from typing import Any

from mcp import types
from mcp.server.mcpserver import MCPServer
from mcp.server.mcpserver.prompts import Prompt

from meshwright._guides import guide_text
from meshwright._image import import_image as _import_image
from meshwright._library import (
    add_to_library as _add_to_library,
    get_entry as _get_entry,
    search_library as _search_library,
)
from meshwright._looks import list_looks as _list_looks, run_look_lab as _run_look_lab
from meshwright._runner import (
    normalize_lineup_view,
    normalize_quality,
    normalize_render_mode,
    render_mode_list,
    normalize_style,
    parse_forms,
    parse_seeds,
    run_build,
)

from meshwright import _packs, _steer
from meshwright._packs import mcp_instructions

mcp = MCPServer("meshwright", instructions=mcp_instructions(hosted=False))

_LIBRARY_DIR: str | None = None


def set_library_dir(path: str | Path | None) -> None:
    """Configure the explicit library directory for MCP tool calls (overrides env/default)."""
    global _LIBRARY_DIR
    _LIBRARY_DIR = None if path is None else str(path)


def get_library_dir() -> str | None:
    """Return the explicitly configured MCP library directory, or None."""
    return _LIBRARY_DIR


def _compact_issues(items: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Collapse repeated issues of the same code into a single counted entry while keeping uniques verbatim."""
    groups: dict[str, list[dict[str, Any]]] = {}
    order: list[str] = []
    for item in items:
        code = str(item.get("code") or "issue")
        if code not in groups:
            groups[code] = []
            order.append(code)
        groups[code].append(item)

    out: list[dict[str, Any]] = []
    for code in order:
        bucket = groups[code]
        if len(bucket) == 1:
            out.append(bucket[0])
            continue
        first = bucket[0]
        parts: list[str] = []
        for it in bucket:
            if isinstance(it.get("part"), str) and it["part"] not in parts:
                parts.append(it["part"])
            elif isinstance(it.get("parts"), list):
                label = " / ".join(str(p) for p in it["parts"])
                if label and label not in parts:
                    parts.append(label)
        summary: dict[str, Any] = {
            "code": code,
            "count": len(bucket),
        }
        if first.get("class") is not None:
            summary["class"] = first["class"]
        summary["message"] = first.get("message", "")
        if parts:
            summary["parts"] = parts[:12]
            if len(parts) > 12:
                summary["more_parts"] = len(parts) - 12
        out.append(summary)
    return out


def format_mcp_build_reply(report: dict[str, Any], report_text: str) -> str:
    """Format an MCP build reply with ok/clean/errors/warnings first, deduplicating repeats and pointing to report.json when long."""
    ok = bool(report.get("ok"))
    errors = list(report.get("errors") or [])
    warnings = list(report.get("warnings") or [])
    clean = bool(report.get("clean", ok and not errors and not warnings))
    files = report.get("files") or {}
    report_file = files.get("report")
    parts = report.get("parts")

    has_repeat_issues = (
        len({e.get("code") for e in errors}) < len(errors)
        or len({w.get("code") for w in warnings}) < len(warnings)
    )
    is_long = len(report_text) > 6000 or (isinstance(parts, list) and len(parts) > 24) or has_repeat_issues

    ordered: dict[str, Any] = {
        "ok": ok,
        "clean": clean,
        "errors": _compact_issues(errors) if is_long else errors,
        "warnings": _compact_issues(warnings) if is_long else warnings,
    }
    # Slice 36: the chapter that explains each code (once per code) and the one next step.
    read = _steer.read_lines(report)
    if read:
        ordered["read"] = read
    ordered["next"] = _steer.next_step(report)
    if report.get("expectations"):
        ordered["expectations"] = report["expectations"]
    if report.get("allowances"):
        ordered["allowances"] = report["allowances"]
    advice = _print_advice(report)
    if advice:
        ordered["print_advice"] = advice

    skip = {"ok", "clean", "errors", "warnings", "expectations", "allowances", "read", "next"}
    if is_long:
        for key in (
            "asset",
            "seed",
            "seeds",
            "forms",
            "triangles",
            "budget",
            "size_m",
            "bounds_m",
            "style",
            "look",
            "materials",
            "masks",
            "texture_bytes",
            "far",
            "tile",
            "atlas",
            "flagged_seeds",
            "library",
            "pack",
            "checks_skipped",
            "located",
            "marks",
            "notes",  # slice 39c: a note such as `toon_fur` says what the warnings cannot
            "body_triangles",
            "outline_triangles",
            "triangles_note",
        ):
            if key in report and report[key] is not None:
                ordered[key] = report[key]
        if isinstance(parts, list):
            ordered["parts_count"] = len(parts)
        # Slice 23b: scattered copies summed up once per scatter, not part by part.
        scatter = report.get("scatter")
        if isinstance(scatter, dict) and isinstance(scatter.get("scatters"), list):
            ordered["scatters"] = [
                f"{s.get('name')}: {s.get('copies')} copies"
                + (f" of {s['wanted']} asked" if s.get("wanted") is not None else "")
                for s in scatter["scatters"]
                if isinstance(s, dict)
            ]
        if report_file:
            ordered["full_report"] = report_file
        if files:
            ordered["files"] = files
        if report.get("timings_ms"):
            t = report["timings_ms"]
            ordered["timings_ms"] = {"total": t.get("total")} if isinstance(t, dict) else t
    else:
        for k, v in report.items():
            if k not in skip:
                ordered[k] = v

    if is_long:
        # Slice 39c: long lists (a 300-cluster floating_parts warning, a sharing list per part) are cut to
        # their first entries in the reply; report.json (`full_report`) keeps them all.
        ordered = {k: (v if k in _UNCAPPED else _cap_lists(v)) for k, v in ordered.items()}
    return json.dumps(ordered, indent=2) + "\n"


def _print_advice(report: dict[str, Any]) -> list[str]:
    """Slice 39c round 2: the print's advice items, one short line each, so what the print picture marks
    (magenta circles) is named in the reply even when the build is clean and `report["print"]` is left out."""
    pr = report.get("print")
    if not isinstance(pr, dict):
        return []
    out: list[str] = []
    for w in pr.get("warnings") or []:
        if not isinstance(w, dict) or not w.get("advice"):
            continue
        msg = str(w.get("message") or "")
        first = msg.split(": ", 1)[-1] if msg.startswith("print") else msg
        first = first.split(". ", 1)[0].rstrip(".")
        if len(first) > 140:
            first = first[:137] + "..."
        where = w.get("part") or ", ".join(str(p) for p in (w.get("parts") or [])[:3])
        mark = " (marked)" if w.get("point_mm") is not None else ""
        out.append(f"{w.get('code')}{mark}" + (f" on {where}" if where else "") + (f": {first}" if first else ""))
    if len(out) > 8:
        out = out[:8] + [f"... {len(out) - 8} more in report['print']['warnings']"]
    return out


_LIST_CAP = 12
_UNCAPPED = {"files", "full_report"}


def _cap_lists(value: Any, depth: int = 0) -> Any:
    if isinstance(value, list):
        out = [_cap_lists(v, depth + 1) for v in value[:_LIST_CAP]]
        if len(value) > _LIST_CAP:
            out.append(f"... {len(value) - _LIST_CAP} more in the full report")
        return out
    if isinstance(value, dict) and depth < 8:
        return {k: _cap_lists(v, depth + 1) for k, v in value.items()}
    return value


def load_guide_text() -> str:
    """Load the shipped meshwright guide markdown text (everything: the core and every chapter)."""
    return resources.files("meshwright").joinpath("_guide.md").read_text(encoding="utf-8")


@mcp.tool()
def build(
    script: str,
    seed: int = 0,
    seeds: list[int] | None = None,
    forms: list[str] | None = None,
    out_dir: str | None = None,
    render: str = "sheet",
    beside: str | None = None,
    beside_view: str = "front left",
    style: str | None = None,
    quality: str = "standard",
    lineup_view: str | None = None,
    look: dict[str, Any] | str | None = None,
    looks_dir: str | None = None,
    pack: str | None = None,
    only: str | None = None,
    locate: list[dict[str, Any]] | None = None,
    marks: list[dict[str, Any]] | None = None,
    house_style: str | None = None,
    print: dict[str, Any] | str | None = None,  # noqa: A002
    for_chat: bool = False,
) -> list[types.TextContent | types.ImageContent]:
    """Build a 3D model (game asset, printable part, render) from a meshwright script: report and pictures.

    Use it whenever the user asks to make, model or print an object, a creature, a plant, a building or
    a scene. It returns the check report and the requested PNG image(s).

    `script` is the path of the `.py` file (write the script to a file first). `render`: "sheet"
    (default), "view", "none", "print", "film <clip>", "focus: <part>", one tile ("front left",
    "parts", "moved: left", ...) or a comma-separated list; guide(topic="checks/views") lists all.

    `for_chat=True` adds the copy-back block (plain words for a person to paste into a chat app,
    also `report["for_chat"]` and `for_chat.txt`) as a second text after the report.

    Printing: `print="3mf"` (or "stl", "obj", or `{"format": "3mf", "height_mm": 32, "process":
    "resin_fine", "base": "round25", "clip": "strike", "time": 0.4, "hollow": 1.2, "colours": 4}`)
    also writes the printable files (`files["print"]`, `report["print"]`); `render="print"` shows the
    solid on a millimetre grid. Through a print shop: `{"process": "shop:pla", "colour": "red"}`
    gives `report["print"]["quote"]` and `["order"]`; `render="print preview"` shows what arrives.
    See guide(topic="printing").

    House style: a script with no look= builds in the house style beside it (house_style.json) or
    the one named by `house_style=` (a library entry, a file, or "none"); see `house_style`.

    Pass `only="skull, jaw*"` to build and render only those parts or groups, for close-up views
    (one asset: on a script declaring FORMS, the first form or the one named in `forms=`).

    Notes on a model: pass `locate=[{"id", "point": [x, y, z], "normal", "clip", "time", "text"}]`
    (points clicked on the glb) to get `located` in the reply: the part, its groups, joint, bone,
    material, side, the script line that made it (`script`), the point at rest and an `anchor`.
    Pass `marks=` (the same points, or `{"anchor": ...}` from `located`) to draw numbered pins on
    the sheet and views; `render="focus: mark 2"` frames one.

    Pass `seeds=[0, 1, 2, 3]` to build multiple variants and return a side-by-side lineup PNG.
    Pass `forms=["full", "low"]` to select specific forms on a script declaring FORMS.
    Pass `style="realistic"` or `style="painted"` (with `quality="draft"|"standard"|"final"`) for baked texture styles,
    `style="toon"` for cel shading, inverted-hull outlines, bloom, and fine-detail filtering,
    or `style="neutral"` for untextured geometry + plain material slots with optional vertex-colour masks.
    A `style` given here wins over the script's `mw.asset(style=...)`; without it, the script's style holds.
    Pass `lineup_view` (`'front'`, `'front left'`, or `'top'`) to pick the camera view for lineups.
    Pass `look` (a look name or a dial dict such as `{"preset": "painted", "warmth": 0.7}`) to build
    in a look; add `"pipeline": "dials"` when driving dials from sliders, so a preset's exact
    values render on the same pipeline as the values beside them (no jump).
    Pass `pack="web"` for a small glb for web pages (quantised attributes, JPEG normal maps;
    sizes before and after in the report's "pack").
    """
    try:
        from meshwright._pack import normalize_pack

        norm_pack = normalize_pack(pack)
        norm_render = normalize_render_mode(render)
        norm_style = normalize_style(style)
        norm_quality = normalize_quality(quality)
        norm_beside_view = normalize_render_mode(beside_view)
        if norm_beside_view in ("sheet", "view", "none", "clips") or norm_beside_view.startswith("film ") or norm_beside_view.startswith("focus:") or "," in norm_beside_view:
            raise ValueError(f"beside_view: invalid view {beside_view!r}; expected a tile name")
        norm_lineup_view = (
            normalize_lineup_view(lineup_view) if lineup_view is not None else None
        )
    except ValueError as exc:
        return [types.TextContent(type="text", text=f"Error: {exc}")]

    parsed_seeds: list[int] | None = None
    if seeds is not None:
        try:
            parsed_seeds = parse_seeds(seeds)
        except ValueError as exc:
            return [types.TextContent(type="text", text=f"Error: {exc}")]

    parsed_forms: list[str] | None = None
    if forms is not None:
        try:
            parsed_forms = parse_forms(forms)
        except ValueError as exc:
            return [types.TextContent(type="text", text=f"Error: {exc}")]

    script_path = Path(script)
    if not script_path.is_file():
        return [
            types.TextContent(
                type="text",
                text=f"Error: script file not found: {script_path}",
            )
        ]

    if beside is not None and not Path(beside).is_file():
        return [
            types.TextContent(
                type="text",
                text=f"Error: reference image not found: {beside}",
            )
        ]

    try:
        report, report_text = run_build(
            script_path,
            seed=seed,
            seeds=parsed_seeds,
            forms=parsed_forms,
            out_dir=out_dir,
            render=norm_render,
            library_dir=_LIBRARY_DIR,
            beside=beside,
            beside_view=norm_beside_view,
            style=norm_style,
            look=look,
            looks_dir=looks_dir,
            quality=norm_quality,
            lineup_view=norm_lineup_view,
            pack=norm_pack,
            only=only,
            locate=locate,
            marks=marks,
            house_style=house_style,
            print_opts=print,
        )
    except ValueError as exc:
        return [types.TextContent(type="text", text=f"Error: {exc}")]
    chat_block = None
    if for_chat:
        from meshwright._chat import apply_to_report

        chat_block = apply_to_report(report, script_path)
        report = {k: v for k, v in report.items() if k != "for_chat"}  # said once, below
    reply_text = format_mcp_build_reply(report, report_text)
    contents: list[types.TextContent | types.ImageContent] = [
        types.TextContent(type="text", text=reply_text)
    ]
    if chat_block is not None:
        contents.append(types.TextContent(type="text", text=chat_block))

    if norm_render != "none":
        files = report.get("files", {})
        img_paths: list[str] = []
        if parsed_seeds is not None:
            if files.get("lineup"):
                img_paths.append(files["lineup"])
        elif report.get("ok") and len(render_mode_list(norm_render)) > 1:
            # A list of renders: each mode's picture, then each requested film, in order.
            renders = files.get("renders") or {}
            films = files.get("films") or {}
            for mode in render_mode_list(norm_render):
                path = films.get(mode[5:]) if mode.startswith("film ") else renders.get(mode)
                if path and path not in img_paths:
                    img_paths.append(path)
        elif report.get("ok"):
            if norm_render == "clips":
                films = files.get("films") or {}
                for path in films.values():
                    if path and path not in img_paths:
                        img_paths.append(path)
            elif norm_render.startswith("film "):
                clip_name = norm_render[5:]
                films = files.get("films") or {}
                if films.get(clip_name):
                    img_paths.append(films[clip_name])
            else:
                primary_key = "sheet" if norm_render == "sheet" else "png"
                if files.get(primary_key):
                    img_paths.append(files[primary_key])
                if norm_render == "sheet" and files.get("lineup"):
                    img_paths.append(files["lineup"])
        elif files.get("lineup"):
            img_paths.append(files["lineup"])
        # Slice 29: the print picture (`render="print"`).
        print_pic = (files.get("views") or {}).get("print")
        if print_pic and print_pic not in img_paths:
            img_paths.append(print_pic)
        # Slice 29b: the print preview (`render="print preview"`).
        preview_pic = (files.get("views") or {}).get("print preview")
        if preview_pic and preview_pic not in img_paths:
            img_paths.append(preview_pic)

        for img_path_str in img_paths:
            img_path = Path(img_path_str)
            if img_path.is_file():
                png_b64 = base64.b64encode(img_path.read_bytes()).decode("ascii")
                contents.append(
                    types.ImageContent(
                        type="image",
                        data=png_b64,
                        mime_type="image/png",
                    )
                )

    return contents


@mcp.tool()
def look_lab(
    looks: list[dict[str, Any] | str] | None = None,
    base: dict[str, Any] | str | None = None,
    sweep: dict[str, list[float]] | None = None,
    materials: list[str] | str | None = None,
    subject: str | None = None,
    out_dir: str | None = None,
    looks_dir: str | None = None,
    seed: int = 0,
) -> list[types.TextContent | types.ImageContent]:
    """Compare looks or sweep 1–2 dials on the fast built-in room probe (or a subject script).

    Returns look_lab.json (each cell's full dials and look_measured) plus the labelled grid PNG.
    At most 36 cells per call.
    """
    try:
        res = _run_look_lab(
            looks=looks,
            base=base,
            sweep=sweep,
            materials=materials,
            subject=subject,
            out_dir=out_dir,
            looks_dir=looks_dir,
            seed=seed,
        )
    except (ValueError, TypeError, FileNotFoundError) as exc:
        return [types.TextContent(type="text", text=f"Error: {exc}")]

    contents: list[types.TextContent | types.ImageContent] = [
        types.TextContent(type="text", text=json.dumps(res, indent=2))
    ]
    png_path = Path(res["files"]["png"])
    if png_path.is_file():
        png_b64 = base64.b64encode(png_path.read_bytes()).decode("ascii")
        contents.append(
            types.ImageContent(
                type="image",
                data=png_b64,
                mime_type="image/png",
            )
        )
    return contents


@mcp.tool()
def looks(
    query: str | None = None,
    looks_dir: str | None = None,
    out_dir: str | None = None,
    materials: list[str] | str | None = None,
) -> list[types.TextContent | types.ImageContent]:
    """List or search built-in and saved/account looks by name, labels, or description words.

    Returns JSON entries (name, labels, description, good_for, own, dials, look_measured)
    plus a labelled contact sheet PNG of every matching look on the probe.
    """
    try:
        res = _list_looks(
            query=query,
            looks_dir=looks_dir,
            out_dir=out_dir,
            materials=materials,
        )
    except (ValueError, TypeError, FileNotFoundError) as exc:
        return [types.TextContent(type="text", text=f"Error: {exc}")]

    contents: list[types.TextContent | types.ImageContent] = [
        types.TextContent(type="text", text=json.dumps(res, indent=2))
    ]
    sheet = res.get("contact_sheet")
    if isinstance(sheet, str) and Path(sheet).is_file():
        png_b64 = base64.b64encode(Path(sheet).read_bytes()).decode("ascii")
        contents.append(
            types.ImageContent(
                type="image",
                data=png_b64,
                mime_type="image/png",
            )
        )
    return contents


@mcp.tool()
def guide(
    topic: str | None = None,
    pack: str | None = None,
    style: str | None = None,
    for_chat: bool = False,
    base_url: str | None = None,
    process: str | None = None,
    inline: str | None = None,
) -> str:
    """How to make 3D models (game assets, printable parts, renders) with meshwright: read it first.

    Use it whenever the user asks to make, model or print an object, a creature, a plant, a building or
    a scene. It returns the scripting guide, best as the pack for what the user is making.

    Ask what the user is making and in what style when that is not clear, then read that pack:
    `pack` is the purpose (prop: furniture, containers, tools, weapons, signs; character: creatures
    and characters that move; level: buildings, kit pieces, terrain, large sets; nature: rocks, logs,
    plants, ground cover; showcase: a hero piece seen close; print: a model to 3D print) and `style`
    one of flat, toon, painted, realistic, neutral (the game engine shades it). A pack is the core,
    its chapters, a worked example, a compact reference of its calls and a checklist. Fetch other
    chapters only when needed; topic="reference" gives one line per call.

    Without a pack: the core (no topic), or `topic`, one chapter: shapes, joints, curves, buildings,
    stone, scatter, terrain, creatures, rigs, organic, realistic, painted, toon, glass, soft,
    pictures, looks, export, printing, models, library, checks; one section as "shapes/seating" (build replies
    name these); or "all" for everything at once (long). An unknown topic lists the topics.

    A model to 3D print: pack="print". For a person using a chat app with no tools:
    for_chat=True (pack="print" by default) gives the text to paste into the chat, with links from
    base_url, the limits of process (fdm, resin, resin_fine, nylon, metal, micro) and the
    chapters in inline (such as "printing") written out.
    """
    if for_chat or pack is not None and pack.strip().lower() == "chat":
        try:
            return guide_text(topic, pack=pack, style=style, for_chat=True, base_url=base_url,
                              process=process, inline=inline)
        except ValueError as exc:
            return f"Error: {exc}"
    return guide_text(topic, pack=pack, style=style)


def _make_prompt(p: _packs.Purpose) -> None:
    def make(request: str, style: str | None = None) -> str:
        return _packs.opening_message(p.id, request, style)

    make.__name__ = f"make_{p.id}"
    mcp.add_prompt(
        Prompt.from_function(
            make,
            name=f"make_{p.id}",
            title=f"Make: {p.label.lower()}",
            description=f"{p.question}. Opens with the {p.id} pack: pass the request and a style "
            f"({', '.join(_packs.STYLE_IDS)}).",
        )
    )


for _purpose in _packs.PURPOSES:
    _make_prompt(_purpose)


@mcp.tool()
def handoff(
    asset: str,
    request: str | None = None,
    purpose: str | None = None,
    style: str | None = None,
    notes: list[dict[str, Any]] | str | None = None,
    out_dir: str | None = None,
) -> str:
    """Return one short block from which a fresh conversation or subagent can pick up an asset alone.

    `asset` is the script's path. The block holds the request, purpose, style and pack (read from
    the script's `# request:`, `# purpose:`, `# style:` lines unless given), the script, the last
    report's summary (from `out_dir`, default out/<stem>/), open notes, and the next step.
    Call it when an asset moves to a new conversation or subagent, or the context is getting long.
    """
    from meshwright._handoff import handoff as _handoff

    try:
        return _handoff(asset, request=request, purpose=purpose, style=style, notes=notes, out_dir=out_dir)
    except (FileNotFoundError, ValueError) as exc:
        return f"Error: {exc}"


@mcp.tool()
def search_library(
    query: str = "",
    kind: str | None = None,
    tags: list[str] | None = None,
    min_size: dict[str, Any] | float | None = None,
    max_size: dict[str, Any] | float | None = None,
    max_triangles: int | None = None,
    limit: int = 10,
) -> str:
    """Search the meshwright library by keyword, kind ('asset'/'part'/'house_style'), tags, size bounds, and triangles.

    min_size/max_size accept dicts like {'width': 0.5, 'height': 0.6} or {'width': [0.5, 1.0]}.
    Returns JSON with matching entries (including make() signature and docstring for parts); no images.
    """
    try:
        res = _search_library(
            query=query,
            kind=kind,
            tags=tags,
            min_size=min_size,
            max_size=max_size,
            max_triangles=max_triangles,
            limit=limit,
            library_dir=_LIBRARY_DIR,
        )
    except ValueError as exc:
        res = {"ok": False, "code": "invalid_query", "message": str(exc), "results": []}
    return json.dumps(res, indent=2)


@mcp.tool()
def get_entry(name: str) -> list[types.TextContent | types.ImageContent]:
    """Read a library entry: returns its entry.json metadata, full script text, and sheet PNG."""
    res = _get_entry(name, library_dir=_LIBRARY_DIR)
    if not res.get("ok"):
        return [types.TextContent(type="text", text=res.get("message", "Entry not found."))]

    contents: list[types.TextContent | types.ImageContent] = [
        types.TextContent(type="text", text=json.dumps(res["metadata"], indent=2)),
        types.TextContent(type="text", text=res["script"]),
    ]

    sheet_path_str = (res.get("files") or {}).get("sheet")
    if sheet_path_str:
        sheet_path = Path(sheet_path_str)
        if sheet_path.is_file():
            png_b64 = base64.b64encode(sheet_path.read_bytes()).decode("ascii")
            contents.append(
                types.ImageContent(
                    type="image",
                    data=png_b64,
                    mime_type="image/png",
                )
            )
    return contents


@mcp.tool()
def add_to_library(
    script: str,
    name: str,
    description: str,
    tags: list[str],
    kind: str = "asset",
    source: str = "",
    replace: bool = False,
) -> str:
    """Build a script cleanly (for a part, make() with defaults) and add it to the library.

    Refuses with the report's errors and warnings if the build has errors or defect warnings
    (advice and print warnings are stored on the entry), and refuses to overwrite an existing
    entry unless replace=True.
    """
    res = _add_to_library(
        script=script,
        name=name,
        description=description,
        tags=tags,
        kind=kind,
        source=source,
        replace=replace,
        library_dir=_LIBRARY_DIR,
    )
    return json.dumps(res, indent=2)


@mcp.tool()
def import_image(
    path: str,
    name: str,
    use: str = "tile",
    size: float = 1.0,
    source: str = "",
    to: str | None = None,
) -> list[types.TextContent | types.ImageContent]:
    """Import a PNG or JPEG texture/decal into `textures/<name>.<ext>`, analyze it, and return the report + check JPEG.

    Copies the original untouched, writes `<name>.json` with hash/size/source/analysis, and renders
    `<name>_check.jpg` (2x2 tiled preview, de-lit result, derived height/normal/roughness maps, and scores).
    """
    try:
        res = _import_image(path, name=name, use=use, size=size, source=source, to=to)
    except (FileNotFoundError, ValueError, TypeError) as exc:
        return [types.TextContent(type="text", text=f"Error: {exc}")]

    contents: list[types.TextContent | types.ImageContent] = [
        types.TextContent(type="text", text=json.dumps(res, indent=2))
    ]
    check_str = (res.get("files") or {}).get("check")
    if check_str:
        check_path = Path(check_str)
        if check_path.is_file():
            jpg_b64 = base64.b64encode(check_path.read_bytes()).decode("ascii")
            contents.append(
                types.ImageContent(
                    type="image",
                    data=jpg_b64,
                    mime_type="image/jpeg",
                )
            )
    return contents


@mcp.tool()
def import_model(
    name: str,
    path: str | None = None,
    data: str | None = None,
    source: str = "",
    size: float | None = None,
    scale: float | None = None,
    to: str | None = None,
) -> list[types.TextContent | types.ImageContent]:
    """Import a .glb or .obj model into `models/<name>.<ext>` for `mw.mesh(name)` / `mw.reference(name)`.

    Give `path` (a local file, never modified) or `data` (the file's bytes as base64). Writes
    `<name>.json` (source, hash, scale, triangles, bounds, problems found) and returns it with a
    check image of the model. `size` sets the default longest side in metres, `scale` a factor.
    """
    from meshwright._model import import_model as _import_model

    try:
        res = _import_model(
            path, name=name, data=data, source=source, size=size, scale=scale, to=to
        )
    except (FileNotFoundError, ValueError, TypeError) as exc:
        return [types.TextContent(type="text", text=f"Error: {exc}")]
    contents: list[types.TextContent | types.ImageContent] = [
        types.TextContent(type="text", text=json.dumps(res, indent=2))
    ]
    check_path = Path((res.get("files") or {}).get("check") or "")
    if check_path.is_file():
        contents.append(
            types.ImageContent(
                type="image",
                data=base64.b64encode(check_path.read_bytes()).decode("ascii"),
                mime_type="image/jpeg",
            )
        )
    return contents


def _sheet_reply(res: dict[str, Any], out: Path | None) -> list[types.TextContent | types.ImageContent]:
    contents: list[types.TextContent | types.ImageContent] = [
        types.TextContent(type="text", text=json.dumps(res, indent=2))
    ]
    sheet = (res.get("files") or {}).get("sheet")
    if isinstance(sheet, str):
        sp = Path(sheet)
        if not sp.is_absolute() and out is not None:
            sp = out / sp
        if sp.is_file():
            contents.append(
                types.ImageContent(type="image", data=base64.b64encode(sp.read_bytes()).decode("ascii"), mime_type="image/png")
            )
    return contents


@mcp.tool()
def house_style(
    step: str,
    subject: str | None = None,
    looks: list[str | dict[str, Any]] | None = None,
    base: dict[str, Any] | str | None = None,
    dials: list[str] | None = None,
    colors: list[str | dict[str, Any]] | None = None,
    image: str | None = None,
    image_data: str | None = None,
    look: dict[str, Any] | str | None = None,
    count: int = 8,
    name: str | None = None,
    words: str = "",
    palette: list[dict[str, Any] | str] | None = None,
    budgets: dict[str, Any] | None = None,
    screenshots: list[str] | None = None,
    screenshots_data: list[str] | None = None,
    to: str | None = None,
    out_dir: str | None = None,
    seed: int = 0,
) -> list[types.TextContent | types.ImageContent]:
    """The house style interview, one sheet per step. Read guide(topic="looks") first.

    step="looks": the loot chest (or `subject`, a script) in six looks; ask which is closest.
    step="tune": strips of 2-3 `dials` (default realism, chunkiness, softness) around `base` (the
    chosen look); at most three rounds. step="palette": from `colors` (["#hex" or {"name", "role",
    "hex"}]), a game screenshot (`image` path or `image_data` base64; k-means in Lab, at most 12), or
    `look` (the reference asset's materials). step="save": `name`, `look`, `palette`, `words`
    ("chunky, warm, storybook"), optional `budgets` and `screenshots`: writes house_style.json in `to`
    (default the current folder) and a library entry (kind "house_style") when the server has a library.
    """
    from meshwright._house_style import HouseStyleError, run_step

    if step not in ("looks", "tune", "palette", "save"):
        return [types.TextContent(type="text", text="Error: step must be looks, tune, palette or save (house_style_check checks a build)")]
    spec = {
        "subject": subject, "looks": looks, "base": base, "dials": dials, "colors": colors, "image": image,
        "image_data": image_data, "look": look, "count": count, "name": name, "words": words, "palette": palette,
        "budgets": budgets, "screenshots": screenshots, "screenshots_data": screenshots_data, "to": to, "seed": seed,
    }
    out = Path(out_dir) if out_dir is not None else None
    try:
        res = run_step(step, spec, out_dir=out, library_dir=_LIBRARY_DIR, hosted=False)
    except (HouseStyleError, ValueError, TypeError, FileNotFoundError) as exc:
        return [types.TextContent(type="text", text=f"Error: {exc}")]
    return _sheet_reply(res, out)


@mcp.tool()
def house_style_check(
    build: str,
    house_style: str | None = None,
    out_dir: str | None = None,
) -> list[types.TextContent | types.ImageContent]:
    """One sheet for a critic: a build (its out folder or report.json) beside its house style's
    reference strip, with each colour's distance (dE) to the palette, overridden dials and budget."""
    from meshwright._house_style import HouseStyleError, house_style_check as _check

    try:
        res = _check(build, house_style=house_style, out_dir=out_dir, library_dir=_LIBRARY_DIR)
    except (HouseStyleError, ValueError, TypeError, FileNotFoundError) as exc:
        return [types.TextContent(type="text", text=f"Error: {exc}")]
    return _sheet_reply(res, Path(out_dir) if out_dir else None)


def run_server(library_dir: str | None = None) -> None:
    """Run the meshwright MCP server on stdio."""
    if library_dir is not None:
        set_library_dir(library_dir)
    # Slice 34: advice in messages (a missing picture) is worded for this route unless the caller
    # (the hosted service) already named its own.
    import os

    os.environ.setdefault("MESHWRIGHT_ROUTE", "mcp")
    mcp.run(transport="stdio")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(prog="python -m meshwright.mcp_server")
    parser.add_argument("--library", default=None)
    args = parser.parse_args()
    run_server(library_dir=args.library)
