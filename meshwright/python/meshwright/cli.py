"""Command-line interface for meshwright."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

from meshwright._image import import_image
from meshwright._library import add_to_library, get_entry, search_library
from meshwright._looks import list_looks, run_look_lab
from meshwright._runner import (
    DEFAULT_TIMEOUT_S,
    normalize_lineup_view,
    normalize_quality,
    normalize_render_mode,
    normalize_style,
    parse_forms,
    parse_seeds,
    run_build,
)


def _parse_size_arg(raw: str | None, flag: str) -> Any:
    if raw is None:
        return None
    try:
        return json.loads(raw)
    except json.JSONDecodeError:
        try:
            return float(raw)
        except ValueError as exc:
            raise ValueError(
                f"{flag}: expected a JSON object like '{{\"width\": 0.5}}' or a number, got {raw!r}"
            ) from exc


def _merge_axis_flags(
    base: Any,
    width: float | None,
    height: float | None,
    depth: float | None,
) -> Any:
    extras = {k: v for k, v in (("width", width), ("height", height), ("depth", depth)) if v is not None}
    if not extras:
        return base
    if base is None:
        return extras
    if isinstance(base, dict):
        merged = dict(base)
        merged.update(extras)
        return merged
    if isinstance(base, (int, float)):
        merged = {"width": float(base), "height": float(base), "depth": float(base)}
        merged.update(extras)
        return merged
    return base


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="meshwright",
        description="Deterministic 3D asset generation engine for agentic AI.",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    build_p = sub.add_parser("build", help="Build, check, render, and export an asset script.")
    build_p.add_argument("script", help="Path to the Python asset script.")
    build_p.add_argument("--seed", type=int, default=0, help="Deterministic integer seed (default: 0).")
    build_p.add_argument(
        "--seeds",
        default=None,
        help="Build multiple variants and render a lineup (e.g. '0,1,2,3' or '0-3').",
    )
    build_p.add_argument(
        "--lineup-view",
        default=None,
        help="Camera view for --seeds or FORMS lineups: 'front', 'front left', or 'top'.",
    )
    build_p.add_argument(
        "--forms",
        default=None,
        help="Select specific forms from a script declaring FORMS (e.g. 'full,low').",
    )
    build_p.add_argument(
        "--out",
        default=None,
        help="Output directory (default: out/<script stem>/ under current directory).",
    )
    build_p.add_argument(
        "--timeout",
        type=float,
        default=DEFAULT_TIMEOUT_S,
        help=f"Subprocess timeout in seconds (default: {DEFAULT_TIMEOUT_S:g}).",
    )
    build_p.add_argument(
        "--render",
        default="sheet",
        help=(
            "Render mode: 'sheet' (default), 'view', 'none', 'clips' (8-frame side+front key-frame sheet per clip), 'film <clip>', 'focus: <part>', or a single tile name at "
            "1024x1024 ('front left', 'front', 'left', 'back right', 'top', 'parts', "
            "'moved: front left', 'moved: left', 'cut: front left', 'cut: top', 'far', 'tiled', "
            "'uv front left', 'maps', 'atlas', 'pbr front left', 'pattern', 'materials', 'collision', 'lod', 'morphs'); "
            "or a comma-separated list of these ('film walk, film attack', 'sheet, focus: knob'). "
            "A film shows eight even frames, its keys ('film walk: keys') or 2 to 32 frames ('film walk: 16')."
        ),
    )
    build_p.add_argument(
        "--only",
        default=None,
        help="Build and render only these parts or groups, for views: 'skull, jaw*' (names; * and ? are wildcards).",
    )
    build_p.add_argument(
        "--library",
        default=None,
        help="Path to a meshwright library folder (overrides MESHWRIGHT_LIBRARY and ./library).",
    )
    build_p.add_argument(
        "--beside",
        default=None,
        help="Optional reference image (PNG or JPEG) to display beside the chosen view on the sheet.",
    )
    build_p.add_argument(
        "--beside-view",
        default="front left",
        help="Sheet view to place beside --beside reference image (default: 'front left').",
    )
    build_p.add_argument(
        "--style",
        default=None,
        help="Override rendering/baking style: 'flat', 'realistic', 'painted', 'toon', or 'neutral'.",
    )
    build_p.add_argument(
        "--look",
        default=None,
        help="Override look catalogue/preset name or JSON dial dict (e.g. 'painted' or '{\"preset\":\"painted\",\"outline\":0.3}').",
    )
    build_p.add_argument(
        "--looks-dir",
        default=None,
        help="Optional folder of saved/account look JSON files whose entries join the catalogue marked 'own'.",
    )
    build_p.add_argument(
        "--quality",
        default="standard",
        help="Baked PBR atlas quality: 'draft' (512), 'standard' (1024, default), or 'final' (2048).",
    )
    build_p.add_argument(
        "--pack",
        default=None,
        help="Pack the glb for the web: 'web' (8/16-bit normals, UVs, joints, weights; JPEG normal maps; sizes in report['pack']).",
    )
    build_p.add_argument(
        "--locate",
        default=None,
        help="Locate notes' points (a JSON file: [{\"id\", \"point\": [x,y,z], \"normal\"?, \"clip\"?, \"time\"?}]) into report['located'].",
    )
    build_p.add_argument(
        "--marks",
        default=None,
        help="Draw numbered marks (a JSON file of points or anchors) on the sheet and views; report['marks'].",
    )

    build_p.add_argument(
        "--house-style",
        default=None,
        help="The house style: a library entry, a house_style.json (or its folder), or 'none' (default: house_style.json beside the script).",
    )
    # Slice 29: printing (--print 3mf --height-mm 32 --process resin_fine ...).
    from meshwright._print import add_cli_args as _add_print_args

    _add_print_args(build_p)
    # Slice 31: the copy-back block for a chat app, printed instead of the report.
    build_p.add_argument(
        "--for-chat",
        action="store_true",
        help="Print the plain-words block to paste into a chat app (also for_chat.txt and report['for_chat']).",
    )

    # Slice 37: the house style interview.
    from meshwright._house_cli import add_parser as _add_house_parser

    _add_house_parser(sub)

    # Slice 30: locate points clicked on a built model, without building it.
    locate_p = sub.add_parser(
        "locate",
        help="Locate points clicked on a built glb (part, script line, material, side, rest point, anchor).",
    )
    locate_p.add_argument("script", help="Path to the asset script.")
    locate_p.add_argument("--points", required=True, help="JSON file (or text) with a list of points.")
    locate_p.add_argument("--seed", type=int, default=0)
    locate_p.add_argument("--style", default=None)
    locate_p.add_argument("--look", default=None)
    locate_p.add_argument("--library", default=None)
    locate_p.add_argument("--out", default=None, help="Folder for report.json (default: a temporary folder).")
    locate_p.add_argument("--timeout", type=float, default=60.0)

    guide_p = sub.add_parser(
        "guide",
        help="Print the scripting guide: the core, one chapter (--topic stone), or everything (--topic all).",
    )
    guide_p.add_argument(
        "--topic",
        default=None,
        help="A chapter (shapes, joints, curves, buildings, stone, scatter, terrain, creatures, rigs, "
        "organic, realistic, painted, toon, glass, soft, pictures, looks, export, printing, models, library, checks), 'core' "
        "(the default), 'all', or 'reference' (one line per call). An unknown topic lists the topics.",
    )
    guide_p.add_argument(
        "--hosted",
        action="store_true",
        help="Drop lines true only for the local tools (marked <!-- local-only -->).",
    )
    # Slice 36: packs (the guide cut by purpose and style), the skill and the handoff.
    guide_p.add_argument("--pack", default=None, help="A purpose: prop, character, level, nature, showcase.")
    guide_p.add_argument("--style", default=None, help="With --pack: flat, toon, painted, realistic, neutral.")
    guide_p.add_argument("--packs", action="store_true", help="Print the index of packs as JSON.")
    # Slice 31: the form of a pack for a chat app with no tools (`--pack chat` is `--pack print --for-chat`).
    guide_p.add_argument("--for-chat", action="store_true", help="The pack's text for a chat app: links in place of chapters.")
    guide_p.add_argument("--base-url", default=None, help="With --for-chat: where the chapters are served (default: the guide in Gamewright's repository).")
    guide_p.add_argument("--process", default=None, help="With --for-chat: fdm (default), resin, resin_fine, nylon, metal or micro.")
    guide_p.add_argument("--inline", default=None, help="With --for-chat: chapters to write out in full, such as printing.")

    skill_p = sub.add_parser("skill", help="Write the meshwright skill (SKILL.md and one reference per purpose).")
    skill_p.add_argument("--out", required=True, help="Folder to write meshwright/SKILL.md into.")
    skill_p.add_argument("--check", action="store_true", help="Compare with the folder; exit 1 if stale.")
    skill_p.add_argument("--local", action="store_true", help="Keep lines true only for the local tools.")

    handoff_p = sub.add_parser("handoff", help="Print the handoff block for an asset script.")
    handoff_p.add_argument("script", help="Path to the asset script.")
    handoff_p.add_argument("--request", default=None)
    handoff_p.add_argument("--purpose", default=None)
    handoff_p.add_argument("--style", default=None)
    handoff_p.add_argument("--notes", default=None, help="JSON file of open notes.")
    handoff_p.add_argument("--out", default=None, help="The build's out folder (default out/<stem>/).")
    handoff_p.add_argument("--hosted", action="store_true", help="Put the script's text in the block.")

    mcp_p = sub.add_parser("mcp", help="Start the meshwright MCP server over stdio.")
    mcp_p.add_argument(
        "--library",
        default=None,
        help="Path to a meshwright library folder (overrides MESHWRIGHT_LIBRARY and ./library).",
    )

    lib_p = sub.add_parser("library", help="Search, inspect, and add entries to a meshwright library.")
    lib_p.add_argument(
        "--library",
        dest="library_parent",
        default=None,
        help="Path to a meshwright library folder (overrides MESHWRIGHT_LIBRARY and ./library).",
    )
    lib_sub = lib_p.add_subparsers(dest="lib_command", required=True)

    # meshwright library search
    search_p = lib_sub.add_parser("search", help="Search library entries by keyword and filters.")
    search_p.add_argument("query", nargs="*", help="Keyword search terms (optional).")
    search_p.add_argument("--library", dest="library_sub", default=None, help="Library folder path.")
    search_p.add_argument("--kind", choices=("asset", "part"), default=None, help="Filter by kind.")
    search_p.add_argument(
        "--tag",
        dest="tag_list",
        action="append",
        default=[],
        help="Require a tag (repeatable).",
    )
    search_p.add_argument(
        "--tags",
        default=None,
        help="Comma-separated required tags (all must match).",
    )
    search_p.add_argument("--min-width", type=float, default=None, help="Minimum width in metres.")
    search_p.add_argument("--max-width", type=float, default=None, help="Maximum width in metres.")
    search_p.add_argument("--min-height", type=float, default=None, help="Minimum height in metres.")
    search_p.add_argument("--max-height", type=float, default=None, help="Maximum height in metres.")
    search_p.add_argument("--min-depth", type=float, default=None, help="Minimum depth in metres.")
    search_p.add_argument("--max-depth", type=float, default=None, help="Maximum depth in metres.")
    search_p.add_argument(
        "--min-size",
        default=None,
        help='Minimum size JSON object (e.g. \'{"width": 0.5}\' or \'{"width": [0.5, 1.0]}\') or float.',
    )
    search_p.add_argument(
        "--max-size",
        default=None,
        help='Maximum size JSON object (e.g. \'{"width": 1.2}\') or float.',
    )
    search_p.add_argument(
        "--max-triangles",
        type=int,
        default=None,
        help="Maximum triangle count.",
    )
    search_p.add_argument("--limit", type=int, default=10, help="Maximum number of results (default: 10).")

    # meshwright library show NAME
    show_p = lib_sub.add_parser("show", help="Show a library entry's metadata, script, and sheet path.")
    show_p.add_argument("name", help="Library entry name.")
    show_p.add_argument("--library", dest="library_sub", default=None, help="Library folder path.")

    # meshwright library add SCRIPT ...
    add_p = lib_sub.add_parser("add", help="Build a script cleanly and add it to the library.")
    add_p.add_argument("script", help="Path to the Python asset or part script.")
    add_p.add_argument("--name", required=True, help="Entry name in the library.")
    add_p.add_argument("--description", required=True, help="Reader-oriented description of the entry.")
    add_p.add_argument(
        "--tags",
        default="",
        help="Comma-separated tags (e.g. 'furniture,wood,legs').",
    )
    add_p.add_argument(
        "--tag",
        dest="tag_list",
        action="append",
        default=[],
        help="Add a tag (repeatable).",
    )
    add_p.add_argument(
        "--kind",
        choices=("asset", "part"),
        default="asset",
        help="Entry kind: 'asset' (default) or 'part'.",
    )
    add_p.add_argument("--source", default="", help="Free-text provenance / acceptance note.")
    add_p.add_argument("--replace", action="store_true", help="Overwrite an existing entry with the same name.")
    add_p.add_argument(
        "--extra-file",
        dest="extra_files",
        action="append",
        default=[],
        help="Additional file (such as palette.json) to copy into the entry folder (repeatable).",
    )
    add_p.add_argument("--seed", type=int, default=0, help="Seed for the acceptance build (default: 0).")
    add_p.add_argument(
        "--timeout",
        type=float,
        default=DEFAULT_TIMEOUT_S,
        help=f"Subprocess timeout in seconds (default: {DEFAULT_TIMEOUT_S:g}).",
    )
    add_p.add_argument("--library", dest="library_sub", default=None, help="Library folder path.")

    # meshwright image import PATH --name NAME ...
    img_p = sub.add_parser("image", help="Import and inspect picture textures and decals.")
    img_sub = img_p.add_subparsers(dest="image_command", required=True)
    img_import_p = img_sub.add_parser(
        "import",
        help="Copy a PNG or JPEG into textures/<name>.<ext>, write metadata JSON, and render a check sheet.",
    )
    img_import_p.add_argument("path", help="Path to the source PNG or JPEG image (never modified).")
    img_import_p.add_argument("--name", required=True, help="Texture name referenced by mw.image(name).")
    img_import_p.add_argument(
        "--use",
        choices=("tile", "decal", "reference"),
        default="tile",
        help="Intended use: 'tile' (default), 'decal', or 'reference'.",
    )
    img_import_p.add_argument(
        "--size",
        type=float,
        default=1.0,
        help="Physical width of the picture in metres (default: 1.0).",
    )
    img_import_p.add_argument(
        "--source",
        default="",
        help="Optional provenance / prompt / credit note stored in <name>.json.",
    )
    img_import_p.add_argument(
        "--to",
        default=None,
        help="Target textures directory (default: ./textures).",
    )
    img_import_p.add_argument(
        "--max-kb",
        type=int,
        default=None,
        help="Optional maximum file size in KB for the imported copy (never modifies the original).",
    )

    # meshwright look-lab ...
    lab_p = sub.add_parser(
        "look-lab",
        help="Render a fast comparison grid of looks on the built-in room probe (or a subject script).",
    )
    lab_p.add_argument(
        "--looks",
        default=None,
        help='JSON list of look names or dial dicts (e.g. \'["flat","toon","painted","realistic"]\').',
    )
    lab_p.add_argument(
        "--base",
        default=None,
        help='Base look name or JSON dict for sweep or diff labels (e.g. \'{"preset":"toon"}\').',
    )
    lab_p.add_argument(
        "--sweep",
        default=None,
        help='JSON dict mapping 1 or 2 dials to value lists (e.g. \'{"detail":[0,0.5,1],"gloss":[-0.5,0.5]}\').',
    )
    lab_p.add_argument(
        "--materials",
        default=None,
        help="Up to 3 comma-separated material names for the probe (default: oak,iron,linen).",
    )
    lab_p.add_argument(
        "--subject",
        default=None,
        help="Optional asset script path to replace the built-in probe.",
    )
    lab_p.add_argument(
        "--out",
        default=None,
        help="Output directory for look_lab.png and look_lab.json (default: out/look_lab).",
    )
    lab_p.add_argument(
        "--looks-dir",
        default=None,
        help="Optional folder of saved/account look JSON files.",
    )
    lab_p.add_argument("--seed", type=int, default=0, help="Deterministic integer seed (default: 0).")

    # meshwright looks [QUERY] ...
    looks_p = sub.add_parser(
        "looks",
        help="List or search built-in and saved looks, rendering a labelled probe contact sheet.",
    )
    looks_p.add_argument(
        "query",
        nargs="?",
        default=None,
        help="Optional search words matching look name, labels, or description (e.g. 'warm painted').",
    )
    looks_p.add_argument(
        "--looks-dir",
        default=None,
        help="Optional folder of saved/account look JSON files (entries are marked own=true).",
    )
    looks_p.add_argument(
        "--out",
        default=None,
        help="Output directory for the labelled contact sheet PNG (default: out/looks).",
    )
    looks_p.add_argument(
        "--materials",
        default=None,
        help="Up to 3 comma-separated material names for the probe contact sheet (default: oak,iron,linen).",
    )

    # meshwright model import PATH --name NAME ... (slice 25)
    from meshwright._model_cli import add_model_parser

    add_model_parser(sub)

    return parser


def _collect_tags(tags_csv: str | None, tag_list: list[str]) -> list[str]:
    merged: list[str] = []
    if tags_csv:
        merged.extend(piece.strip() for piece in tags_csv.split(",") if piece.strip())
    for item in tag_list:
        merged.extend(piece.strip() for piece in item.split(",") if piece.strip())
    return merged


def _handle_library(args: argparse.Namespace) -> int:
    lib_dir = args.library_sub or args.library_parent

    if args.lib_command == "search":
        try:
            min_size = _merge_axis_flags(
                _parse_size_arg(args.min_size, "--min-size"),
                args.min_width,
                args.min_height,
                args.min_depth,
            )
            max_size = _merge_axis_flags(
                _parse_size_arg(args.max_size, "--max-size"),
                args.max_width,
                args.max_height,
                args.max_depth,
            )
            req_tags = _collect_tags(args.tags, args.tag_list) or None
            result = search_library(
                " ".join(args.query),
                kind=args.kind,
                tags=req_tags,
                min_size=min_size,
                max_size=max_size,
                max_triangles=args.max_triangles,
                limit=args.limit,
                library_dir=lib_dir,
            )
        except ValueError as exc:
            print(f"meshwright library search: {exc}", file=sys.stderr)
            return 2
        sys.stdout.write(json.dumps(result, indent=2) + "\n")
        return 0 if result.get("ok") else 1

    if args.lib_command == "show":
        result = get_entry(args.name, library_dir=lib_dir)
        sys.stdout.write(json.dumps(result, indent=2) + "\n")
        return 0 if result.get("ok") else 1

    if args.lib_command == "add":
        if args.timeout <= 0:
            print(
                f"meshwright library add: --timeout must be > 0 (got {args.timeout})",
                file=sys.stderr,
            )
            return 2
        tags = _collect_tags(args.tags, args.tag_list)
        result = add_to_library(
            Path(args.script),
            name=args.name,
            description=args.description,
            tags=tags,
            kind=args.kind,
            source=args.source,
            replace=args.replace,
            library_dir=lib_dir,
            extra_files=args.extra_files or None,
            seed=args.seed,
            timeout=args.timeout,
        )
        sys.stdout.write(json.dumps(result, indent=2) + "\n")
        return 0 if result.get("ok") else 1

    return 2


def main(argv: list[str] | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)

    if args.command == "mcp":
        from meshwright.mcp_server import run_server

        run_server(library_dir=args.library)
        return 0

    if args.command == "guide":
        from meshwright._guides import ALL, CHAPTERS, CORE, guide_text, is_section

        if args.for_chat or (args.pack or "").strip().lower() == "chat":
            from meshwright import _packs

            pack = args.pack if args.pack is not None else (None if args.topic else "print")
            try:
                sys.stdout.write(
                    guide_text(args.topic, pack=pack, style=args.style, for_chat=True, base_url=args.base_url,
                               process=args.process, inline=args.inline)
                )
            except ValueError as exc:
                print(f"meshwright guide: {exc}", file=sys.stderr)
                return 2
            key = "print" if (pack or "").strip().lower() == "chat" else pack
            return 0 if pack is None or _packs.is_known(key, args.style) else 2
        if args.packs or args.pack is not None or args.style is not None:
            from meshwright import _packs

            if args.packs:
                sys.stdout.write(json.dumps(_packs.guide_packs(), indent=2) + "\n")
                return 0
            sys.stdout.write(guide_text(pack=args.pack, style=args.style, hosted=args.hosted))
            return 0 if _packs.is_known(args.pack, args.style) else 2
        sys.stdout.write(guide_text(args.topic, hosted=args.hosted))
        known = args.topic is None or args.topic.strip().lower() in (CORE, ALL, *CHAPTERS) or is_section(args.topic)
        return 0 if known else 2

    if args.command == "skill":
        from meshwright import _skill

        stale = _skill.write(args.out, hosted=not args.local, check=args.check)
        if args.check:
            for p in stale:
                print(f"stale: {p}", file=sys.stderr)
            return 1 if stale else 0
        print(f"wrote {Path(args.out) / _skill.NAME} ({len(stale)} files changed)")
        return 0

    if args.command == "handoff":
        from meshwright._handoff import handoff

        try:
            sys.stdout.write(
                handoff(
                    args.script,
                    request=args.request,
                    purpose=args.purpose,
                    style=args.style,
                    notes=args.notes,
                    out_dir=args.out,
                    hosted=args.hosted,
                )
            )
        except FileNotFoundError as exc:
            print(f"Error: {exc}", file=sys.stderr)
            return 2
        return 0

    if args.command == "library":
        return _handle_library(args)

    if args.command == "model":
        from meshwright._model_cli import handle_model

        return handle_model(args)

    if args.command == "image":
        if args.image_command == "import":
            try:
                res = import_image(
                    args.path,
                    name=args.name,
                    use=args.use,
                    size=args.size,
                    source=args.source,
                    to=args.to,
                    max_kb=args.max_kb,
                )
            except (FileNotFoundError, ValueError, TypeError) as exc:
                print(f"meshwright image import: {exc}", file=sys.stderr)
                return 2
            sys.stdout.write(json.dumps(res, indent=2) + "\n")
            return 0
        return 2

    if args.command == "looks":
        try:
            res = list_looks(
                query=args.query,
                looks_dir=args.looks_dir,
                out_dir=args.out,
                materials=args.materials,
            )
        except (ValueError, TypeError, FileNotFoundError) as exc:
            print(f"meshwright looks: {exc}", file=sys.stderr)
            return 2
        sys.stdout.write(json.dumps(res, indent=2) + "\n")
        return 0

    if args.command == "look-lab":
        try:
            if args.looks is None:
                parsed_looks = None
            elif args.looks.strip().startswith("["):
                parsed_looks = json.loads(args.looks)
            else:
                parsed_looks = [s.strip() for s in args.looks.split(",") if s.strip()]
            parsed_base = (
                json.loads(args.base)
                if (args.base is not None and args.base.strip().startswith("{"))
                else args.base
            )
            parsed_sweep = json.loads(args.sweep) if args.sweep is not None else None
            res = run_look_lab(
                looks=parsed_looks,
                base=parsed_base,
                sweep=parsed_sweep,
                materials=args.materials,
                subject=args.subject,
                out_dir=args.out,
                looks_dir=args.looks_dir,
                seed=args.seed,
            )
        except (ValueError, TypeError, FileNotFoundError, json.JSONDecodeError) as exc:
            print(f"meshwright look-lab: {exc}", file=sys.stderr)
            return 2
        sys.stdout.write(json.dumps(res, indent=2) + "\n")
        return 0

    if args.command == "build":
        script_path = Path(args.script)
        if not script_path.is_file():
            print(f"meshwright build: script not found: {script_path}", file=sys.stderr)
            return 2
        if args.timeout <= 0:
            print(
                f"meshwright build: --timeout must be > 0 (got {args.timeout})",
                file=sys.stderr,
            )
            return 2
        try:
            norm_render = normalize_render_mode(args.render)
            norm_style = normalize_style(args.style)
            norm_quality = normalize_quality(args.quality)
            from meshwright._pack import normalize_pack

            norm_pack = normalize_pack(args.pack)
            norm_beside_view = normalize_render_mode(args.beside_view)
            if norm_beside_view in ("sheet", "view", "none", "clips") or norm_beside_view.startswith("film ") or norm_beside_view.startswith("focus:") or "," in norm_beside_view:
                raise ValueError(
                    f"beside_view: invalid view {args.beside_view!r}; expected a tile name"
                )
            norm_lineup_view = (
                normalize_lineup_view(args.lineup_view)
                if args.lineup_view is not None
                else None
            )
        except ValueError as exc:
            print(f"meshwright build: {exc}", file=sys.stderr)
            return 2

        if args.beside is not None and not Path(args.beside).is_file():
            print(
                f"meshwright build: reference image not found: {args.beside}",
                file=sys.stderr,
            )
            return 2

        parsed_seeds: list[int] | None = None
        if args.seeds is not None:
            try:
                parsed_seeds = parse_seeds(args.seeds)
            except ValueError as exc:
                print(f"meshwright build: {exc}", file=sys.stderr)
                return 2

        parsed_forms: list[str] | None = None
        if args.forms is not None:
            try:
                parsed_forms = parse_forms(args.forms)
            except ValueError as exc:
                print(f"meshwright build: {exc}", file=sys.stderr)
                return 2

        from meshwright._print import cli_options as _print_cli_options

        try:
            print_opts = _print_cli_options(args)
        except (ValueError, json.JSONDecodeError) as exc:
            print(f"meshwright build: {exc}", file=sys.stderr)
            return 2

        try:
            report, report_text = run_build(
                script_path,
                seed=args.seed,
                seeds=parsed_seeds,
                forms=parsed_forms,
                out_dir=args.out,
                timeout=args.timeout,
                render=norm_render,
                library_dir=args.library,
                beside=args.beside,
                beside_view=norm_beside_view,
                style=norm_style,
                look=args.look,
                looks_dir=args.looks_dir,
                quality=norm_quality,
                lineup_view=norm_lineup_view,
                pack=norm_pack,
                only=args.only,
                locate=args.locate,
                marks=args.marks,
                house_style=args.house_style,
                print_opts=print_opts,
            )
        except (ValueError, OSError) as exc:
            print(f"meshwright build: {exc}", file=sys.stderr)
            return 2
        if report.get("printed"):
            # Slice 34: what the script printed (also report["printed"]).
            sys.stderr.write(str(report["printed"]) + "\n")
        if getattr(args, "for_chat", False):
            from meshwright._chat import apply_to_report

            sys.stdout.write(apply_to_report(report, script_path))
            return 0 if report.get("ok") else 1
        sys.stdout.write(report_text)
        return 0 if report.get("ok") else 1

    if args.command == "locate":
        return _handle_locate(args)

    if args.command == "house-style":
        from meshwright._house_cli import handle as _handle_house

        return _handle_house(args)

    parser.print_help(sys.stderr)
    return 2


def _handle_locate(args: argparse.Namespace) -> int:
    import tempfile

    script_path = Path(args.script)
    if not script_path.is_file():
        print(f"meshwright locate: script not found: {script_path}", file=sys.stderr)
        return 2
    out = Path(args.out) if args.out else Path(tempfile.mkdtemp(prefix="mw_locate_"))
    try:
        report, report_text = run_build(
            script_path,
            seed=args.seed,
            out_dir=out,
            timeout=args.timeout,
            render="none",
            library_dir=args.library,
            style=normalize_style(args.style),
            look=args.look,
            locate=args.points,
            locate_only=True,
        )
    except (ValueError, OSError) as exc:
        print(f"meshwright locate: {exc}", file=sys.stderr)
        return 2
    sys.stdout.write(report_text)
    return 0 if report.get("ok") else 1


if __name__ == "__main__":
    sys.exit(main())
