"""Small stylised wooden shelf with clay jars and a leather-bound book (painted and realistic)."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "oak_frame": "#7e5331",
            "oak_shelf": "#96663d",
            "oak_back": "#654024",
            "clay_terra": "#b85d3d",
            "glaze_teal": "#4d8a86",
            "glaze_ochre": "#c79444",
            "cork": "#9c754b",
            "leather_red": "#7a2f2a",
            "parchment": "#dfd2b4",
            "iron_strap": "#565c64",
        }
    )

    mat_frame = mw.material("oak", tint=pal.oak_frame, wear=0.35, grime=0.35, seed=seed)
    mat_shelf = mw.material("oak", tint=pal.oak_shelf, wear=0.30, grime=0.25, seed=seed + 1)
    mat_back = mw.material("weathered_wood", tint=pal.oak_back, wear=0.25, grime=0.40, seed=seed + 2)
    mat_iron = mw.material("cast_iron", tint=pal.iron_strap, wear=0.40, grime=0.20, seed=seed + 3)
    mat_brass = mw.material("brass", wear=0.55, grime=0.15, seed=seed + 4)

    mat_terra = mw.material("terracotta", tint=pal.clay_terra, wear=0.35, grime=0.25, seed=seed + 5)
    mat_teal = mw.material("glazed_ceramic", tint=pal.glaze_teal, wear=0.25, grime=0.15, seed=seed + 6)
    mat_ochre = mw.material("glazed_ceramic", tint=pal.glaze_ochre, wear=0.30, grime=0.18, seed=seed + 7)
    mat_cork = mw.material("bark", tint=pal.cork, wear=0.20, grime=0.20, seed=seed + 8)
    mat_leather = mw.material("leather", tint=pal.leather_red, wear=0.40, grime=0.20, seed=seed + 9)
    mat_pages = mw.material("linen", tint=pal.parchment, wear=0.20, grime=0.15, seed=seed + 10)

    # --- 1. Chunky wooden shelf frame (0.86 x 0.78 x 0.28 m), grounded directly on side cheeks ---
    w, h, d = 0.86, 0.78, 0.28
    cheek_t = 0.046
    shelf_t = 0.036
    back_t = 0.022
    inner_w = w - 2.0 * cheek_t

    cheek_left = mw.box(
        cheek_t,
        h - shelf_t,
        d - 0.010,
        bevel=0.005,
        material=mat_frame,
        name="cheek_left",
    ).place("bottom_left", at=mw.Point(w * 0.5, 0.0, 0.0))
    cheek_right = cheek_left.mirrored("left", name="cheek_right")

    top_board = mw.box(
        w + 0.040,
        shelf_t + 0.006,
        d + 0.022,
        bevel=0.006,
        material=mat_shelf,
        name="top_board",
    ).place("bottom", at=mw.Point(0.0, h - shelf_t, 0.004))

    mid_shelf_y = 0.42
    mid_shelf = mw.box(
        inner_w + 0.008,
        shelf_t,
        d - back_t - 0.008,
        bevel=0.004,
        material=mat_shelf,
        name="mid_shelf",
    ).place("bottom_front", at=mw.Point(0.0, mid_shelf_y, (d - 0.010) * 0.5))

    low_shelf_y = 0.095
    low_shelf = mw.box(
        inner_w + 0.008,
        shelf_t,
        d - back_t - 0.008,
        bevel=0.004,
        material=mat_shelf,
        name="low_shelf",
    ).place("bottom_front", at=mw.Point(0.0, low_shelf_y, (d - 0.010) * 0.5))

    # Planked back panel seated cleanly between the cheeks
    plank_w = inner_w / 4.0
    back_plank = mw.box(
        plank_w + 0.002,
        h - shelf_t - low_shelf_y,
        back_t,
        bevel=0.002,
        material=mat_back,
        name="back_plank",
    ).place(
        "bottom_right_back",
        at=mw.Point(-inner_w * 0.5, low_shelf_y, -(d - 0.010) * 0.5),
    )
    back_planks = back_plank.repeat(4, toward="left", spacing=plank_w, name="back_planks")

    # Decorative chunky iron corner straps on the cheeks for bright metallic edges
    strap_top_l = mw.box(
        0.010,
        0.044,
        0.16,
        bevel=0.002,
        material=mat_iron,
        name="iron_strap_top_left",
    ).place("right", at=cheek_left.at("top_left").move(down=0.055))
    strap_bot_l = mw.box(
        0.010,
        0.044,
        0.16,
        bevel=0.002,
        material=mat_iron,
        name="iron_strap_bot_left",
    ).place("right", at=cheek_left.at("bottom_left").move(up=0.085))
    straps_l = mw.group("iron_straps_left", strap_top_l, strap_bot_l)
    straps_r = straps_l.mirrored("left", name="iron_straps_right")

    shelf_frame = mw.group(
        "shelf_frame",
        cheek_left,
        cheek_right,
        top_board,
        mid_shelf,
        low_shelf,
        back_planks,
        straps_l,
        straps_r,
    )

    # --- 2. Chunky clay jars (on middle shelf and top board) ---
    mid_top_y = mid_shelf.at("top").y
    top_top_y = top_board.at("top").y
    low_top_y = low_shelf.at("top").y

    # Jar A: plump terracotta apothecary jug on the left of the middle shelf
    jar_terra_x = rng.jitter(0.22, 0.015)
    jar_terra_body = (
        mw.lathe(
            [
                (0.062, 0.0),
                (0.084, 0.055),
                (0.086, 0.125),
                (0.064, 0.178),
                (0.058, 0.205),
                (0.068, 0.222),
            ],
            sides=16,
            smooth=True,
            material=mat_terra,
            name="jar_terracotta",
        )
        .smooth()
        .place("bottom", at=mw.Point(jar_terra_x, mid_top_y, 0.015))
    )
    jar_terra_cork = (
        mw.lathe(
            [(0.044, 0.0), (0.050, 0.036)],
            sides=12,
            material=mat_cork,
            name="jar_terracotta_cork",
        )
        .smooth()
        .place("bottom", at=jar_terra_body.at("top").move(down=0.010))
    )
    jar_terra = mw.group("jar_terra_group", jar_terra_body, jar_terra_cork)

    # Jar B: tall teal glazed clay flask in the centre-right of the middle shelf
    jar_teal_x = rng.jitter(-0.02, 0.015)
    jar_teal_body = (
        mw.lathe(
            [
                (0.052, 0.0),
                (0.068, 0.060),
                (0.064, 0.155),
                (0.048, 0.205),
                (0.046, 0.238),
                (0.056, 0.256),
            ],
            sides=16,
            smooth=True,
            material=mat_teal,
            name="jar_teal",
        )
        .smooth()
        .place("bottom", at=mw.Point(jar_teal_x, mid_top_y, 0.020))
    )
    jar_teal_cork = (
        mw.lathe(
            [(0.036, 0.0), (0.042, 0.034)],
            sides=12,
            material=mat_cork,
            name="jar_teal_cork",
        )
        .smooth()
        .place("bottom", at=jar_teal_body.at("top").move(down=0.008))
    )
    jar_teal = mw.group("jar_teal_group", jar_teal_body, jar_teal_cork)

    # Jar C: squat ochre glazed jar with twin curved clay handles on the top board
    jar_ochre_x = rng.jitter(-0.22, 0.018)
    jar_ochre_body = (
        mw.lathe(
            [
                (0.066, 0.0),
                (0.090, 0.048),
                (0.092, 0.105),
                (0.070, 0.148),
                (0.064, 0.168),
                (0.074, 0.182),
            ],
            sides=16,
            smooth=True,
            material=mat_ochre,
            name="jar_ochre",
        )
        .smooth()
        .place("bottom", at=mw.Point(jar_ochre_x, top_top_y, 0.010))
    )
    handle_arc = mw.arc(
        mw.Point(jar_ochre_x + 0.062, top_top_y + 0.154, 0.010),
        mw.Point(jar_ochre_x + 0.114, top_top_y + 0.116, 0.010),
        mw.Point(jar_ochre_x + 0.082, top_top_y + 0.074, 0.010),
    )
    handle_l = (
        mw.tube(handle_arc, radius=0.012, sides=10, material=mat_ochre, name="jar_ochre_handle_left")
        .smooth()
    )
    handle_r = handle_l.mirrored("left", at=mw.Point(jar_ochre_x, 0.0, 0.0), name="jar_ochre_handle_right")
    jar_ochre_cork = (
        mw.lathe(
            [(0.048, 0.0), (0.055, 0.030)],
            sides=12,
            material=mat_cork,
            name="jar_ochre_cork",
        )
        .smooth()
        .place("bottom", at=jar_ochre_body.at("top").move(down=0.008))
    )
    jar_ochre = mw.group("jar_ochre_group", jar_ochre_body, handle_l, handle_r, jar_ochre_cork)

    # Small round clay vial on the lower shelf beside the leather-bound book
    vial_body = (
        mw.lathe(
            [
                (0.042, 0.0),
                (0.056, 0.036),
                (0.054, 0.086),
                (0.040, 0.118),
                (0.046, 0.136),
            ],
            sides=14,
            smooth=True,
            material=mat_teal,
            name="vial_body",
        )
        .smooth()
        .place("bottom", at=mw.Point(-0.22, low_top_y, 0.025))
    )
    vial_cork = (
        mw.lathe(
            [(0.030, 0.0), (0.035, 0.028)],
            sides=10,
            material=mat_cork,
            name="vial_cork",
        )
        .smooth()
        .place("bottom", at=vial_body.at("top").move(down=0.008))
    )
    vial = mw.group("vial_group", vial_body, vial_cork)

    # --- 3. Chunky leather-bound book resting flat on the lower shelf ---
    book_w, book_d = 0.26, 0.19
    cover_t = 0.011
    pages_h = 0.044
    book_yaw = rng.jitter(-10.0, 4.0)

    bot_cover = mw.box(
        book_w,
        cover_t,
        book_d,
        bevel=0.003,
        material=mat_leather,
        name="book_cover_bottom",
    ).place("bottom", at=mw.ORIGIN)

    pages = mw.box(
        book_w - 0.018,
        pages_h,
        book_d - 0.022,
        bevel=0.002,
        material=mat_pages,
        name="book_pages",
    ).place("bottom_right", at=bot_cover.at("top_right").move(left=0.008))

    top_cover = mw.box(
        book_w,
        cover_t,
        book_d,
        bevel=0.003,
        material=mat_leather,
        name="book_cover_top",
    ).place("bottom", at=pages.at("top").move(left=0.002))

    spine_h = cover_t * 2.0 + pages_h
    spine = (
        mw.cylinder(spine_h * 0.5, book_d, sides=12, material=mat_leather, name="book_spine")
        .smooth()
        .turn(90.0, about="left")
        .place("center", at=pages.at("left").move(left=0.002))
    )

    # Chunky brass clasp on the front fore-edge and corner guards on the leather-bound book
    clasp = mw.box(
        0.044,
        spine_h + 0.004,
        0.018,
        bevel=0.002,
        material=mat_brass,
        name="book_clasp",
    ).place("back", at=pages.at("front").move(back=0.004))

    corner_fl = mw.box(
        0.036,
        cover_t + 0.005,
        0.036,
        bevel=0.002,
        material=mat_brass,
        name="book_corner_front",
    ).place("top_front_right", at=top_cover.at("top_front_right").move(up=0.002))
    corner_bl = corner_fl.mirrored("front", at=top_cover.at("center"), name="book_corner_back")

    book_raw = mw.group("leather_book", bot_cover, pages, top_cover, spine, clasp, corner_fl, corner_bl)
    leather_book = book_raw.turn(book_yaw, about="up").place(
        "bottom", at=mw.Point(0.11, low_top_y, 0.022)
    )

    # Second upright leather-bound notebook leaning against the right cheek on the middle shelf
    upright_book = (
        mw.box(0.044, 0.21, 0.17, bevel=0.004, material=mat_leather, name="side_tome")
        .place("bottom_right", at=mw.Point(-inner_w * 0.5 + 0.004, mid_top_y, 0.012))
    )
    upright_pages = (
        mw.box(0.030, 0.195, 0.155, material=mat_pages, name="side_tome_pages")
        .place("back", at=upright_book.at("back").move(front=0.020))
    )
    side_tome = mw.group("side_tome_group", upright_book, upright_pages)

    return mw.asset(
        "potion_shelf",
        shelf_frame,
        jar_terra,
        jar_teal,
        jar_ochre,
        vial,
        leather_book,
        side_tome,
        budget=5500,
        palette=pal,
        detail="medium",
        style="painted",
        painted=mw.painted(light="up left front", warmth=0.55, edges=0.60, strokes=0.55),
        textures=1024,
    )
