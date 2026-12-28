"""Square stone watchtower with wall openings, repeated crenellations, cutaway interior, and shed roof."""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(mw.build_seed())
    open_deg = rng.jitter(82.0, 8.0)

    pal = mw.palette(
        {
            "stone": "#828588",
            "stone_dark": "#65696e",
            "stone_trim": "#979a9d",
            "timber": "#6c4b2e",
            "timber_light": "#8b6440",
            "iron": "#2e3136",
            "slate": "#4d5662",
            "slate_dark": "#3c444f",
        }
    )

    outer = 3.20
    wall_t = 0.32
    wall_h = 4.40
    plinth_h = 0.30
    half = outer * 0.5
    c = half - wall_t * 0.5  # wall centreline offset (1.44 m)
    side_span = half - wall_t  # inner span along Z for left/right walls (1.28 m)
    y0 = plinth_h

    plinth = mw.box(outer + 0.24, plinth_h, outer + 0.24, color=pal.stone_dark, taper=0.95, name="plinth").place(
        "bottom", at=mw.ORIGIN
    )

    # Four stone walls standing on top of the plinth; each faces outward.
    door_op = mw.opening(outer * 0.5, 0.96, 2.05, sill=0.0, name="door")
    slit_front = mw.opening(outer * 0.5, 0.22, 0.95, sill=2.85, name="slit_front")
    slit_back = mw.opening(outer * 0.5, 0.22, 0.95, sill=2.85, name="slit_back")
    slit_side = mw.opening(side_span, 0.22, 0.95, sill=2.85, name="slit")

    wall_front = mw.wall(
        mw.Point(-half, y0, c),
        mw.Point(half, y0, c),
        height=wall_h,
        thickness=wall_t,
        color=pal.stone,
        openings=[door_op, slit_front],
        name="wall_front",
    )
    wall_back = mw.wall(
        mw.Point(half, y0, -c),
        mw.Point(-half, y0, -c),
        height=wall_h,
        thickness=wall_t,
        color=pal.stone,
        openings=[slit_back],
        name="wall_back",
    )
    wall_left = mw.wall(
        mw.Point(c, y0, side_span),
        mw.Point(c, y0, -side_span),
        height=wall_h,
        thickness=wall_t,
        color=pal.stone,
        openings=[slit_side],
        name="wall_left",
    )
    wall_right = mw.wall(
        mw.Point(-c, y0, -side_span),
        mw.Point(-c, y0, side_span),
        height=wall_h,
        thickness=wall_t,
        color=pal.stone,
        openings=[slit_side],
        name="wall_right",
    )
    walls = mw.group("walls", wall_front, wall_back, wall_left, wall_right)

    # Inward-opening hinged wooden door placed directly from wall_front.opening_point()
    door_leaf = mw.box(0.92, 2.02, 0.06, color=pal.timber, name="door_leaf").place(
        "bottom_left_back", at=wall_front.opening_point("door", "bottom_left_back")
    )
    door_ring = mw.box(0.08, 0.10, 0.04, color=pal.iron, name="door_ring").place(
        "back", at=door_leaf.at("front_right").move(left=0.14)
    )
    door = mw.group("door", door_leaf, door_ring).hinge(
        at=door_leaf.at("back_left"),
        about="down",
        max=open_deg,
    )

    # Interior upper timber floor (half-loft on the back-left side so the ground floor,
    # ladder, and loft all read clearly in the cutaway views)
    inner = outer - 2.0 * wall_t  # 2.56 m
    floor_y = y0 + 2.15
    floor_t = 0.14
    floor_main = mw.box(inner * 0.56, floor_t, inner, color=pal.timber_light, name="floor_main").place(
        "bottom_left", at=mw.Point(inner * 0.5, floor_y, 0.0)
    )
    floor_edge = mw.box(0.14, 0.18, inner, color=pal.timber, name="floor_edge_beam").place(
        "bottom_left", at=floor_main.at("bottom_right")
    )

    # Sloped wooden ladder leaning from the ground floor up onto the timber loft edge
    ladder_w = 0.50
    ladder_z = -0.35
    rail_len = 2.48
    rail_l = mw.box(0.06, rail_len, 0.06, color=pal.timber, name="ladder_rail_left").place(
        "bottom", at=mw.ORIGIN
    )
    rail_r = rail_l.move(front=ladder_w).named("ladder_rail_right")
    rung = mw.box(0.045, 0.045, ladder_w, color=pal.timber_light, name="rung").place(
        "bottom_back", at=mw.Point(0.0, 0.24, 0.0)
    )
    rungs = rung.repeat(8, toward="up", spacing=0.27, name="ladder_rungs")
    ladder = (
        mw.group("ladder", rail_l, rail_r, rungs)
        .turn(-22.0, about="front")
        .place("bottom_right", at=mw.Point(-inner * 0.5 + 0.16, y0, ladder_z))
    )
    interior = mw.group("interior", floor_main, floor_edge, ladder)

    # Battlement deck, cornice, and repeated stone crenellations (merlons)
    deck_y = y0 + wall_h
    cornice = mw.box(outer + 0.22, 0.16, outer + 0.22, color=pal.stone_trim, name="cornice").place(
        "bottom", at=mw.Point(0.0, deck_y, 0.0)
    )
    parapet_base_y = deck_y + 0.16
    curb_h = 0.42
    curb_t = 0.26
    curb_half = (outer + 0.22) * 0.5
    curb_c = curb_half - curb_t * 0.5
    curb_span = curb_half - curb_t
    curb_front = mw.wall(
        mw.Point(-curb_half, parapet_base_y, curb_c),
        mw.Point(curb_half, parapet_base_y, curb_c),
        height=curb_h,
        thickness=curb_t,
        color=pal.stone,
        name="parapet_front",
    )
    curb_back = curb_front.mirrored(across="front", at=mw.ORIGIN)
    curb_left = mw.wall(
        mw.Point(curb_c, parapet_base_y, curb_span),
        mw.Point(curb_c, parapet_base_y, -curb_span),
        height=curb_h,
        thickness=curb_t,
        color=pal.stone,
        name="parapet_left",
    )
    curb_right = curb_left.mirrored(across="left", at=mw.ORIGIN)

    merlon_w = 0.52
    merlon_h = 0.44
    merlon_y = parapet_base_y + curb_h
    merlon_f = mw.box(merlon_w, merlon_h, curb_t, color=pal.stone_dark, name="merlon_front").place(
        "bottom_right", at=mw.Point(-curb_half, merlon_y, curb_c)
    )
    merlons_front = merlon_f.repeat(4, toward="left", spacing=(outer + 0.22 - merlon_w) / 3.0, name="merlons_front")
    merlons_back = merlons_front.mirrored(across="front", at=mw.ORIGIN)

    merlon_s = mw.box(curb_t, merlon_h, merlon_w, color=pal.stone_dark, name="merlon_left").place(
        "bottom_back", at=mw.Point(curb_c, merlon_y, -curb_half + 0.96)
    )
    merlons_left = merlon_s.repeat(2, toward="front", spacing=0.98, name="merlons_left")
    merlons_right = merlons_left.mirrored(across="left", at=mw.ORIGIN)

    battlements = mw.group(
        "battlements",
        cornice,
        curb_front,
        curb_back,
        curb_left,
        curb_right,
        merlons_front,
        merlons_back,
        merlons_left,
        merlons_right,
    )

    # Small lookout shelter on the back side of the deck topped by a single-slope shed roof
    shelter_base = mw.box(1.50, 1.35, 1.15, color=pal.stone_dark, name="lookout_core").place(
        "bottom_back", at=mw.Point(0.0, parapet_base_y, -curb_half + curb_t)
    )
    deck_roof = mw.roof(
        shelter_base,
        pitch=14.0,
        thickness=0.07,
        color=pal.slate,
        overhang=0.14,
        eaves=0.16,
        kind="shed",
        high="back",
        courses=4,
        colors=[pal.slate, pal.slate_dark],
        jitter=0.01,
        gables=pal.stone,
        name="deck_roof",
    )

    beacon_sock = mw.socket("beacon", deck_roof.ridge_point("center"), facing="up")

    return mw.asset(
        "watchtower",
        plinth,
        walls,
        door,
        interior,
        battlements,
        shelter_base,
        deck_roof,
        beacon_sock,
        budget=1200,
        palette=pal,
        cutaway=3.20,
    )
