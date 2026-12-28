"""Reusable planked wooden top part for meshwright."""

from __future__ import annotations

import random
from typing import Sequence

import meshwright as mw

DEFAULT_SHADES = ("#8a6a45", "#7d5f3e", "#94744d")


def make(
    width: float = 0.86,
    depth: float = 0.86,
    thickness: float = 0.05,
    boards: int = 4,
    gap: float = 0.01,
    shades: Sequence[mw.Color | str] | None = None,
    batten_color: mw.Color | str = "#4d3a28",
    seed: int = 0,
    name: str = "top",
) -> mw.Group:
    """Rectangular planked wooden top made of boards laid back to front with gaps and seeded shades.

    width: total left-to-right width in metres (default 0.86).
    depth: total front-to-back depth in metres (default 0.86).
    thickness: vertical thickness of the boards in metres (default 0.05).
    boards: number of boards laid side by side from back to front (default 4).
    gap: spacing between neighbouring boards in metres (default 0.01).
    shades: optional sequence of board colours; adjacent boards avoid repeating when 2+ shades are given.
    batten_color: colour for the recessed joinery battens connecting spaced boards underneath (default '#4d3a28').
    seed: integer seed for deterministic shade assignment (default 0).
    name: group name for the returned Group (default 'top').
    """
    if boards < 1:
        raise ValueError(f"planked_top: boards must be >= 1 (got {boards})")
    if gap < 0:
        raise ValueError(f"planked_top: gap must be >= 0 (got {gap})")
    board_d = (depth - gap * (boards - 1)) / boards
    if board_d <= 0:
        raise ValueError(
            f"planked_top: gap {gap} with {boards} boards leaves no depth inside {depth} m"
        )

    palette_shades = list(shades) if shades is not None else list(DEFAULT_SHADES)
    if not palette_shades:
        raise ValueError("planked_top: shades must contain at least one colour")

    rng = random.Random(seed)
    chosen: list[mw.Color | str] = []
    for _ in range(boards):
        if len(palette_shades) > 1 and chosen:
            choices = [c for c in palette_shades if c != chosen[-1]]
            chosen.append(rng.choice(choices))
        else:
            chosen.append(rng.choice(palette_shades))

    prefix = "" if name == "top" else f"{name}_"
    parts: list[mw.Part] = []
    prev: mw.Part | None = None
    for i, shade in enumerate(chosen):
        board = mw.box(width, thickness, board_d, color=shade, name=f"{prefix}board_{i + 1}")
        if prev is None:
            board = board.place("bottom_back", at=mw.ORIGIN)
        else:
            board = board.place("back", at=prev.at("front").move(front=gap))
        parts.append(board)
        prev = board

    # Recessed flush-bottom battens tie spaced boards into one solid piece without changing outer bounds.
    if boards > 1 and gap > 0:
        batten_h = thickness * 0.45
        batten_w = max(0.03, min(0.06, width * 0.08))
        batten_d = depth - board_d
        offset_x = max(batten_w, width * 0.28)
        if offset_x * 2 + batten_w < width:
            positions_x = (-offset_x, offset_x)
        else:
            positions_x = (0.0,)
        boards_group = mw.group("_tmp", parts)
        center = boards_group.at("bottom")
        for idx, dx in enumerate(positions_x):
            batten = mw.box(
                batten_w,
                batten_h,
                batten_d,
                color=batten_color,
                name=f"{prefix}batten_{idx + 1}",
            ).place("bottom", at=center.move(left=dx))
            parts.append(batten)

    return mw.group(name, parts).place("bottom", at=mw.ORIGIN)
