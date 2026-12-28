"""Slice 38b: a library asset (or any built Asset) placed inside your own asset.

`lib.asset("barrel").build(seed)` returns an Asset. Given to `mw.asset(...)` or `mw.group(...)`, it
becomes a Group named after the asset; `asset.group("barrel_left")` names it. Every name inside gets
the group's name and `_` as a prefix (`barrel_left_body`), so two copies never collide.

The worker folds advice warnings on parts that came from a library entry into one warning per
entry and code (`fold_library_warnings`); defects stay as they are.
"""

from __future__ import annotations

import functools
import re
from types import ModuleType
from typing import Any

from meshwright import _core


def _asset_group(self: Any, name: str | None = None) -> Any:
    """This asset as a Group to place inside another asset, named `name` (else the asset's name).

    Every part, group, socket and collider name inside gets the group's name as a prefix
    (`barrel_left_body`), so give two copies two names. The group moves, turns, places and scales as
    any group. Colours and materials stay on the parts; style, look, palette, budget and clips stay
    with the outer asset.
    """
    return _core._asset_group(self, name)


def install() -> None:
    _core.Asset.group = _asset_group  # type: ignore[attr-defined]


def tag_module(module: ModuleType, entry: str) -> ModuleType:
    """Make `module.build(...)` mark the Asset it returns as built from library entry `entry`."""
    build = getattr(module, "build", None)
    if build is None or not callable(build) or getattr(build, "_mw_library_tagged", False):
        return module

    @functools.wraps(build)
    def _tagged_build(*args: Any, **kwargs: Any) -> Any:
        # Slice 39c: the outer script's `mw.allow`/`mw.expect_*` made before this call stay with the
        # outer asset; the entry's own `mw.asset(...)` takes only those the entry makes.
        _core._stash_pending_checks()
        try:
            made = build(*args, **kwargs)
        finally:
            _core._unstash_pending_checks()
        if isinstance(made, _core.Asset):
            return _core._asset_with_library(made, entry)
        return made

    _tagged_build._mw_library_tagged = True  # type: ignore[attr-defined]
    module.build = _tagged_build  # type: ignore[attr-defined]
    return module


_DUP = re.compile(r'duplicate name "([^"]+)"')


def duplicate_hint(exc: BaseException) -> str | None:
    """A better message when a duplicate name is an asset placed twice under its own name."""
    m = _DUP.search(str(exc))
    if not m:
        return None
    name = m.group(1)
    for rec in _core._nested_assets():
        if name == rec["group"] or name in rec["names"]:
            return (
                f"{exc} (an asset placed twice under one name: give each copy its own, "
                f'e.g. lib.asset("{rec["asset"]}").build(seed).group("{rec["asset"]}_2"))'
            )
    return None


# ---------------------------------------------------------------------------------------------
# Folding advice warnings on library parts
# ---------------------------------------------------------------------------------------------


def _owners() -> dict[str, tuple[str, str]]:
    """Part name -> (library entry, group) for every name inside a placed library asset.

    The last record wins: an asset placed inside another is recorded before the outer one, so a
    part belongs to the entry the caller placed.
    """
    out: dict[str, tuple[str, str]] = {}
    for rec in _core._nested_assets():
        lib = rec.get("library")
        if not lib:
            continue
        for n in [rec["group"], *rec["names"]]:
            out[n] = (lib, rec["group"])
    return out


def _named_parts(w: dict[str, Any]) -> list[str]:
    names: list[str] = []
    if isinstance(w.get("part"), str):
        names.append(w["part"])
    if isinstance(w.get("node"), str):
        names.append(w["node"])
    if isinstance(w.get("parts"), list):
        names.extend(p for p in w["parts"] if isinstance(p, str))
    for cl in w.get("clusters") or []:
        if isinstance(cl, dict):
            names.extend(p for p in cl.get("parts", []) if isinstance(p, str))
    return names


