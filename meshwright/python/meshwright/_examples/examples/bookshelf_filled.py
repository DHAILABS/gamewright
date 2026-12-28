"""Filled bookshelf: books of seeded heights, thicknesses and colours packed along each shelf with
`mw.scatter(..., along=path)`, one shelf left part empty (`count=`), copies sharing meshes."""

from __future__ import annotations

import meshwright as mw


def _book(pal: mw.Palette, color: str, thick: float, tall: float, deep: float, name: str) -> mw.Group:
    """A hardback, spine to the front, with a gilt band standing just proud of the spine."""
    body = mw.box(thick, tall, deep, color=color, name=f"{name}_body").place("bottom", at=mw.ORIGIN)
    band = mw.box(thick * 0.8, 0.012, 0.0015, color=pal.gilt, name=f"{name}_band").place(
        "bottom_back", at=body.at("bottom_front").move(up=tall * 0.72)
    )
    return mw.group(name, body, band)


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "frame": "#7a5230",
            "shelf": "#8e623c",
            "back": "#583a22",
            "pages": "#e8dfc8",
            "gilt": "#c9a54a",
            "red": "#7c2a24",
            "green": "#2f4a33",
            "blue": "#28395a",
            "ochre": "#9a6a2a",
            "black": "#2a2622",
        }
    )
    width, height, depth = 0.80, 1.60, 0.30
    board, back_t = 0.025, 0.015
    side_h = height - 2 * board
    inner_w = width - 2 * board
    inner_d = depth - back_t

    base = mw.box(width, board, depth, color=pal.frame, name="base").place("bottom", at=mw.ORIGIN)
    side_left = mw.box(board, side_h, depth, color=pal.frame, name="side_left").place(
        "bottom_left", at=base.at("top_left")
    )
    side_right = mw.box(board, side_h, depth, color=pal.frame, name="side_right").place(
        "bottom_right", at=base.at("top_right")
    )
    top = mw.box(width, board, depth, color=pal.frame, name="top").place("bottom_left", at=side_left.at("top_left"))
    back = mw.box(inner_w, side_h, back_t, color=pal.back, name="back").place("bottom_back", at=base.at("top_back"))
    gap = side_h / 4
    shelves = [
        mw.box(inner_w, board, inner_d, color=pal.shelf, name=f"shelf_{i}").place(
            "front", at=base.at("top_front").move(up=gap * i)
        )
        for i in (1, 2, 3)
    ]

    books = [
        _book(pal, pal.red, 0.034, 0.24, 0.17, "red_book"),
        _book(pal, pal.green, 0.026, 0.21, 0.15, "green_book"),
        _book(pal, pal.blue, 0.042, 0.27, 0.19, "blue_book"),
        _book(pal, pal.ochre, 0.022, 0.19, 0.14, "ochre_book"),
        _book(pal, pal.black, 0.03, 0.23, 0.16, "black_book"),
    ]
    # A line along the top of each shelf, 1 cm in from its front edge plus half a book's depth.
    def line(surface: mw.Part) -> mw.Path:
        y = surface.at("top").y
        z = surface.at("top_front").z - 0.01 - 0.095
        return mw.path([(-inner_w / 2 + 0.004, y, z), (inner_w / 2 - 0.004, y, z)], smooth=False)

    # One call for the full shelves (every copy shares one set of meshes) ...
    full = mw.scatter(
        books,
        along=[line(base), line(shelves[0]), line(shelves[2])],
        over=[base, shelves[0], shelves[2]],
        spacing=0.002,
        scale=(0.9, 1.08),
        turn=0.0,
        sink=0.0,
        name="books",
        seed=seed,
    )
    # ... and a count on the middle shelf leaves gaps between its books.
    some = mw.scatter(
        books,
        along=line(shelves[1]),
        over=shelves[1],
        count=11,
        spacing=0.002,
        scale=(0.9, 1.08),
        turn=0.0,
        sink=0.0,
        name="books_some",
        seed=seed,
    )

    frame = mw.group("frame", base, top, side_left, side_right, back)
    return mw.asset(
        "bookshelf_filled",
        frame,
        mw.group("shelves", shelves),
        full,
        some,
        budget=1200,
        # Toon draws an outline round every copy (copies are not shared there).
        outline_budget=2500,
        palette=pal,
    )
