"""Slice 37: `meshwright house-style <step>`, the house style interview on the command line.

    meshwright house-style looks [--subject S] [--looks toon,storybook,...]
    meshwright house-style tune --base storybook [--dials realism,chunkiness,softness]
    meshwright house-style palette --image shot.png | --colors "wood=#8a5a2b,accent:accent=#c03a2b" | --from-look storybook
    meshwright house-style save NAME --look LOOK --palette out/house_style/house_style_palette.json [--words "..."]
    meshwright house-style check out/barrel
    meshwright house-style show [house_style.json]

Each step writes `house_style_<step>.png` (its sheet) and `.json` into `--out` (default
`out/house_style`) and prints the JSON. A LOOK is a name or a JSON dial dict.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any


def add_parser(sub: Any) -> None:
    p = sub.add_parser("house-style", help="The house style interview: looks, tune, palette, save; and check, show.")
    p.add_argument("step", choices=("looks", "tune", "palette", "save", "check", "show"))
    p.add_argument("target", nargs="?", default=None, help="save: the name; check: a build's out folder or report.json; show: a file.")
    p.add_argument("--subject", default=None, help="The reference asset's script (default: the loot chest).")
    p.add_argument("--looks", default=None, help="looks: comma-separated look names (default: six across the catalogue).")
    p.add_argument("--base", default=None, help="tune: the chosen look (a name or JSON).")
    p.add_argument("--dials", default=None, help="tune: two or three dials (default realism,chunkiness,softness).")
    p.add_argument("--colors", default=None, help="palette: 'name=#hex' or 'name:role=#hex', comma-separated.")
    p.add_argument("--image", default=None, help="palette: a game screenshot (PNG or JPEG).")
    p.add_argument("--from-look", default=None, help="palette: the chosen look; colours from the reference asset's materials.")
    p.add_argument("--count", type=int, default=8, help="palette --image: how many colours (at most 12).")
    p.add_argument("--look", default=None, help="save: the look (a name or JSON).")
    p.add_argument("--palette", default=None, help="save: a JSON list, or the palette step's JSON file.")
    p.add_argument("--words", default="", help="save: a few words for critics ('chunky, warm, storybook').")
    p.add_argument("--budgets", default=None, help="save: JSON, e.g. '{\"prop\": {\"triangles\": 3000}}'.")
    p.add_argument("--screenshot", action="append", default=None, help="save: a game screenshot to keep (repeatable).")
    p.add_argument("--to", default=None, help="save: the folder of the scripts (default: the current folder).")
    p.add_argument("--house-style", default=None, help="check: the house style (default: the one the build used).")
    p.add_argument("--library", default=None, help="The library (save writes an entry there; NAME lookups).")
    p.add_argument("--out", default=None, help="Folder for the sheets (default out/house_style).")
    p.add_argument("--seed", type=int, default=0)


def _look_arg(raw: str | None) -> Any:
    if raw is None:
        return None
    t = raw.strip()
    return json.loads(t) if t.startswith("{") else t


def _colors_arg(raw: str) -> list[Any]:
    out: list[Any] = []
    for item in raw.split(","):
        item = item.strip()
        if not item:
            continue
        if "=" in item:
            left, hx = item.split("=", 1)
            name, _, role = left.partition(":")
            out.append({"name": name.strip(), "role": role.strip() or None, "hex": hx.strip()})
        else:
            out.append(item)
    return out


def _palette_arg(raw: str) -> list[Any]:
    t = raw.strip()
    p = Path(t)
    data = json.loads(p.read_text(encoding="utf-8")) if p.is_file() else (json.loads(t) if t[:1] in "[{" else _colors_arg(t))
    if isinstance(data, dict):
        data = data.get("palette") or (data.get("house_style") or {}).get("palette")
    if not isinstance(data, list):
        raise ValueError("--palette: expected a list of colours or the palette step's JSON")
    return data


def handle(args: argparse.Namespace) -> int:
    from meshwright import _house_style as hs

    out = args.out or str(Path.cwd() / "out" / "house_style")
    try:
        if args.step == "show":
            style = hs.HouseStyle.load(args.target or Path.cwd() / hs.FILE_NAME)
            res: dict[str, Any] = {"ok": True, "house_style": style.to_dict(), "file": style.source}
        elif args.step == "looks":
            looks = [s.strip() for s in args.looks.split(",") if s.strip()] if args.looks else None
            res = hs.interview_looks(subject=args.subject, looks=looks, out_dir=out, seed=args.seed, library_dir=args.library)
        elif args.step == "tune":
            if args.base is None:
                raise ValueError("tune: give --base (the look chosen at the looks step)")
            dials = [s.strip() for s in args.dials.split(",") if s.strip()] if args.dials else None
            res = hs.interview_tune(_look_arg(args.base), dials=dials, subject=args.subject, out_dir=out, seed=args.seed, library_dir=args.library)
        elif args.step == "palette":
            res = hs.interview_palette(
                colors=_colors_arg(args.colors) if args.colors else None,
                image=args.image,
                look=_look_arg(args.from_look),
                subject=args.subject,
                count=args.count,
                seed=args.seed,
                out_dir=out,
                library_dir=args.library,
            )
        elif args.step == "save":
            if not args.target or args.look is None or args.palette is None:
                raise ValueError("save: give NAME, --look and --palette")
            res = hs.interview_save(
                args.target,
                look=_look_arg(args.look),
                palette=_palette_arg(args.palette),
                words=args.words,
                budgets=json.loads(args.budgets) if args.budgets else None,
                screenshots=args.screenshot,
                to=args.to,
                library_dir=args.library,
                library=args.library is not None,
                subject=args.subject,
                out_dir=out,
                seed=args.seed,
            )
        else:
            if not args.target:
                raise ValueError("check: give a build's out folder or report.json")
            res = hs.house_style_check(args.target, house_style=args.house_style, out_dir=args.out, library_dir=args.library)
    except (ValueError, TypeError, FileNotFoundError, json.JSONDecodeError) as exc:
        print(f"meshwright house-style {args.step}: {exc}", file=sys.stderr)
        return 2
    sys.stdout.write(json.dumps(res, indent=2) + "\n")
    return 0