def drop_nested_off_palette(check: dict[str, Any]) -> dict[str, Any]:
    """Slice 39c: a placed asset's parts keep their own colours, so the outer palette never judges them.

    `off_palette` entries on parts inside a placed asset (a library barrel's iron hoops, whose `iron`
    differs from the outer palette's) are dropped, the message is rewritten for those left, and a
    warning with none left goes.
    """
    warnings = check.get("warnings")
    if not warnings:
        return check
    nested = {n for rec in _core._nested_assets() for n in [rec["group"], *rec["names"]]}
    if not nested:
        return check
    kept: list[Any] = []
    for w in warnings:
        entries = w.get("off_palette") if isinstance(w, dict) and w.get("code") == "off_palette" else None
        if not isinstance(entries, list):
            kept.append(w)
            continue
        own = [e for e in entries if not (isinstance(e, dict) and e.get("part") in nested)]
        if len(own) == len(entries):
            kept.append(w)
            continue
        if not own:
            continue
        w["off_palette"] = own
        summary = []
        for e in own:
            col = e.get("color") or {}
            name, hexv = col.get("name"), col.get("hex")
            summary.append(f"{e.get('part')} ({name}: {hexv})" if name else f"{e.get('part')} ({hexv})")
        w["message"] = f"Found {len(own)} off-palette colour(s): {', '.join(summary)}."
        kept.append(w)
    check["warnings"] = kept
    return check


def fold_library_warnings(check: dict[str, Any]) -> dict[str, Any]:
    """Fold advice warnings on parts from library entries: one per entry and code.

    A warning is folded only when it is advice and every part it names came from one library
    entry. The folded warning keeps the code and class, names the entry (`library`), lists the
    groups it was placed as (`groups`) and the parts (`parts`), counts the warnings it stands for
    (`count`) and is marked `"from_library": true`. Nothing changes when no library asset was placed.
    """
    warnings = check.get("warnings")
    if not warnings:
        return check
    owners = _owners()
    if not owners:
        return check
    # Slice 39b: a collision warning names a collision shape; it counts by the parts the shape covers.
    shapes: dict[str, list[str]] = {}
    col = check.get("collision")
    if isinstance(col, dict):
        for s in col.get("shapes") or []:
            if isinstance(s, dict) and isinstance(s.get("name"), str) and s.get("parts"):
                shapes[s["name"]] = [p for p in s["parts"] if isinstance(p, str)]
    kept: list[dict[str, Any]] = []
    folded: dict[tuple[str, str], dict[str, Any]] = {}
    for w in warnings:
        if not isinstance(w, dict) or w.get("class") != "advice":
            kept.append(w)
            continue
        names = _named_parts(w)
        if shapes and str(w.get("code", "")).startswith("collision_"):
            names = [p for n in names for p in (shapes.get(n) or [n])]
        entries = {owners[n][0] for n in names if n in owners}
        if not names or len(entries) != 1 or any(n not in owners for n in names):
            kept.append(w)
            continue
        entry = entries.pop()
        key = (entry, str(w.get("code")))
        f = folded.get(key)
        if f is None:
            f = {
                "code": w.get("code"),
                "class": "advice",
                "from_library": True,
                "library": entry,
                "groups": [],
                "parts": [],
                "count": 0,
                "first_message": w.get("message", ""),
            }
            folded[key] = f
            kept.append(f)
        f["count"] += 1
        for n in names:
            g = owners[n][1]
            if g not in f["groups"]:
                f["groups"].append(g)
            if n not in f["parts"]:
                f["parts"].append(n)
    for (entry, code), f in folded.items():
        f["message"] = (
            f"{code} on {len(f['parts'])} part(s) of library entry {entry!r} "
            f"(placed as {', '.join(f['groups'])}): advice from inside the library entry, folded into one "
            f"warning; fix it in the entry, or leave it. First: {f.pop('first_message')}"
        )
    check["warnings"] = kept
    return check
