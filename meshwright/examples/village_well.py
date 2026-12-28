"""Village stone well with timber roof frame, spinning windlass & crank, rope, and hanging bucket.

Defaults to `style="neutral"` with `masks=["wear", "cover"]` for games whose client shader paints
its own lighting and surface look. Run with `--style painted` for identical geometry with baked
hand-painted lighting.
"""

from __future__ import annotations

import math

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "stone": "#6e6960",
            "cap_stone": "#7f796f",
            "moss": "#4f6642",
            "oak": "#6b492e",
            "shingle": "#523b2b",
            "iron": "#383b40",
            "rope": "#b59a6e",
            "water": "#2b4d5e",
        }
    )

    mat_stone = mw.material("granite", tint=pal.stone, wear=0.38, grime=0.32, seed=seed)
    mat_cap = mw.material("granite", tint=pal.cap_stone, wear=0.42, grime=0.22, seed=seed + 1)
    mat_oak = mw.material("oak", tint=pal.oak, wear=0.34, grime=0.22, seed=seed + 2)
    mat_shingle = mw.material("weathered_wood", tint=pal.shingle, wear=0.36, grime=0.26, seed=seed + 3)
    mat_iron = mw.material(
        "cast_iron",
        coating="blacking",
        coating_tint=pal.iron,
        wear=0.45,
        grime=0.20,
        seed=seed + 4,
    )
    mat_rope = mw.material("burlap", tint=pal.rope, wear=0.22, grime=0.15, seed=seed + 5)
    mat_water = mw.material("glazed_ceramic", tint=pal.water, wear=0.05, grime=0.05, seed=seed + 6)

    # ------------------------------------------------------------------
    # 1. Round stone well curb (hollow inner liner + 4 staggered block courses + coping rim)
    # ------------------------------------------------------------------
    well_h = 0.80
    inner_r = 0.44
    liner_wall = 0.08
    outer_r = inner_r + liner_wall

    # Hollow inner stone shaft liner (uses asset detail="medium" -> 24 sides automatically)
    shaft_liner = (
        mw.lathe(
            [(outer_r, 0.0), (outer_r, well_h)],
            wall=liner_wall,
            material=mat_stone,
            name="shaft_liner",
        )
        .smooth(35.0)
        .place("bottom", at=mw.ORIGIN)
    )

    # Dark recessed water surface inside the well shaft (visible in 3/4 views)
    well_water = (
        mw.cylinder(
            inner_r + 0.015,
            0.04,
            material=mat_water,
            name="well_water",
        )
        .smooth(35.0)
        .place("bottom", at=mw.Point(0.0, 0.44, 0.0))
    )

    # Four courses of individual rough-dressed stone blocks around the circular well curb
    n_blocks = 12
    course_h = well_h / 4.0
    block_d = 0.135
    block_r = outer_r + block_d * 0.36
    # Chord width with small mortar reveal
    block_w = 2.0 * block_r * math.tan(math.pi / n_blocks) - 0.012

    stone_courses = []
    for ci in range(4):
        y_bot = ci * course_h
        stagger = (ci % 2) * (180.0 / n_blocks)
        r_jit = rng.jitter(0.0, 0.004)
        proto = (
            mw.box(
                block_w,
                course_h - 0.008,
                block_d,
                bevel=0.009,
                material=mat_stone,
                name=f"stone_c{ci + 1}",
            )
            .place("bottom", at=mw.Point(0.0, y_bot + 0.004, block_r + r_jit))
        )
        ring = proto.around(n_blocks, about="up", start=stagger, name=f"course_{ci + 1}")
        if ci >= 2:
            ring = ring.cover(
                pal.moss,
                facing="up",
                within=55.0,
                amount=0.65,
                soft=0.22,
                grain=0.14,
                seed=seed + 10 + ci,
            )
        stone_courses.append(ring)

    # Stepped circular coping stones crowning the well curb
    coping_h = 0.075
    coping_d = 0.24
    coping_r = outer_r + 0.045
    coping_w = 2.0 * (coping_r + coping_d * 0.40) * math.tan(math.pi / n_blocks) - 0.008
    coping_proto = (
        mw.box(
            coping_w,
            coping_h,
            coping_d,
            bevel=0.010,
            material=mat_cap,
            name="coping_slab",
        )
        .place("bottom", at=mw.Point(0.0, well_h - 0.008, coping_r))
    )
    coping_ring = coping_proto.around(n_blocks, about="up", start=7.5, name="coping").cover(
        pal.moss,
        facing="up",
        within=45.0,
        amount=0.55,
        soft=0.20,
        grain=0.15,
        seed=seed + 20,
    )
    curb_top_y = well_h - 0.008 + coping_h

    # Grounded circular stone apron plinth under the well base
    plinth = (
        mw.cylinder(
            block_r + block_d * 0.56,
            0.055,
            sides=16,
            material=mat_cap,
            name="base_plinth",
        )
        .place("bottom", at=mw.ORIGIN)
        .cover(
            pal.moss,
            facing="up",
            within=40.0,
            amount=0.50,
            soft=0.20,
            grain=0.16,
            seed=seed + 25,
        )
    )

    well_base = mw.group("well_base", plinth, shaft_liner, well_water, *stone_courses, coping_ring)

    # ------------------------------------------------------------------
    # 2. Heavy timber roof frame on two upright posts + pitched shingled roof
    # ------------------------------------------------------------------
    post_x = block_r + 0.025
    post_w = 0.115
    post_h = 1.92
    post_left = (
        mw.box(post_w, post_h, post_w, bevel=0.006, material=mat_oak, name="post_left")
        .place("bottom", at=mw.Point(post_x, 0.0, 0.0))
    )
    post_right = post_left.mirrored("left", name="post_right")

    # Stone footing blocks clasping the base of each post to the plinth
    foot_left = (
        mw.box(0.18, 0.14, 0.18, bevel=0.010, material=mat_cap, name="foot_left")
        .place("bottom", at=mw.Point(post_x, 0.0, 0.0))
        .cover(pal.moss, facing="up", within=45.0, amount=0.60, soft=0.20, grain=0.12, seed=seed + 30)
    )
    foot_right = foot_left.mirrored("left", name="foot_right")

    # Top tie beam & front/back eaves beams seated on the two posts
    eaves_span_x = post_x * 2.0 + post_w + 0.16
    roof_depth_z = 1.18
    beam_h = 0.10
    beam_w = 0.095
    beam_y_bot = post_h - 0.02

    tie_beam = (
        mw.box(eaves_span_x, beam_h, beam_w, bevel=0.005, material=mat_oak, name="tie_beam")
        .place("bottom", at=mw.Point(0.0, beam_y_bot, 0.0))
    )
    eave_front = (
        mw.box(eaves_span_x, beam_h * 0.85, 0.075, bevel=0.005, material=mat_oak, name="eave_front")
        .place("bottom", at=mw.Point(0.0, beam_y_bot, roof_depth_z * 0.5 - 0.04))
    )
    eave_back = eave_front.mirrored("front", name="eave_back")

    # Cross tie bars connecting front & back eaves over each post
    cross_left = (
        mw.box(0.09, beam_h, roof_depth_z, bevel=0.005, material=mat_oak, name="cross_left")
        .place("bottom", at=mw.Point(post_x, beam_y_bot, 0.0))
    )
    cross_right = cross_left.mirrored("left", name="cross_right")

    # Diagonal oak knee braces supporting the tie beam & cross ties
    brace_in_l = mw.rod(
        mw.Point(post_x - 0.02, beam_y_bot - 0.34, 0.0),
        mw.Point(post_x - 0.34, beam_y_bot + 0.02, 0.0),
        radius=0.032,
        sides=4,
        material=mat_oak,
        name="brace_in_left",
    )
    brace_in_r = brace_in_l.mirrored("left", name="brace_in_right")

    brace_f_l = mw.rod(
        mw.Point(post_x, beam_y_bot - 0.32, 0.02),
        mw.Point(post_x, beam_y_bot + 0.02, 0.38),
        radius=0.030,
        sides=4,
        material=mat_oak,
        name="brace_front_left",
    )
    brace_b_l = brace_f_l.mirrored("front", name="brace_back_left")
    brace_f_r = brace_f_l.mirrored("left", name="brace_front_right")
    brace_b_r = brace_b_l.mirrored("left", name="brace_back_right")

    roof_frame = mw.group(
        "roof_frame",
        foot_left,
        foot_right,
        post_left,
        post_right,
        tie_beam,
        eave_front,
        eave_back,
        cross_left,
        cross_right,
        brace_in_l,
        brace_in_r,
        brace_f_l,
        brace_b_l,
        brace_f_r,
        brace_b_r,
    )

    # Pitched gable roof with 5 stepped wood shingle courses and timber gable infill
    roof_seat = mw.group("roof_seat", eave_front, eave_back, cross_left, cross_right)
    roof = mw.roof(
        roof_seat,
        pitch=38.0,
        thickness=0.045,
        material=mat_shingle,
        overhang=0.12,
        eaves=0.14,
        ridge="left",
        kind="gable",
        courses=5,
        gables=pal.oak,
        seed=seed + 40,
        name="roof",
    )
    # Apply subtle moss cover mask to the shingled roof slopes
    roof_covered = roof.cover(
        pal.moss,
        facing="up",
        within=52.0,
        amount=0.48,
        soft=0.22,
        grain=0.18,
        seed=seed + 45,
    )
    # Timber ridge cap beam crowning the roof apex
    ridge_l = roof.ridge_point("left")
    ridge_r = roof.ridge_point("right")
    ridge_len = abs(ridge_l.x - ridge_r.x) + 0.06
    ridge_cap = (
        mw.box(ridge_len, 0.065, 0.085, bevel=0.008, material=mat_oak, name="ridge_cap")
        .place("center", at=roof.ridge_point("center").move(down=0.01))
    )

    # ------------------------------------------------------------------
    # 3. Windlass drum, iron bearings, coiled rope wraps & spinning crank
    # ------------------------------------------------------------------
    axle_y = curb_top_y + 0.56
    drum_r = 0.072
    drum_len = post_x * 2.0 - post_w - 0.04

    # Iron bearing collars bolted to the inner face of both posts (static)
    bearing_l = (
        mw.box(0.035, 0.14, 0.13, bevel=0.004, material=mat_iron, name="bearing_left")
        .place("left", at=mw.Point(post_x - post_w * 0.5 + 0.008, axle_y, 0.0))
    )
    bearing_r = bearing_l.mirrored("left", name="bearing_right")

    # Windlass wooden roller + iron end bands + through-axle + crank handle (spins about X)
    windlass_drum = (
        mw.lathe(
            [
                (drum_r - 0.008, 0.0),
                (drum_r, 0.014),
                (drum_r, drum_len - 0.014),
                (drum_r - 0.008, drum_len),
            ],
            sides=8,
            material=mat_oak,
            name="windlass_drum",
        )
        .turn(90.0, about="front")
        .place("center", at=mw.Point(0.0, axle_y, 0.0))
    )
    axle_shaft = (
        mw.cylinder(0.022, post_x * 2.0 + 0.24, sides=12, material=mat_iron, name="windlass_axle")
        .smooth(35.0)
        .turn(90.0, about="front")
        .place("center", at=mw.Point(0.06, axle_y, 0.0))
    )
    drum_band_l = (
        mw.lathe(
            [(drum_r + 0.007, 0.0), (drum_r + 0.007, 0.036)],
            wall=0.010,
            sides=16,
            material=mat_iron,
            name="drum_band_left",
        )
        .smooth(35.0)
        .turn(90.0, about="front")
        .place("center", at=mw.Point(drum_len * 0.5 - 0.045, axle_y, 0.0))
    )
    drum_band_r = drum_band_l.mirrored("left", name="drum_band_right")

    # Coiled rope turns wound neatly around the centre of the windlass drum
    coil_turns = 5.5
    coil_w = 0.20
    rope_r = 0.011
    coil_helix = mw.helix(
        mw.Point(-coil_w * 0.5, axle_y, 0.0),
        radius=drum_r + rope_r * 0.85,
        height=coil_w,
        turns=coil_turns,
        about="left",
    )
    drum_rope_coil = (
        mw.tube(coil_helix, radius=rope_r, sides=8, material=mat_rope, name="drum_rope_coil")
        .smooth(45.0)
    )

    # Forged iron crank arm + wooden crank grip on the asset's left (+X) side
    crank_x = post_x + post_w * 0.5 + 0.095
    crank_throw = 0.22
    crank_arm = (
        mw.box(0.024, crank_throw + 0.045, 0.042, bevel=0.004, material=mat_iron, name="crank_arm")
        .place("bottom", at=mw.Point(crank_x, axle_y - 0.022, 0.0))
    )
    crank_pin = (
        mw.cylinder(0.012, 0.14, sides=10, material=mat_iron, name="crank_pin")
        .smooth(35.0)
        .turn(90.0, about="front")
        .place("right", at=mw.Point(crank_x, axle_y + crank_throw, 0.0))
    )
    crank_grip = (
        mw.cylinder(0.020, 0.125, sides=12, material=mat_oak, name="crank_grip")
        .smooth(35.0)
        .turn(90.0, about="front")
        .place("right", at=mw.Point(crank_x + 0.012, axle_y + crank_throw, 0.0))
    )

    windlass = mw.group(
        "windlass",
        windlass_drum,
        axle_shaft,
        drum_band_l,
        drum_band_r,
        drum_rope_coil,
        crank_arm,
        crank_pin,
        crank_grip,
    ).spin(at=mw.Point(0.0, axle_y, 0.0), about="left")

    # ------------------------------------------------------------------
    # 4. Vertical rope hanging down to a socket and a hollow wooden bucket
    # ------------------------------------------------------------------
    # Bucket hangs cleanly just above the open well mouth so it is clearly visible and touches the hook
    bucket_bot_y = curb_top_y - 0.06
    bucket_h = 0.26
    b_r_bot = 0.115
    b_r_top = 0.145
    b_wall = 0.016
    bail_top_y = bucket_bot_y + bucket_h + 0.14
    hook_y = bail_top_y + 0.018

    rope_top = mw.Point(0.0, axle_y, drum_r + rope_r * 0.65)
    rope_mid = mw.Point(0.0, (axle_y + hook_y) * 0.5, 0.018)
    rope_bot = mw.Point(0.0, hook_y, 0.0)
    well_rope = mw.rope(
        [rope_top, rope_mid, rope_bot],
        radius=rope_r,
        twist=3.0,
        settle=False,
        sides=10,
        material=mat_rope,
        name="well_rope",
    )

    # Socket where the bucket hangs from the rope hook
    bucket_socket = mw.socket("bucket_hook", at=rope_bot, facing="down")

    # Forged iron coupling ring & knot linking the rope bottom to the bucket bail
    rope_knot = (
        mw.cylinder(0.020, 0.036, sides=10, material=mat_iron, name="rope_ferrule")
        .smooth(35.0)
        .place("bottom", at=mw.Point(0.0, hook_y - 0.008, 0.0))
    )
    hook_ring = (
        mw.tube(
            mw.ring(mw.Point(0.0, bail_top_y + 0.004, 0.0), 0.022, about="front"),
            radius=0.0065,
            sides=8,
            material=mat_iron,
            name="hook_ring",
        )
        .smooth(45.0)
    )

    # Hollow flared wooden bucket (no explicit sides -> asset detail="medium" gives 24 sides!)
    bucket_body = (
        mw.lathe(
            [(b_r_bot, 0.0), (b_r_top, bucket_h)],
            wall=b_wall,
            material=mat_oak,
            name="bucket_body",
        )
        .smooth(35.0)
        .place("bottom", at=mw.Point(0.0, bucket_bot_y, 0.0))
    )
    bucket_water = (
        mw.cylinder(b_r_top - b_wall - 0.004, 0.018, sides=16, material=mat_water, name="bucket_water")
        .smooth(35.0)
        .place("top", at=mw.Point(0.0, bucket_bot_y + bucket_h - 0.055, 0.0))
    )

    # Hollow flared iron hoops encircling the bucket exterior (uses asset detail="medium")
    def _bucket_radius(h: float) -> float:
        return b_r_bot + (b_r_top - b_r_bot) * (h / bucket_h)

    h_lo_b, h_lo_t = 0.042, 0.072
    hoop_lo = (
        mw.lathe(
            [(_bucket_radius(h_lo_b) + 0.007, 0.0), (_bucket_radius(h_lo_t) + 0.007, h_lo_t - h_lo_b)],
            wall=0.009,
            material=mat_iron,
            name="bucket_hoop_lower",
        )
        .smooth(35.0)
        .place("bottom", at=mw.Point(0.0, bucket_bot_y + h_lo_b, 0.0))
    )
    h_hi_b, h_hi_t = bucket_h - 0.064, bucket_h - 0.034
    hoop_hi = (
        mw.lathe(
            [(_bucket_radius(h_hi_b) + 0.007, 0.0), (_bucket_radius(h_hi_t) + 0.007, h_hi_t - h_hi_b)],
            wall=0.009,
            material=mat_iron,
            name="bucket_hoop_upper",
        )
        .smooth(35.0)
        .place("bottom", at=mw.Point(0.0, bucket_bot_y + h_hi_b, 0.0))
    )

    # Iron bail ears + arched iron bail handle meeting the hook ring
    ear_l = (
        mw.box(0.016, 0.068, 0.032, bevel=0.003, material=mat_iron, name="bucket_ear_left")
        .place("bottom", at=mw.Point(b_r_top - 0.002, bucket_bot_y + bucket_h - 0.032, 0.0))
    )
    ear_r = ear_l.mirrored("left", name="bucket_ear_right")
    bail_path = mw.arc(
        mw.Point(b_r_top + 0.002, bucket_bot_y + bucket_h + 0.020, 0.0),
        mw.Point(0.0, bail_top_y, 0.0),
        mw.Point(-(b_r_top + 0.002), bucket_bot_y + bucket_h + 0.020, 0.0),
    )
    bucket_bail = (
        mw.tube(bail_path, radius=0.007, sides=8, material=mat_iron, name="bucket_bail")
        .smooth(45.0)
    )

    bucket = mw.group(
        "bucket",
        rope_knot,
        hook_ring,
        bucket_body,
        bucket_water,
        hoop_lo,
        hoop_hi,
        ear_l,
        ear_r,
        bucket_bail,
    )

    return mw.asset(
        "village_well",
        well_base,
        roof_frame,
        roof_covered,
        ridge_cap,
        bearing_l,
        bearing_r,
        windlass,
        well_rope,
        bucket_socket,
        bucket,
        budget=9000,
        palette=pal,
        detail="medium",
        style="neutral",
        masks=["wear", "cover"],
    )
