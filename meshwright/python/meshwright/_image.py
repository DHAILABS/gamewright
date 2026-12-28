"""Image texture import, metadata, and script-relative resolution for meshwright."""

from __future__ import annotations

import json
import os
import re
from pathlib import Path
from typing import Any, Sequence

from meshwright._core import _analyze_import_image

VALID_IMAGE_USES = ("tile", "decal", "reference")
_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]*$")
_IMAGE_EXTS = (".png", ".jpg", ".jpeg")


class ImageMissingError(FileNotFoundError):
    """Raised when `mw.image(name)` cannot find `textures/<name>.*` beside the script."""

    def __init__(self, image_name: str, textures_dir: Path) -> None:
        self.image_name = image_name
        self.textures_dir = textures_dir
        msg = f"image {image_name!r} not found in {str(textures_dir)!r}; " + missing_image_advice(image_name)
        super().__init__(msg)


def missing_image_advice(image_name: str) -> str:
    """How to supply a missing picture, worded for the route the build came by (slice 34, finding 5.5).

    `MESHWRIGHT_ROUTE` names the route: `hosted` (the hosted service's MCP tools, which take pictures in
    their `pictures` argument), `mcp` (this package's own MCP server, set by it, with its `import_image`
    tool), or anything else for the command line.
    """
    route = os.environ.get("MESHWRIGHT_ROUTE", "").strip().lower()
    if route == "hosted":
        return f"send the picture with the script in the tool's pictures argument, named {image_name!r}"
    if route == "mcp":
        return f"import it with the import_image tool (path=<the image file>, name={image_name!r})"
    return f"import it with: meshwright image import PATH --name {image_name}"


def validate_image_name(name: str) -> str:
    if not isinstance(name, str) or not name.strip():
        raise ValueError("name: image name must be a non-empty string")
    tok = name.strip()
    if not _NAME_RE.match(tok):
        raise ValueError(
            f"name: invalid image name {name!r}; use only letters, digits, '_' and '-' "
            "(starting with a letter or digit)"
        )
    return tok


def normalize_image_use(use: str) -> str:
    if not isinstance(use, str):
        raise TypeError(f"use: expected a str, got {type(use).__name__}")
    tok = use.strip().lower()
    if tok not in VALID_IMAGE_USES:
        raise ValueError(
            f"use: unknown image use {use!r}; valid values are 'tile', 'decal', or 'reference'"
        )
    return tok


def import_image(
    path: str | os.PathLike[str],
    *,
    name: str,
    use: str = "tile",
    size: float = 1.0,
    source: str = "",
    to: str | os.PathLike[str] | None = None,
    max_kb: int | None = None,
) -> dict[str, Any]:
    """Import a PNG or JPEG picture into `textures/` (or `to`), analyze it, and write a check sheet.

    Never modifies or removes the original file at `path`.
    """
    clean_name = validate_image_name(name)
    clean_use = normalize_image_use(use)
    if isinstance(size, bool) or not isinstance(size, (int, float)) or size <= 0.0:
        raise ValueError(f"size: invalid value {size!r}; must be a finite number > 0")
    size_m = float(size)
    if not (size_m == size_m and size_m < float("inf")):
        raise ValueError(f"size: invalid value {size!r}; must be a finite number > 0")
    if max_kb is not None and (isinstance(max_kb, bool) or not isinstance(max_kb, int) or max_kb <= 0):
        raise ValueError(f"max_kb: invalid value {max_kb!r}; must be a positive int")

    src_path = Path(path)
    if not src_path.is_file():
        raise FileNotFoundError(f"import_image: source picture not found: {src_path}")

    raw_bytes = src_path.read_bytes()
    analyzed = _analyze_import_image(
        clean_name, raw_bytes, clean_use, size_m, str(source or ""), max_kb=max_kb
    )
    info = json.loads(analyzed["json"])
    check_jpg: bytes = analyzed["check_jpg"]
    out_bytes: bytes = analyzed["image_bytes"]

    ext = "png" if info["format"] == "png" else "jpg"
    dest_dir = Path(to) if to is not None else (Path.cwd() / "textures")
    dest_dir.mkdir(parents=True, exist_ok=True)

    dest_img = dest_dir / f"{clean_name}.{ext}"
    dest_meta = dest_dir / f"{clean_name}.json"
    dest_check = dest_dir / f"{clean_name}_check.jpg"

    # Write imported copy without modifying the source file.
    dest_img.write_bytes(out_bytes)
    dest_check.write_bytes(check_jpg)

    meta = {
        "name": clean_name,
        "file": dest_img.name,
        "use": clean_use,
        "size_m": info["size_m"],
        "width": info["width"],
        "height": info["height"],
        "has_alpha": info["has_alpha"],
        "bytes": info["bytes"],
        "source": info["source"],
        "sha256": info["sha256"],
        "analysis": info["analysis"],
        "warnings": info["warnings"],
    }
    dest_meta.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")

    return {
        "ok": True,
        "name": clean_name,
        "use": clean_use,
        "size_m": info["size_m"],
        "width": info["width"],
        "height": info["height"],
        "has_alpha": info["has_alpha"],
        "bytes": info["bytes"],
        "source": info["source"],
        "sha256": info["sha256"],
        "analysis": info["analysis"],
        "warnings": info["warnings"],
        "files": {
            "image": str(dest_img),
            "meta": str(dest_meta),
            "check": str(dest_check),
        },
    }


def resolve_image_files(
    name: str, search_bases: Sequence[Path]
) -> tuple[Path, dict[str, Any] | None]:
    """Locate `textures/<name>.<ext>` (and optional `<name>.json`) relative to script folders."""
    clean_name = validate_image_name(name)
    searched: list[Path] = []
    for base in search_bases:
        tex_dir = base / "textures"
        if tex_dir in searched:
            continue
        searched.append(tex_dir)
        if not tex_dir.is_dir():
            continue
        meta_path = tex_dir / f"{clean_name}.json"
        meta: dict[str, Any] | None = None
        if meta_path.is_file():
            try:
                loaded = json.loads(meta_path.read_text(encoding="utf-8"))
                if isinstance(loaded, dict):
                    meta = loaded
            except (OSError, json.JSONDecodeError):
                meta = None
            if meta is not None and isinstance(meta.get("file"), str):
                candidate = tex_dir / meta["file"]
                if candidate.is_file():
                    return candidate, meta
        for ext in _IMAGE_EXTS:
            candidate = tex_dir / f"{clean_name}{ext}"
            if candidate.is_file():
                return candidate, meta

    primary_dir = searched[0] if searched else (Path.cwd() / "textures")
    raise ImageMissingError(clean_name, primary_dir)
