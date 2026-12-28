"""Slice 9c: a library entry carries the models and pictures its script uses.

`add_to_library` stages the script's `models/` and `textures/` folders beside the staged script so
the build finds them, then copies exactly the files the build used (matched by sha256) into the
entry as `models/<file>` (+ `<stem>.json`) and `textures/<file>` (+ `<name>.json`). An entry's
script finds them there because `mw.mesh` and `mw.image` look in `models/` and `textures/` beside
the script that calls them. Nothing is ever written at the top of an entry folder except the files
the library always wrote (the hosted service keeps its own `model.glb` there).
"""

from __future__ import annotations

import hashlib
import json
import shutil
from pathlib import Path
from typing import Any, Mapping, Sequence

_MODEL_EXTS = (".glb", ".obj")
_IMAGE_EXTS = (".png", ".jpg", ".jpeg")
_STAGE_EXTS = _MODEL_EXTS + _IMAGE_EXTS + (".json",)


class LibraryFileError(ValueError):
    """A model or picture the build used could not be found to copy into the entry."""


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def stage_script_folders(origin: Path | None, dest: Path) -> None:
    """Copy `origin/models` and `origin/textures` (model, picture and json files only) into `dest`."""
    if origin is None:
        return
    for sub in ("models", "textures"):
        src = origin / sub
        if not src.is_dir():
            continue
        target = dest / sub
        for f in sorted(src.iterdir()):
            if f.is_file() and f.suffix.lower() in _STAGE_EXTS:
                target.mkdir(parents=True, exist_ok=True)
                shutil.copy2(f, target / f.name)


def _search_folders(bases: Sequence[Path], sub: str) -> list[Path]:
    out: list[Path] = []
    for b in bases:
        for folder in (b / sub, b):
            if folder not in out:
                out.append(folder)
    return out


def _find_by_hash(folders: Sequence[Path], file_name: str, sha: str | None) -> Path | None:
    for folder in folders:
        cand = folder / file_name
        if cand.is_file() and (not sha or sha256_file(cand) == sha):
            return cand
    return None


def _json_beside(path: Path, stem: str) -> Path | None:
    cand = path.parent / f"{stem}.json"
    return cand if cand.is_file() else None


def collect_used_files(report: Mapping[str, Any], bases: Sequence[Path]) -> list[tuple[Path, str]]:
    """The files a build used, as (source path, path inside the entry), models then pictures.

    Raises LibraryFileError when a model or picture named in the report is not found with the
    same hash in any of `bases` (their `models/` / `textures/` folders or the folder itself).
    """
    wanted: list[tuple[Path, str]] = []
    seen: set[str] = set()

    def add(src: Path, rel: str) -> None:
        if rel not in seen:
            seen.add(rel)
            wanted.append((src, rel))

    model_items: list[Mapping[str, Any]] = [m for m in (report.get("models") or []) if isinstance(m, Mapping)]
    ref = report.get("reference")
    if isinstance(ref, Mapping):
        model_items.append(ref)
    model_folders = _search_folders(bases, "models")
    for m in model_items:
        file_name = str(m.get("file") or "")
        if not file_name or file_name.startswith("library:"):
            continue
        name = Path(file_name).name
        found = _find_by_hash(model_folders, name, m.get("sha256"))
        if found is None:
            raise LibraryFileError(
                f"model {name!r} used by the script was not found (with sha256 {m.get('sha256')}) in "
                + ", ".join(str(f) for f in model_folders)
            )
        add(found, f"models/{name}")
        meta = _json_beside(found, found.stem)
        if meta is not None:
            add(meta, f"models/{meta.name}")

    image_folders = _search_folders(bases, "textures")
    for img in report.get("images") or []:
        if not isinstance(img, Mapping):
            continue
        name = str(img.get("name") or "")
        sha = img.get("sha256")
        if not name or str(img.get("source") or "").startswith("meshwright built-in"):
            continue  # slice 34: part.text() pictures are made by the engine, not read from a file
        found: Path | None = None
        for folder in image_folders:
            meta_path = folder / f"{name}.json"
            names: list[str] = []
            if meta_path.is_file():
                try:
                    meta = json.loads(meta_path.read_text(encoding="utf-8"))
                    if isinstance(meta, dict) and isinstance(meta.get("file"), str):
                        names.append(Path(meta["file"]).name)
                except (OSError, json.JSONDecodeError):
                    pass
            names += [f"{name}{ext}" for ext in _IMAGE_EXTS]
            for n in names:
                cand = folder / n
                if cand.is_file() and (not sha or sha256_file(cand) == sha):
                    found = cand
                    break
            if found is not None:
                break
        if found is None:
            raise LibraryFileError(
                f"picture {name!r} used by the script was not found (with sha256 {sha}) in "
                + ", ".join(str(f) for f in image_folders)
            )
        add(found, f"textures/{found.name}")
        meta = _json_beside(found, name)
        if meta is not None:
            add(meta, f"textures/{meta.name}")
    return wanted


def copy_used_files(files: Sequence[tuple[Path, str]], entry_dir: Path) -> list[str]:
    """Copy the collected files into an entry folder; return their paths inside the entry."""
    out: list[str] = []
    for src, rel in files:
        dest = entry_dir / rel
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dest)
        out.append(rel)
    return out
