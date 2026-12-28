"""Bookshelf asset example for meshwright."""

import random

import meshwright as mw


def _shade_hex(base_rgb: tuple[int, int, int], delta: int) -> str:
    r, g, b = (max(0, min(255, c + delta)) for c in base_rgb)
    return f"#{r:02x}{g:02x}{b:02x}"


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    shift = rng.randint(-14, 14)

    frame_color = _shade_hex((122, 82, 48), shift)
    shelf_color = _shade_hex((142, 98, 60), shift)
    back_color = _shade_hex((88, 58, 34), shift)

    width = 0.80
    height = 1.60
    depth = 0.30
    board = 0.025
    back_t = 0.015

    side_h = height - 2 * board
    inner_w = width - 2 * board
    inner_d = depth - back_t

    base = mw.box(width, board, depth, color=frame_color, name="base").place(
        "bottom", at=mw.ORIGIN
    )
    side_left = mw.box(board, side_h, depth, color=frame_color, name="side_left").place(
        "bottom_left", at=base.at("top_left")
    )
    side_right = mw.box(
        board, side_h, depth, color=frame_color, name="side_right"
    ).place("bottom_right", at=base.at("top_right"))
    top = mw.box(width, board, depth, color=frame_color, name="top").place(
        "bottom_left", at=side_left.at("top_left")
    )
    back = mw.box(inner_w, side_h, back_t, color=back_color, name="back").place(
        "bottom_back", at=base.at("top_back")
    )

    shelf_count = 3
    spacing = side_h / (shelf_count + 1)
    shelves = []
    for i in range(1, shelf_count + 1):
        shelf = mw.box(
            inner_w, board, inner_d, color=shelf_color, name=f"shelf_{i}"
        ).place("front", at=base.at("top_front").move(up=spacing * i))
        shelves.append(shelf)

    frame_group = mw.group("frame", base, top, side_left, side_right, back)
    shelves_group = mw.group("shelves", shelves)
    return mw.asset("bookshelf", frame_group, shelves_group, budget=300)
