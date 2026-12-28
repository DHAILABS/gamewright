"""Board fence run with seeded boards and jitter, repeated posts, and mirrored hinged gate leaves."""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "stone": "#7d8084",
            "post": "#5a3f28",
            "post_cap": "#46311f",
            "board_light": "#936c45",
            "board_mid": "#805c3a",
            "board_dark": "#6d4d2f",
            "rail": "#63462c",
            "gate_wood": "#8a623c",
            "iron": "#2e3136",
        }
    )

    # Low stone curb runs continuously under the fence and central gateway threshold
    curb_h = 0.06
    curb = mw.box(5.90, curb_h, 0.30, color=pal.stone, name="curb").place("bottom", at=mw.ORIGIN)

    # Fence posts (left wing) built with repeat(), then mirrored for the right wing
    post_h = 1.44
    post_w = 0.12
    post_shaft = mw.box(post_w, post_h, post_w, color=pal.post, name="post_left").place(
        "bottom", at=mw.Point(0.80, curb_h, 0.0)
    )
    post_cap = mw.box(post_w + 0.04, 0.045, post_w + 0.04, color=pal.post_cap, taper=0.55, name="cap_left").place(
        "bottom", at=post_shaft.at("top")
    )
    post_unit = mw.group("post_unit_left", post_shaft, post_cap)
    posts_left = post_unit.repeat(3, toward="left", spacing=1.00, name="posts_left")
    posts_right = posts_left.mirrored(across="left", at=mw.ORIGIN)

    # Horizontal backing rails for the left wing, mirrored for the right wing
    rail_len = 2.00
    rail_low_l = mw.box(rail_len, 0.08, 0.045, color=pal.rail, name="rail_low_left").place(
        "left", at=mw.Point(2.80, curb_h + 0.34, 0.03)
    )
    rail_high_l = mw.box(rail_len, 0.08, 0.045, color=pal.rail, name="rail_high_left").place(
        "left", at=mw.Point(2.80, curb_h + 1.06, 0.03)
    )
    rails_left = mw.group("rails_left", rail_low_l, rail_high_l)
    rails_right = rails_left.mirrored(across="left", at=mw.ORIGIN)

    # Seeded upright boards with depth jitter and ragged tops on both wings (independent seeds from names)
    board_colors = [pal.board_light, pal.board_mid, pal.board_dark]
    boards_left = mw.boards(
        mw.Point(0.86, curb_h, 0.065),
        mw.Point(2.78, curb_h, 0.065),
        height=1.34,
        thickness=0.024,
        board_width=0.145,
        colors=board_colors,
        run="up",
        gap=0.012,
        jitter=0.008,
        ragged=0.028,
        name="boards_left",
    )
    boards_right = mw.boards(
        mw.Point(-2.78, curb_h, 0.065),
        mw.Point(-0.86, curb_h, 0.065),
        height=1.34,
        thickness=0.024,
        board_width=0.145,
        colors=board_colors,
        run="up",
        gap=0.012,
        jitter=0.008,
        ragged=0.028,
        name="boards_right",
    )

    # One hinged gate leaf on the left gateway post, then mirrored for the matching right leaf
    gate_w = 0.72
    g_rail_low = mw.box(gate_w, 0.08, 0.04, color=pal.rail, name="gate_rail_low_left").place(
        "left", at=mw.Point(0.74, curb_h + 0.28, 0.0)
    )
    g_rail_high = mw.box(gate_w, 0.08, 0.04, color=pal.rail, name="gate_rail_high_left").place(
        "left", at=mw.Point(0.74, curb_h + 1.02, 0.0)
    )
    g_stile = mw.box(0.07, 1.18, 0.045, color=pal.post, name="gate_stile_left").place(
        "bottom_left", at=mw.Point(0.74, curb_h + 0.14, 0.0)
    )
    g_picket = mw.box(0.11, 1.18, 0.024, color=pal.gate_wood, name="gate_picket_left").place(
        "bottom_left_back", at=mw.Point(0.68, curb_h + 0.14, 0.02)
    )
    g_pickets = g_picket.repeat(4, toward="right", spacing=0.175, name="gate_pickets_left")
    g_brace = mw.rod(
        g_rail_low.at("left"),
        g_rail_high.at("right").move(left=0.04),
        radius=0.022,
        sides=4,
        color=pal.rail,
        name="gate_brace_left",
    )
    g_strap_low = mw.box(0.24, 0.045, 0.014, color=pal.iron, name="gate_hinge_low_left").place(
        "left_back", at=g_rail_low.at("left_front").move(front=0.022)
    )
    g_strap_high = mw.box(0.24, 0.045, 0.014, color=pal.iron, name="gate_hinge_high_left").place(
        "left_back", at=g_rail_high.at("left_front").move(front=0.022)
    )
    g_latch = mw.box(0.08, 0.045, 0.055, color=pal.iron, name="gate_latch_left").place(
        "right", at=g_rail_high.at("right").move(left=0.03)
    )

    gate_left = mw.group(
        "gate_left",
        g_stile,
        g_rail_low,
        g_rail_high,
        g_pickets,
        g_brace,
        g_strap_low,
        g_strap_high,
        g_latch,
    ).hinge(
        at=g_stile.at("front_left"),
        about="up",
        max=85.0,
    )
    gate_right = gate_left.mirrored(across="left", at=mw.ORIGIN)

    return mw.asset(
        "fence",
        curb,
        posts_left,
        posts_right,
        rails_left,
        rails_right,
        boards_left,
        boards_right,
        gate_left,
        gate_right,
        budget=900,
        palette=pal,
    )
