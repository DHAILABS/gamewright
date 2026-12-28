"""`meshwright model import` (slice 25), kept apart from cli.py so parallel slices merge cleanly."""

from __future__ import annotations

import argparse
import json
import sys
from typing import Any


def add_model_parser(sub: Any) -> None:
    model_p = sub.add_parser("model", help="Import existing models (glb, OBJ) to use as parts or references.")
    model_sub = model_p.add_subparsers(dest="model_command", required=True)
    imp = model_sub.add_parser(
        "import",
        help="Copy a .glb or .obj into models/<name>.<ext>, write <name>.json and a check image.",
    )
    imp.add_argument("path", help="Path to the source .glb or .obj (never modified).")
    imp.add_argument("--name", required=True, help="Model name used by mw.mesh(name) / mw.reference(name).")
    imp.add_argument("--source", default="", help="Where the model came from (author, licence, tool).")
    imp.add_argument("--size", type=float, default=None, help="Default longest side in metres for mw.mesh.")
    imp.add_argument("--scale", type=float, default=None, help="Default scale factor (e.g. 0.01 for centimetres).")
    imp.add_argument("--to", default=None, help="Target folder (default: ./models).")


def handle_model(args: argparse.Namespace) -> int:
    from meshwright._model import import_model

    if args.model_command != "import":
        return 2
    try:
        res = import_model(
            args.path,
            name=args.name,
            source=args.source,
            size=args.size,
            scale=args.scale,
            to=args.to,
        )
    except (FileNotFoundError, ValueError, TypeError) as exc:
        print(f"meshwright model import: {exc}", file=sys.stderr)
        return 2
    sys.stdout.write(json.dumps(res, indent=2) + "\n")
    return 0
