"""Slice 9c: `mw.section(..., w_along="left")` names the direction a loft section's width runs.

Without it, w runs along the asset's left-right, unless the path runs left-right; then it lies
flat across the path (see `crates/meshwright-core/src/loft_axes.rs`).
"""

from __future__ import annotations

from typing import Any

from meshwright import _core


def section(at: Any, width: Any, height: Any, *, round: Any = None, w_along: str | None = None) -> _core.Section:
    made = _core.section(at, width, height, round=round)
    if w_along is None:
        return made
    if not isinstance(w_along, str):
        raise TypeError(f"w_along: got {type(w_along).__name__} {w_along!r}; expected a direction name such as 'left'")
    return _core._section_w_along(made, w_along)


section.__doc__ = (_core.section.__doc__ or "Create a loft cross-section.") + (
    "\n\n`w_along=\"left\"` (or \"front\", \"up\", ...) names the direction the width runs along;"
    " without it w runs left-right, unless the path runs left-right."
)
