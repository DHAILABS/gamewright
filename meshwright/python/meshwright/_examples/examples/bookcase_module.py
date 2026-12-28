"""Modular 1 m tiled bookcase with wood grain, chipped wear, and three forms."""

from __future__ import annotations

import meshwright as mw

FORMS = ("full", "empty", "broken")


def _book_row(
    rng: mw.Random,
    shelf: mw.Part,
    inner_w: float,
    pal: mw.Palette,
    row_name: str,
    count: int,
    seed: int,
    *,
    sparse: bool = False,
) -> mw.Part:
    book_colors = [pal.crimson, pal.forest, pal.navy, pal.ochre, pal.parchment]
    textures = ["cloth", "leather"]
    shades = rng.shades(book_colors, count)

    books: list[mw.Part] = []
    # Leave a small neat gap from the side cheeks
    x_cursor = -inner_w * 0.5 + 0.03
    max_x = inner_w * 0.5 - 0.03
    y_base = shelf.at("top").y
    z_back = shelf.at("back").z + 0.015

    for i in range(count):
        bw = rng.uniform(0.042, 0.072)
        if x_cursor + bw > max_x:
            break
        bh = rng.uniform(0.18, 0.27)
        bd = rng.uniform(0.17, 0.23)
        tex_kind = textures[i % len(textures)]
        bk = (
            mw.box(bw, bh, bd, color=shades[i], name=f"{row_name}_b{i + 1}")
            .place("bottom_right_back", at=mw.Point(x_cursor, y_base, z_back))
            .texture(tex_kind, strength=0.85, seed=seed)
        )
        if sparse and i == count - 1:
            # Lean the final book slightly inward while staying seated on the shelf
            bk = bk.turn(-12.0, about="front", around=bk.at("bottom_left")).place(
                "bottom", at=mw.Point(bk.at("center").x, y_base, bk.at("center").z)
            )
        books.append(bk)
        x_cursor += bw + rng.uniform(0.004, 0.018 if sparse else 0.009)

    return mw.merge(row_name, books)


def build(seed: int = 0, form: str = "full") -> mw.Asset:
    if form not in FORMS:
        raise ValueError(f"Unknown form {form!r}; expected one of {FORMS}")

    rng = mw.Random(seed + (101 if form == "broken" else 0))
    pal = mw.palette(
        {
            "walnut": "#6d4a2e",
            "oak": "#8e633c",
            "oak_dark": "#543720",
            "crimson": "#8c302c",
            "forest": "#33583c",
            "navy": "#2c4266",
            "ochre": "#a67a32",
            "parchment": "#c8ba9a",
        }
    )

    width = 1.00
    height = 1.80
    depth = 0.34
    plinth_h = 0.10
    cornice_h = 0.08
    cheek_t = 0.036
    back_t = 0.022
    shelf_t = 0.026
    side_h = height - plinth_h - cornice_h
    inner_w = width - 2.0 * cheek_t
    shelf_d = depth - back_t - 0.01

    wear = 0.020 if form == "broken" else 0.012
    wear_share = 0.75 if form == "broken" else 0.50

    plinth = (
        mw.box(width, plinth_h, depth, color=pal.walnut, name="plinth")
        .place("bottom", at=mw.ORIGIN)
        .texture("wood", strength=0.90, seed=seed)
        .chip(wear, corners=wear_share, seed=seed + 1)
    )
    side_left = (
        mw.box(cheek_t, side_h, depth, color=pal.walnut, name="side_left")
        .place("bottom_left", at=plinth.at("top_left"))
        .texture("wood", strength=0.90, seed=seed)
    )
    side_right = (
        mw.box(cheek_t, side_h, depth, color=pal.walnut, name="side_right")
        .place("bottom_right", at=plinth.at("top_right"))
        .texture("wood", strength=0.90, seed=seed)
    )
    back = (
        mw.box(width, side_h, back_t, color=pal.oak_dark, name="back")
        .place("bottom_back", at=plinth.at("top_back"))
        .texture("wood", strength=0.90, seed=seed)
    )
    cornice = (
        mw.box(width, cornice_h, depth + 0.024, color=pal.walnut, name="cornice")
        .place("bottom_back", at=back.at("top_back"))
        .texture("wood", strength=0.90, seed=seed)
        .chip(wear, corners=wear_share, seed=seed + 3)
    )

    shelf_ys = [0.42, 0.78, 1.14, 1.48]
    shelves: list[mw.Part] = []
    book_groups: list[mw.Part] = []

    for idx, sy in enumerate(shelf_ys, start=1):
        if form == "broken" and idx == 2:
            # Snapped shelf: two angled stubs still anchored into the side cheeks & back panel
            stub_r = (
                mw.box(0.32, shelf_t, shelf_d, color=pal.oak, name="shelf_2_right")
                .place("right_back", at=mw.Point(-inner_w * 0.5, sy, back.at("front").z))
                .texture("wood", strength=0.90, seed=seed)
                .chip(0.022, corners=0.75, seed=seed + 21)
                .turn(-7.0, about="front", around=mw.Point(-inner_w * 0.5, sy, 0.0))
            )
            stub_l = (
                mw.box(0.38, shelf_t, shelf_d, color=pal.oak, name="shelf_2_left")
                .place("left_back", at=mw.Point(inner_w * 0.5, sy, back.at("front").z))
                .texture("wood", strength=0.90, seed=seed)
                .chip(0.022, corners=0.75, seed=seed + 22)
                .turn(10.0, about="front", around=mw.Point(inner_w * 0.5, sy, 0.0))
            )
            shelves.extend([stub_r, stub_l])
            continue
        if form == "broken" and idx == 3:
            # Missing middle-upper shelf, leaving only a broken cleat on the right cheek
            cleat = (
                mw.box(0.16, shelf_t, shelf_d * 0.85, color=pal.oak, name="shelf_3_stub")
                .place("right_back", at=mw.Point(-inner_w * 0.5, sy, back.at("front").z))
                .texture("wood", strength=0.90, seed=seed)
                .chip(0.020, corners=0.75, seed=seed + 31)
            )
            shelves.append(cleat)
            continue

        sh = (
            mw.box(inner_w, shelf_t, shelf_d, color=pal.oak, name=f"shelf_{idx}")
            .place("bottom_back", at=mw.Point(0.0, sy, back.at("front").z))
            .texture("wood", strength=0.90, seed=seed)
            .chip(wear * 0.85, corners=wear_share, seed=seed + 10 + idx)
        )
        shelves.append(sh)

        if form == "full":
            n_books = rng.randint(10, 13)
            book_groups.append(_book_row(rng, sh, inner_w, pal, f"books_{idx}", n_books, seed))
        elif form == "broken" and idx in (1, 4):
            n_books = rng.randint(3, 5)
            book_groups.append(
                _book_row(
                    rng,
                    sh,
                    inner_w,
                    pal,
                    f"books_{idx}",
                    n_books,
                    seed,
                    sparse=True,
                )
            )

    items: list[mw.Part | mw.Group] = [
        mw.group("carcass", plinth, side_left, side_right, back, cornice),
        mw.group("shelves", shelves),
    ]
    if book_groups:
        items.append(mw.group("books", book_groups))

    return mw.asset(
        "bookcase_module",
        items,
        budget=1800,
        palette=pal,
        tile=1.0,
    )
