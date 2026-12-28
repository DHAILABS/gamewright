"""Arched garden gate built with extrude(), a hinged leaf, and a lantern socket."""

import math

import meshwright as mw


def _arch_outline(outer_r: float, inner_r: float, steps: int = 8) -> list[tuple[float, float]]:
    """Return a concave horseshoe-arch 2D outline in (left, up) coordinates."""
    pts: list[tuple[float, float]] = []
    # Outer semicircle from right (-X) over top (+Y) to left (+X)
    for i in range(steps + 1):
        angle = math.pi * (1.0 - i / steps)  # pi -> 0
        pts.append((outer_r * math.cos(angle), outer_r * math.sin(angle)))
    # Inner semicircle back from left (+X) to right (-X)
    for i in range(steps + 1):
        angle = math.pi * (i / steps)  # 0 -> pi
        pts.append((inner_r * math.cos(angle), inner_r * math.sin(angle)))
    return pts


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "stone": "#868a8e",
            "stone_dark": "#6c7074",
            "timber": "#6e4b2c",
            "timber_light": "#845c38",
            "iron": "#2e3136",
        }
    )

    opening_w = 0.90
    post_w = 0.18
    post_h = 1.35
    arch_depth = 0.20

    # Two stone piers standing on y = 0
    pier_span = opening_w * 0.5 + post_w * 0.5
    pier_left = mw.box(post_w, post_h, arch_depth, color=pal.stone, name="pier_left").place(
        "bottom", at=mw.ORIGIN.move(left=pier_span)
    )
    pier_right = mw.box(post_w, post_h, arch_depth, color=pal.stone, name="pier_right").place(
        "bottom", at=mw.ORIGIN.move(right=pier_span)
    )
    plinth_left = mw.box(0.24, 0.14, 0.26, color=pal.stone_dark, taper=0.82, name="plinth_left").place(
        "bottom", at=pier_left.at("bottom")
    )
    plinth_right = mw.box(
        0.24, 0.14, 0.26, color=pal.stone_dark, taper=0.82, name="plinth_right"
    ).place("bottom", at=pier_right.at("bottom"))

    # Extruded concave stone arch spanning the two piers
    arch_pts = _arch_outline(outer_r=opening_w * 0.5 + post_w, inner_r=opening_w * 0.5, steps=8)
    arch = mw.extrude(arch_pts, arch_depth, color=pal.stone_dark, name="arch").place(
        "bottom", at=mw.ORIGIN.move(up=post_h)
    )

    # Hinged wooden gate leaf inside the opening
    gate_w = opening_w
    rail_low = mw.box(gate_w, 0.09, 0.04, color=pal.timber, name="rail_low").place(
        "bottom_left", at=pier_left.at("bottom_right").move(up=0.14)
    )
    rail_high = mw.box(gate_w, 0.09, 0.04, color=pal.timber, name="rail_high").place(
        "bottom_left", at=pier_left.at("bottom_right").move(up=0.92)
    )

    pickets = []
    picket_count = 5
    step = (gate_w - 0.12) / (picket_count - 1)
    for i in range(picket_count):
        # Slightly taller pickets near the centre of the gate
        frac = abs(i - (picket_count - 1) * 0.5) / ((picket_count - 1) * 0.5)
        p_h = 1.18 - 0.14 * frac
        x_from_left = 0.06 + i * step
        picket = mw.box(0.08, p_h, 0.03, color=pal.timber_light, name=f"picket_{i + 1}").place(
            "bottom_back",
            at=rail_low.at("bottom_left_front").move(right=x_from_left, down=0.05),
        )
        pickets.append(picket)

    latch = mw.box(0.09, 0.04, 0.05, color=pal.iron, name="latch").place(
        "right", at=rail_high.at("right").move(left=0.04)
    )

    gate_leaf = mw.group("gate_leaf", rail_low, rail_high, pickets, latch).hinge(
        at=rail_high.at("front_left"),
        about="up",
        max=90,
    )

    lantern_socket = mw.socket("lantern", arch.at("top"), facing="up")
    archway = mw.group("archway", plinth_left, plinth_right, pier_left, pier_right, arch)
    return mw.asset("gate", archway, gate_leaf, lantern_socket, budget=300, palette=pal)
