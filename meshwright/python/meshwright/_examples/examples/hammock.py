"""Canvas hammock hanging between two timber posts by cords, with a stuffed pillow.

Built in the hand-painted style (`style="painted"`): cloth folds, weave brushwork, and
twisted hemp cord strands read directly in painted strokes.
"""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "cedar": "#855a36",
            "timber_dark": "#5e3f26",
            "stone_foot": "#7e807d",
            "iron_ring": "#4c5056",
            "canvas_cream": "#d6c8ad",
            "pillow_warm": "#a84c38",
            "hemp_cord": "#b3996e",
        }
    )

    post_mat = mw.material("weathered_wood", tint=pal.cedar, wear=0.25, grime=0.28, seed=seed)
    brace_mat = mw.material("oak", tint=pal.timber_dark, wear=0.22, grime=0.35, seed=seed + 1)
    stone_mat = mw.material("granite", tint=pal.stone_foot, wear=0.20, grime=0.32, seed=seed + 2)
    iron_mat = mw.material("cast_iron", coating="blacking", coating_tint=pal.iron_ring, wear=0.30, grime=0.18, seed=seed + 3)
    canvas_mat = mw.material("canvas", tint=pal.canvas_cream, wear=0.18, grime=0.12, seed=seed + 4)
    pillow_mat = mw.material("linen", tint=pal.pillow_warm, wear=0.12, grime=0.06, seed=seed + 5)
    cord_mat = mw.material("burlap", tint=pal.hemp_cord, wear=0.15, grime=0.10, seed=seed + 6)

    half_span = 1.32
    post_h = 1.48
    ring_y = 1.22
    bar_x = 0.78
    bar_y = 0.96
    bar_len = 0.84

    def make_post(side_sign: float, suffix: str) -> mw.Group:
        px = side_sign * half_span
        inward = -side_sign
        foot = (
            mw.box(0.24, 0.14, 0.24, material=stone_mat, name=f"foot_{suffix}")
            .place("bottom", at=mw.Point(px, 0.0, 0.0))
        )
        shaft = (
            mw.box(0.12, post_h, 0.12, bevel=0.008, material=post_mat, name=f"post_{suffix}")
            .place("bottom", at=foot.at("top").move(down=0.02))
        )
        cap = (
            mw.box(0.15, 0.045, 0.15, material=brace_mat, name=f"cap_{suffix}")
            .place("bottom", at=shaft.at("top"))
        )
        strut_pad = (
            mw.box(0.12, 0.06, 0.12, material=stone_mat, name=f"strut_pad_{suffix}")
            .place("bottom", at=mw.Point(px + side_sign * 0.34, 0.0, 0.0))
        )
        strut = mw.rod(
            mw.Point(px + side_sign * 0.34, 0.04, 0.0),
            mw.Point(px + side_sign * 0.02, 0.56, 0.0),
            0.032,
            sides=8,
            material=brace_mat,
            name=f"strut_{suffix}",
        )
        collar = (
            mw.box(0.138, 0.048, 0.138, bevel=0.005, material=iron_mat, name=f"collar_{suffix}")
            .place("center", at=mw.Point(px, ring_y, 0.0))
        )
        eye_center = mw.Point(px + inward * 0.092, ring_y, 0.0)
        eye_ring = (
            mw.tube(mw.ring(eye_center, 0.030, about="front"), 0.009, sides=10, material=iron_mat, name=f"ring_{suffix}")
            .smooth(crease=45)
        )
        return mw.group(f"stand_{suffix}", foot, shaft, cap, strut_pad, strut, collar, eye_ring)

    stand_left = make_post(1.0, "left")
    stand_right = stand_left.mirrored("left", name="stand_right")

    # Wooden spreader bars hold the hammock canvas open to full width without corner bunching
    spreader_left = (
        mw.cylinder(0.018, bar_len, sides=10, material=brace_mat, name="spreader_left")
        .smooth(crease=45)
        .turn(90.0, about="left")
        .place("center", at=mw.Point(bar_x, bar_y, 0.0))
    )
    spreader_right = spreader_left.mirrored("left", name="spreader_right")

    # Canvas hammock pinned along both wooden spreader bars, with ~10% natural catenary slack
    hammock = (
        mw.cloth(
            width=1.74,
            height=0.80,
            thickness=0.006,
            density=0.072,
            material=canvas_mat,
            seed=seed,
            name="hammock_cloth",
        )
        .turn(90.0, about="left")
        .place("center", at=mw.Point(0.0, bar_y, 0.0))
        .pin_to(spreader_left, along="left")
        .pin_to(spreader_right, along="right")
        .settle(gravity=1.0, stiffness="canvas")
    )

    # Paired V-bridle twisted hemp cords from each spreader bar up to its post's iron eye-ring
    def make_bridle(side_sign: float, suffix: str, sd: int) -> mw.Group:
        bx = side_sign * bar_x
        rx = side_sign * (half_span - 0.11)
        cords = []
        for idx, bz in enumerate((-0.34, 0.0, 0.34)):
            p0 = mw.Point(bx, bar_y, bz)
            p1 = mw.Point(0.5 * (bx + rx), 0.5 * (bar_y + ring_y) - 0.015, 0.5 * bz)
            p2 = mw.Point(rx, ring_y, 0.0)
            c = mw.rope(
                [p0, p1, p2],
                radius=0.0085,
                twist=3,
                settle=True,
                slack=0.01,
                sides=8,
                material=cord_mat,
                seed=sd + idx,
                name=f"cord_{suffix}_{idx + 1}",
            )
            cords.append(c)
        return mw.group(f"bridle_{suffix}", cords)

    bridle_left = make_bridle(1.0, "left", seed + 10)
    bridle_right = make_bridle(-1.0, "right", seed + 20)

    # Plump stuffed linen pillow settled directly into the canvas hammock cradle
    pillow_offset_x = rng.uniform(-0.08, 0.08)
    pillow = (
        mw.stuffed(
            mw.rect(0.42, 0.30),
            fill=0.90,
            thickness=0.12,
            slump=0.45,
            settle_on=hammock,
            material=pillow_mat,
            seed=seed + 30,
            name="pillow",
        )
        .move(left=pillow_offset_x)
    )

    spreaders = mw.group("spreaders", spreader_left, spreader_right)
    cords = mw.group("cords", bridle_left, bridle_right)
    return mw.asset(
        "hammock",
        stand_left,
        stand_right,
        spreaders,
        hammock,
        cords,
        pillow,
        budget=6500,
        palette=pal,
        style="painted",
    )
