"""Stylised hand-painted wooden water bucket with iron bands and an arched rope handle."""

import math
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "oak_warm": "#8f5e36",
            "oak_deep": "#6e4627",
            "iron_hoop": "#545b64",
            "iron_rivet": "#7e8690",
            "rope_hemp": "#c4a778",
            "water_blue": "#46899c",
        }
    )

    mat_wood = mw.material("oak", tint=pal.oak_warm, wear=0.35, grime=0.42, seed=seed)
    mat_wood_dark = mw.material("oak", tint=pal.oak_deep, wear=0.25, grime=0.45, seed=seed + 3)
    mat_iron = mw.material("cast_iron", tint=pal.iron_hoop, coating="rust", wear=0.30, grime=0.24, seed=seed)
    mat_rivet = mw.material("steel", tint=pal.iron_rivet, wear=0.40, grime=0.18, seed=seed + 5)
    mat_rope = mw.material("linen", tint=pal.rope_hemp, wear=0.35, grime=0.18, seed=seed)
    mat_water = mw.material("glazed_ceramic", tint=pal.water_blue, wear=0.10, grime=0.05, seed=seed + 7)

    # Chunky flared hollow wooden bucket body (open top, thick sturdy stave wall)
    r_bot = 0.135
    r_mid = 0.158
    r_top = 0.180
    body_h = 0.310
    wall_t = 0.024

    body = mw.lathe(
        [
            (r_bot, 0.0),
            (r_bot + 0.008, 0.045),
            (r_mid, body_h * 0.50),
            (r_top - 0.004, body_h - 0.032),
            (r_top, body_h),
        ],
        sides=16,
        wall=wall_t,
        material=mat_wood,
        name="bucket_body",
    ).place("bottom", at=mw.ORIGIN)

    # Recessed painted water surface inside the open bucket
    water_y = body_h - 0.068
    r_water = r_bot + (r_top - r_bot) * (water_y / body_h) - wall_t + 0.005
    water_disk = mw.cylinder(
        r_water,
        0.018,
        sides=16,
        material=mat_water,
        name="water_surface",
    ).place("top", at=mw.Point(0.0, water_y, 0.0))

    # Two true hollow forged iron hoops swept around the tapered outer staves (never blocking interior)
    hoop_lo_y = 0.066
    r_lo = r_bot + (r_top - r_bot) * (hoop_lo_y / body_h) + 0.006
    hoop_lower = mw.sweep(
        mw.rect(0.014, 0.046),
        mw.ring(mw.Point(0.0, hoop_lo_y, 0.0), r_lo, about="up"),
        material=mat_iron,
        name="hoop_lower",
    )

    hoop_hi_y = 0.240
    r_hi = r_bot + (r_top - r_bot) * (hoop_hi_y / body_h) + 0.006
    hoop_upper = mw.sweep(
        mw.rect(0.014, 0.048),
        mw.ring(mw.Point(0.0, hoop_hi_y, 0.0), r_hi, about="up"),
        material=mat_iron,
        name="hoop_upper",
    )

    # Chunky forged iron rivets spaced around both hoops (sharing atlas charts via around())
    rivet_proto_lo = mw.box(
        0.015,
        0.015,
        0.010,
        material=mat_rivet,
        name="rivet_lo",
    ).place("back", at=mw.Point(0.0, hoop_lo_y, r_lo + 0.004))
    rivets_lower = rivet_proto_lo.around(6, about="up", start=15.0, name="rivets_lower")

    rivet_proto_hi = mw.box(
        0.015,
        0.015,
        0.010,
        material=mat_rivet,
        name="rivet_hi",
    ).place("back", at=mw.Point(0.0, hoop_hi_y, r_hi + 0.004))
    rivets_upper = rivet_proto_hi.around(6, about="up", start=45.0, name="rivets_upper")

    # Forged iron handle lugs rising from the upper hoop on left & right sides
    lug_x = r_top + 0.004
    lug_y_top = body_h + 0.056
    ear_plate_l = mw.box(
        0.022,
        0.112,
        0.052,
        bevel=0.004,
        material=mat_iron,
        name="ear_plate_left",
    ).place("top_right", at=mw.Point(lug_x - 0.008, lug_y_top, 0.0))

    ear_ring_l = (
        mw.tube(
            mw.ring(mw.Point(lug_x + 0.002, lug_y_top - 0.018, 0.0), 0.020, about="left"),
            radius=0.0075,
            sides=8,
            material=mat_rivet,
            name="ear_ring_left",
        )
        .smooth()
    )
    ear_left = mw.group("ear_left", ear_plate_l, ear_ring_l)
    ear_right = ear_left.mirrored("left", name="ear_right")

    # Chunky arched hemp rope handle spanning between the two iron ear rings
    arch_lean_z = rng.jitter(0.024, 0.012)
    arch_h = body_h + 0.225 + rng.jitter(0.0, 0.010)
    rope_path = mw.arc(
        mw.Point(lug_x + 0.002, lug_y_top - 0.012, 0.0),
        mw.Point(0.0, arch_h, arch_lean_z),
        mw.Point(-(lug_x + 0.002), lug_y_top - 0.012, 0.0),
    )
    rope_arch = (
        mw.tube(rope_path, radius=0.016, sides=12, material=mat_rope, name="rope_handle")
        .smooth()
    )

    # Chunky rope whipping knots where the handle ties onto each iron ear ring
    knot_tilt = math.degrees(math.atan2(arch_lean_z, arch_h - (lug_y_top - 0.012)))
    knot_l = (
        mw.cylinder(0.024, 0.036, sides=12, material=mat_rope, name="rope_knot_left")
        .smooth()
        .turn(knot_tilt, about="left")
        .place("center", at=mw.Point(lug_x + 0.002, lug_y_top + 0.006, arch_lean_z * 0.12))
    )
    knot_r = knot_l.mirrored("left", name="rope_knot_right")

    # Wooden grip sleeve at the crown of the rope handle
    crown_wrap = (
        mw.cylinder(0.021, 0.095, sides=12, material=mat_wood_dark, name="handle_grip")
        .smooth()
        .turn(90.0, about="front")
        .place("center", at=rope_path.at(0.5))
    )

    return mw.asset(
        "water_bucket",
        mw.group("woodwork", body, water_disk),
        mw.group("ironwork", hoop_lower, hoop_upper, rivets_lower, rivets_upper, ear_left, ear_right),
        mw.group("handle", rope_arch, knot_l, knot_r, crown_wrap),
        budget=2500,
        palette=pal,
        detail="medium",
        style="painted",
        painted=mw.painted(light="up left front", warmth=0.55, edges=0.65, strokes=0.55),
        textures=1024,
    )
