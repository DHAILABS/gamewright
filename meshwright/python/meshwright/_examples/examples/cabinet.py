"""Wall cabinet with a hinged door, sliding drawer, interior shelf, and top socket."""

import random

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    open_deg = 90.0 + rng.uniform(-10.0, 15.0)

    pal = mw.palette(
        {
            "oak_frame": "#7a5434",
            "oak_panel": "#926842",
            "oak_inner": "#6b492c",
            "brass": "#c8a246",
        }
    )

    width = 0.56
    height = 0.76
    depth = 0.30
    board = 0.022
    back_t = 0.015
    door_t = 0.020
    drawer_h = 0.16

    side_h = height - 2 * board
    inner_w = width - 2 * board
    inner_d = depth - back_t

    base = mw.box(width, board, depth, color=pal.oak_frame, name="base").place(
        "bottom", at=mw.ORIGIN
    )
    side_left = mw.box(board, side_h, depth, color=pal.oak_frame, name="side_left").place(
        "bottom_left", at=base.at("top_left")
    )
    side_right = mw.box(board, side_h, depth, color=pal.oak_frame, name="side_right").place(
        "bottom_right", at=base.at("top_right")
    )
    top = mw.box(width, board, depth, color=pal.oak_frame, name="top").place(
        "bottom_left", at=side_left.at("top_left")
    )
    back = mw.box(inner_w, side_h, back_t, color=pal.oak_inner, name="back").place(
        "bottom_back", at=base.at("top_back")
    )

    # Divider above the lower drawer bay
    divider = mw.box(inner_w, board, inner_d, color=pal.oak_frame, name="divider").place(
        "bottom_front", at=base.at("top_front").move(up=drawer_h)
    )

    # Interior shelf halfway up the upper cupboard
    cupboard_h = top.at("bottom").y - divider.at("top").y
    shelf = mw.box(inner_w, board, inner_d - 0.02, color=pal.oak_inner, name="shelf").place(
        "back", at=divider.at("top_back").move(up=cupboard_h * 0.5, front=back_t)
    )

    # Side-hinged cupboard door (opens outward toward the front)
    door_h = cupboard_h + board
    door_panel = mw.box(width, door_h, door_t, color=pal.oak_panel, name="door_panel").place(
        "top_back", at=top.at("top_front")
    )
    door_knob = (
        mw.cylinder(0.016, 0.024, sides=8, color=pal.brass, name="door_knob")
        .turn(90, about="left")
        .place("back", at=door_panel.at("front_right").move(left=0.055))
    )
    door = mw.group("door", door_panel, door_knob).hinge(
        at=door_panel.at("back_left"),
        about="up",
        max=open_deg,
    )

    # Sliding lower drawer (slides 0.18 m forward while staying engaged in the carcass)
    drawer_box = mw.box(
        inner_w - 0.004, drawer_h - 0.004, inner_d - 0.01, color=pal.oak_inner, name="drawer_box"
    ).place("bottom_front", at=base.at("top_front"))
    drawer_front = mw.box(width, drawer_h + board, door_t, color=pal.oak_panel, name="drawer_front").place(
        "bottom_back", at=base.at("bottom_front")
    )
    drawer_pull = mw.box(0.11, 0.018, 0.022, color=pal.brass, name="drawer_pull").place(
        "back", at=drawer_front.at("front")
    )
    drawer = mw.group("drawer", drawer_box, drawer_front, drawer_pull).slider(
        "front", max=0.18
    )

    # Attachment socket centred on top of the cabinet
    top_mount = mw.socket("top_mount", top.at("top"), facing="up")

    carcass = mw.group("carcass", base, top, side_left, side_right, back, divider, shelf)
    return mw.asset("cabinet", carcass, door, drawer, top_mount, budget=300, palette=pal)
