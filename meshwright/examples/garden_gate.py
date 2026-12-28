"""Garden wall with round-arched gateway, pointed-arch window, and hinged curved-top gate."""

import math
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    open_deg = rng.jitter(95.0, 10.0)

    pal = mw.palette(
        {
            "stone": "#9a958b",
            "coping": "#7d7970",
            "iron_dark": "#25292e",
            "iron_bar": "#383e46",
            "brass": "#c89f44",
        }
    )

    wall_len = 4.20
    wall_h = 2.20
    wall_t = 0.30

    gate_w = 1.12
    gate_h = 1.86
    gate_at = 1.45

    gateway = mw.opening(
        at=gate_at,
        width=gate_w,
        height=gate_h,
        sill=0.0,
        top="round",
        name="gateway",
    )
    window = mw.opening(
        at=3.15,
        width=0.64,
        height=1.06,
        sill=0.74,
        top="pointed",
        name="window",
    )

    garden_wall = mw.wall(
        (-wall_len * 0.5, 0.0, 0.0),
        (wall_len * 0.5, 0.0, 0.0),
        height=wall_h,
        thickness=wall_t,
        color=pal.stone,
        openings=[gateway, window],
        name="garden_wall",
    )

    coping = mw.box(
        wall_len + 0.08,
        0.09,
        wall_t + 0.08,
        color=pal.coping,
        bevel=0.018,
        name="coping",
    ).place("bottom", at=garden_wall.at("top"))

    # Wrought-iron gate leaf fitting cleanly inside the round-arched gateway
    gate_center = garden_wall.opening_point("gateway", "center")
    gate_crown = garden_wall.opening_point("gateway", "top")
    gate_bottom = garden_wall.opening_point("gateway", "bottom")

    leaf_w = gate_w - 0.02
    half_w = leaf_w * 0.5
    stile_w = 0.042
    rail_d = 0.036
    # Spring height of the round arch (half-width below the crown)
    spring_y = gate_crown.y - gate_w * 0.5
    stile_h = spring_y - gate_bottom.y - 0.02
    leaf_z = gate_center.z + 0.04

    stile_left = mw.box(
        stile_w, stile_h, rail_d, color=pal.iron_dark, name="stile_left"
    ).place(
        "bottom_left",
        at=mw.Point(gate_center.x + half_w, gate_bottom.y + 0.02, leaf_z),
    )
    stile_right = mw.box(
        stile_w, stile_h, rail_d, color=pal.iron_dark, name="stile_right"
    ).place(
        "bottom_right",
        at=mw.Point(gate_center.x - half_w, gate_bottom.y + 0.02, leaf_z),
    )

    bottom_rail = mw.box(
        leaf_w, 0.048, rail_d, color=pal.iron_dark, name="bottom_rail"
    ).place("bottom", at=mw.Point(gate_center.x, gate_bottom.y + 0.02, leaf_z))

    mid_rail = mw.box(
        leaf_w, 0.040, rail_d, color=pal.iron_dark, name="mid_rail"
    ).place("center", at=mw.Point(gate_center.x, gate_bottom.y + 0.72, leaf_z))

    # Curved top rail swept along a circular arc matching the round-arched gateway
    arch_r = half_w - stile_w * 0.5
    arc_start = mw.Point(gate_center.x - arch_r, spring_y, leaf_z)
    arc_through = mw.Point(gate_center.x, spring_y + arch_r, leaf_z)
    arc_end = mw.Point(gate_center.x + arch_r, spring_y, leaf_z)
    top_arc = mw.arc(arc_start, arc_through, arc_end)
    top_rail = mw.sweep(
        mw.rect(rail_d, 0.044, round=0.006),
        top_arc,
        color=pal.iron_dark,
        name="top_rail",
    )

    # Vertical iron pickets running from bottom rail up into the curved top rail
    pickets = []
    picket_count = 7
    inner_span = leaf_w - 2.0 * stile_w
    for i in range(picket_count):
        frac = (i + 1) / (picket_count + 1)
        px = (gate_center.x - inner_span * 0.5) + inner_span * frac
        dx = px - gate_center.x
        arch_y = spring_y + math.sqrt(max(0.0, arch_r * arch_r - dx * dx))
        p_bottom = bottom_rail.at("top").y - 0.005
        p_height = arch_y - p_bottom + 0.005
        pickets.append(
            mw.box(
                0.018, p_height, 0.018, color=pal.iron_bar, name=f"picket_{i + 1}"
            ).place("bottom", at=mw.Point(px, p_bottom, leaf_z))
        )

    # Brass latch handle on the right stile
    latch = mw.box(0.028, 0.09, 0.065, color=pal.brass, bevel=0.004, name="latch").place(
        "center", at=stile_right.at("center").move(left=0.032, up=0.22)
    )

    # Hinge straps bridging the left stile into the gateway stone jamb so gate stays connected when open
    hinge_pivot = stile_left.at("front_left").move(left=0.006)
    hinge_top = mw.box(0.06, 0.036, 0.044, color=pal.iron_dark, name="hinge_top").place(
        "right", at=mw.Point(stile_left.at("left").x - 0.015, spring_y - 0.16, leaf_z)
    )
    hinge_bot = mw.box(0.06, 0.036, 0.044, color=pal.iron_dark, name="hinge_bot").place(
        "right", at=mw.Point(stile_left.at("left").x - 0.015, gate_bottom.y + 0.24, leaf_z)
    )

    gate_leaf = mw.group(
        "gate_leaf",
        stile_left,
        stile_right,
        bottom_rail,
        mid_rail,
        top_rail,
        pickets,
        latch,
        hinge_top,
        hinge_bot,
    ).hinge(at=hinge_pivot, about="up", max=open_deg)

    return mw.asset(
        "garden_gate",
        garden_wall,
        coping,
        gate_leaf,
        budget=4000,
        palette=pal,
        detail="medium",
    )
