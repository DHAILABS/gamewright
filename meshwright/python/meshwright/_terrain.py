"""Slice 26: terrain tiles, splat layers, carved paths and cliffs.

`mw.terrain`, `mw.splat`, `mw.carve` and `mw.cliff` live in the Rust core; this module re-exports
them and installs `Part.height_at` / `Group.height_at`.
"""

from __future__ import annotations

from meshwright import _core
from meshwright._core import Carve, Cliff, Splat, carve, cliff, splat, terrain

__all__ = ["Carve", "Cliff", "Splat", "carve", "cliff", "splat", "terrain"]


def _height_at(self: _core.Part | _core.Group, x: float, z: float) -> float:
    """Height of this shape's highest surface straight above or below `(x, z)` (metres).

    Use it to stand props on a terrain: `post.place("bottom", at=(x, ground.height_at(x, z), z))`.
    Raises ValueError when no surface covers `(x, z)`.
    """
    y = _core._height_at(self, float(x), float(z))
    if y is None:
        name = getattr(self, "name", None)
        raise ValueError(f"height_at: no surface of {name!r} covers x={x}, z={z}")
    return y


def install() -> None:
    _core.Part.height_at = _height_at  # type: ignore[attr-defined]
    _core.Group.height_at = _height_at  # type: ignore[attr-defined]
