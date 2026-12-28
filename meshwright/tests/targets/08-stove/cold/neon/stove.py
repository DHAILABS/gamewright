"""Cast-iron wood stove on a raised brick hearth for a village schoolroom."""

import meshwright as mw


def _make_brick_hearth(
    brick_upper_a: mw.Material,
    brick_upper_b: mw.Material,
    brick_scorched: mw.Material,
    brick_scorch_edge: mw.Material,
    brick_lower_a: mw.Material,
    brick_lower_b: mw.Material,
    mortar_pale: mw.Material,
    mortar_soot: mw.Material,
    mortar_floor: mw.Material,
) -> mw.Group:
    """Build a 1.0 m x 0.9 m x 0.12 m raised hearth of weathered bricks in mortar."""
    # Grounded dirtied mortar bedding at floor level (y = 0.000 .. 0.014)
    base_dirt = mw.box(
        0.992, 0.014, 0.892, material=mortar_floor, name="hearth_base_dirt"
    ).place("bottom", at=mw.ORIGIN)

    # Pale mortar core sitting on base bedding (y = 0.014 .. 0.116)
    mortar_core = mw.box(
        0.986, 0.102, 0.886, material=mortar_pale, name="hearth_mortar"
    ).place("bottom", at=base_dirt.at("top"))

    # Soot- and ash-darkened mortar in the joints directly in front of the firebox door
    mortar_front_soot = mw.box(
        0.520, 0.008, 0.280, material=mortar_soot, name="hearth_mortar_soot"
    ).place("bottom", at=mw.Point(0.0, 0.110, 0.255))

    joint = 0.010
    row_d = (0.900 - 7 * joint) / 8.0  # 0.10375 m
    full_l = (1.000 - 4 * joint) / 5.0  # 0.192 m
    half_l = (1.000 - 4 * full_l - 5 * joint) / 2.0  # 0.091 m

    low_y0 = 0.014
    low_h = 0.048  # y = 0.014 .. 0.062
    up_y0 = 0.070  # 8 mm horizontal pale mortar joint (0.062 .. 0.070)
    up_h = 0.050  # y = 0.070 .. 0.120

    # --- Lower course perimeter bricks (y = 0.014 .. 0.062) ---
    low_a_parts: list[mw.Part] = []
    low_b_parts: list[mw.Part] = []

    for row_tag, z_c, phase in (
        ("front", 0.450 - row_d / 2.0, 0),
        ("back", -0.450 + row_d / 2.0, 1),
    ):
        for i in range(5):
            x_c = -0.500 + full_l / 2.0 + i * (full_l + joint)
            is_dark = (i + phase) % 2 == 1
            mat = brick_lower_b if is_dark else brick_lower_a
            b = mw.box(
                full_l, low_h, row_d, material=mat, name=f"low_{row_tag}_{i}"
            ).place("bottom", at=mw.Point(x_c, low_y0, z_c))
            (low_b_parts if is_dark else low_a_parts).append(b)

    side_span = 0.900 - 2 * row_d - 2 * joint  # 0.6725 m
    side_l = (side_span - 2 * joint) / 3.0  # 0.2175 m
    z_start = -0.450 + row_d + joint + side_l / 2.0
    for side_tag, x_c, phase in (
        ("left", 0.500 - row_d / 2.0, 0),
        ("right", -0.500 + row_d / 2.0, 1),
    ):
        for i in range(3):
            z_c = z_start + i * (side_l + joint)
            is_dark = (i + phase) % 2 == 0
            mat = brick_lower_b if is_dark else brick_lower_a
            b = mw.box(
                row_d, low_h, side_l, material=mat, name=f"low_{side_tag}_{i}"
            ).place("bottom", at=mw.Point(x_c, low_y0, z_c))
            (low_b_parts if is_dark else low_a_parts).append(b)

    # --- Upper course full running-bond hearth deck (y = 0.070 .. 0.120) ---
    up_a_parts: list[mw.Part] = []
    up_b_parts: list[mw.Part] = []
    up_scorched_parts: list[mw.Part] = []
    up_scorch_edge_parts: list[mw.Part] = []

    for r in range(8):
        z_c = -0.450 + row_d / 2.0 + r * (row_d + joint)
        if r % 2 == 0:
            x_cur = -0.500
            lengths = [full_l] * 5
        else:
            x_cur = -0.500
            lengths = [half_l, full_l, full_l, full_l, full_l, half_l]
        for c, blen in enumerate(lengths):
            x_c = x_cur + blen / 2.0
            x_cur += blen + joint
            # Core soot/ash scorch directly under ash lip & firebox door, feathered outward
            in_core_scorch = (r == 5 and abs(x_c) < 0.16) or (r == 6 and abs(x_c) < 0.22)
            in_edge_scorch = (
                (r == 5 and 0.16 <= abs(x_c) < 0.34)
                or (r == 6 and 0.22 <= abs(x_c) < 0.36)
                or (r == 7 and abs(x_c) < 0.22)
            )
            if in_core_scorch:
                b = mw.box(
                    blen, up_h, row_d, material=brick_scorched, name=f"up_r{r}_c{c}"
                ).place("bottom", at=mw.Point(x_c, up_y0, z_c))
                up_scorched_parts.append(b)
            elif in_edge_scorch:
                b = mw.box(
                    blen, up_h, row_d, material=brick_scorch_edge, name=f"up_r{r}_c{c}"
                ).place("bottom", at=mw.Point(x_c, up_y0, z_c))
                up_scorch_edge_parts.append(b)
            else:
                is_dark = ((r * 7 + c * 5 + (r // 2)) % 2) == 1
                mat = brick_upper_b if is_dark else brick_upper_a
                b = mw.box(
                    blen, up_h, row_d, material=mat, name=f"up_r{r}_c{c}"
                ).place("bottom", at=mw.Point(x_c, up_y0, z_c))
                (up_b_parts if is_dark else up_a_parts).append(b)

    bricks_low_a = mw.merge("hearth_bricks_low", *low_a_parts)
    bricks_low_b = mw.merge("hearth_bricks_low_dark", *low_b_parts)
    bricks_up_a = mw.merge("hearth_bricks_top", *up_a_parts)
    bricks_up_b = mw.merge("hearth_bricks_top_dark", *up_b_parts)
    bricks_scorched = mw.merge("hearth_bricks_scorched", *up_scorched_parts)
    bricks_scorch_edge = mw.merge("hearth_bricks_soot_edge", *up_scorch_edge_parts)

    return mw.group(
        "hearth",
        base_dirt,
        mortar_core,
        mortar_front_soot,
        bricks_low_a,
        bricks_low_b,
        bricks_up_a,
        bricks_up_b,
        bricks_scorched,
        bricks_scorch_edge,
    )


def _make_legs(
    stove_z: float,
    hearth_top: float,
    iron_dark: mw.Material,
) -> mw.Group:
    """Build four short turned cast-iron corner legs from y=0.120 to y=0.256."""
    leg_profile = [
        (0.036, 0.000),
        (0.036, 0.015),
        (0.029, 0.024),
        (0.023, 0.042),
        (0.026, 0.074),
        (0.034, 0.104),
        (0.037, 0.124),
        (0.038, 0.136),
    ]
    leg_fl = (
        mw.lathe(leg_profile, sides=12, material=iron_dark, name="leg_front_left")
        .place("bottom", at=mw.Point(0.256, hearth_top, stove_z + 0.206))
        .smooth(crease=45)
    )

    center = mw.Point(0.0, 0.0, stove_z)
    leg_fr = leg_fl.mirrored("left", at=center, name="leg_front_right")
    leg_bl = leg_fl.mirrored("front", at=center, name="leg_back_left")
    leg_br = leg_fr.mirrored("front", at=center, name="leg_back_right")

    return mw.group("legs", leg_fl, leg_fr, leg_bl, leg_br)


def _make_brass_rail(
    stove_z: float,
    rail_y: float,
    brass_polished: mw.Material,
    brass_dull: mw.Material,
) -> mw.Group:
    """Build brass rail around the top edge on 8 short brackets."""
    rx = 0.360
    z_front = stove_z + 0.310  # +0.210
    z_back = stove_z - 0.310   # -0.410
    r_bar = 0.011

    # Front bar is bright hand-polished brass; side & back bars are dull tarnished brass
    rail_front = mw.rod(
        mw.Point(-rx, rail_y, z_front),
        mw.Point(+rx, rail_y, z_front),
        r_bar,
        sides=16,
        material=brass_polished,
        name="rail_front",
    ).smooth(crease=45)
    rail_back = mw.rod(
        mw.Point(-rx, rail_y, z_back),
        mw.Point(+rx, rail_y, z_back),
        r_bar,
        sides=16,
        material=brass_dull,
        name="rail_back",
    ).smooth(crease=45)
    rail_left = mw.rod(
        mw.Point(+rx, rail_y, z_back),
        mw.Point(+rx, rail_y, z_front),
        r_bar,
        sides=16,
        material=brass_dull,
        name="rail_left",
    ).smooth(crease=45)
    rail_right = mw.rod(
        mw.Point(-rx, rail_y, z_back),
        mw.Point(-rx, rail_y, z_front),
        r_bar,
        sides=16,
        material=brass_dull,
        name="rail_right",
    ).smooth(crease=45)

    # Turned corner ball joints (dull tarnished brass)
    r_ball = 0.0165
    ball_proto = mw.lathe(
        [
            (0.0, 0.0),
            (r_ball * 0.65, r_ball * 0.24),
            (r_ball * 0.94, r_ball * 0.65),
            (r_ball, r_ball),
            (r_ball * 0.94, r_ball * 1.35),
            (r_ball * 0.65, r_ball * 1.76),
            (0.0, r_ball * 2.0),
        ],
        sides=12,
        smooth=False,
        material=brass_dull,
        name="rail_corner_fl",
    ).smooth(crease=60)

    corners = [
        ball_proto.place("center", at=mw.Point(+rx, rail_y, z_front)).named("rail_corner_fl"),
        ball_proto.place("center", at=mw.Point(-rx, rail_y, z_front)).named("rail_corner_fr"),
        ball_proto.place("center", at=mw.Point(+rx, rail_y, z_back)).named("rail_corner_bl"),
        ball_proto.place("center", at=mw.Point(-rx, rail_y, z_back)).named("rail_corner_br"),
    ]

    # Short turned brackets connecting moulded cornice to rail (8 brackets: 2 per side)
    brackets: list[mw.Group] = []
    bracket_stem_profile = [
        (0.015, 0.000),
        (0.015, 0.007),
        (0.008, 0.010),
        (0.007, 0.036),
    ]

    def _bracket_along_z(x_pos: float, z_wall: float, z_rail: float, bname: str) -> mw.Group:
        sign = 1.0 if z_rail > z_wall else -1.0
        rot = 90 if sign > 0 else -90
        anchor = "back" if sign > 0 else "front"
        stem = (
            mw.lathe(bracket_stem_profile, sides=12, material=brass_dull, name=f"{bname}_stem")
            .turn(rot, about="left")
            .place(anchor, at=mw.Point(x_pos, rail_y, z_wall - sign * 0.004))
            .smooth(45)
        )
        collar = (
            mw.cylinder(0.015, 0.018, sides=12, material=brass_dull, name=f"{bname}_collar")
            .turn(90, about="front")
            .place("center", at=mw.Point(x_pos, rail_y, z_rail))
            .smooth(45)
        )
        return mw.group(bname, stem, collar)

    def _bracket_along_x(z_pos: float, x_wall: float, x_rail: float, bname: str) -> mw.Group:
        sign = 1.0 if x_rail > x_wall else -1.0
        rot = -90 if sign > 0 else 90
        anchor = "right" if sign > 0 else "left"
        stem = (
            mw.lathe(bracket_stem_profile, sides=12, material=brass_dull, name=f"{bname}_stem")
            .turn(rot, about="front")
            .place(anchor, at=mw.Point(x_wall - sign * 0.004, rail_y, z_pos))
            .smooth(45)
        )
        collar = (
            mw.cylinder(0.015, 0.018, sides=12, material=brass_dull, name=f"{bname}_collar")
            .turn(90, about="left")
            .place("center", at=mw.Point(x_rail, rail_y, z_pos))
            .smooth(45)
        )
        return mw.group(bname, stem, collar)

    for tag, sx in (("l", +0.21), ("r", -0.21)):
        brackets.append(_bracket_along_z(sx, stove_z + 0.278, z_front, f"bracket_front_{tag}"))
        brackets.append(_bracket_along_z(sx, stove_z - 0.278, z_back, f"bracket_back_{tag}"))
    for tag, sz in (("f", stove_z + 0.16), ("b", stove_z - 0.16)):
        brackets.append(_bracket_along_x(sz, +0.328, +rx, f"bracket_left_{tag}"))
        brackets.append(_bracket_along_x(sz, -0.328, -rx, f"bracket_right_{tag}"))

    return mw.group(
        "brass_rail",
        rail_front,
        rail_back,
        rail_left,
        rail_right,
        *corners,
        *brackets,
    )


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette("palette.json")

    # --- Realistic PBR materials (all tints & coating tints strictly from palette.json) ---
    # Rough dark stove-blacked cast iron: matte pal.iron film over pitted cast_iron with crisp edge wear
    iron_dark = mw.material(
        "cast_iron", coating="paint", coating_tint=pal.iron, wear=0.34, grime=0.42, scale=0.55
    )
    # Heavy velvety black soot coating over cast iron (round firebox door and pipe collar)
    iron_soot_heavy = mw.material(
        "cast_iron", coating="paint", coating_tint=pal.soot, wear=0.0, grime=0.92, scale=0.45
    )
    # Soot-darkened cast iron with crisp worn edges for the firebox door & air grille
    iron_soot_door = mw.material(
        "cast_iron", coating="paint", coating_tint=pal.soot, wear=0.14, grime=0.78, scale=0.5
    )
    # Patchy crevice rust confined strictly to structural crevices & recessed trim seams
    iron_rust_seam = mw.material(
        "cast_iron", coating="rust", wear=0.88, grime=0.25, scale=0.30
    )
    # Smooth rolled sheet-iron stove pipe (steel base = smooth sheet, NOT pitted cast iron)
    pipe_steel_soot = mw.material(
        "steel", coating="paint", coating_tint=pal.soot, wear=0.22, grime=0.55, scale=0.8
    )
    pipe_lower_soot = mw.material(
        "steel", coating="paint", coating_tint=pal.soot, wear=0.05, grime=0.88, scale=0.8
    )
    # Deep matte soot firebox interior
    firebox_soot = mw.material("granite", tint=pal.soot, grime=0.85, scale=0.5)

    # Brass: bright hand-polished metallic brass vs dull matte tarnished brass
    brass_polished = mw.material("brass", tint=pal.brass, wear=0.0, grime=0.0)
    brass_dull = mw.material(
        "brass", coating="paint", coating_tint=pal.floor_dirt, wear=0.35, grime=0.70, scale=0.5
    )

    # Weathered rough bricks (sandstone grain avoids brand-new glossy terracotta orange)
    brick_upper_a = mw.material("sandstone", tint=pal.brick, grime=0.52, scale=0.55)
    brick_upper_b = mw.material("sandstone", tint=pal.brick_dark, grime=0.56, scale=0.55)
    brick_scorched = mw.material(
        "sandstone", tint=pal.soot, coating="soot", wear=0.65, grime=0.85, scale=0.5
    )
    brick_scorch_edge = mw.material(
        "sandstone", tint=pal.brick_dark, coating="soot", wear=0.82, grime=0.82, scale=0.5
    )
    brick_lower_a = mw.material("sandstone", tint=pal.brick, grime=0.88, scale=0.55)
    brick_lower_b = mw.material("sandstone", tint=pal.brick_dark, grime=0.92, scale=0.55)
    mortar_pale = mw.material("sandstone", tint=pal.mortar, grime=0.42, scale=0.55)
    mortar_soot = mw.material(
        "sandstone", tint=pal.soot, grime=0.85, scale=0.5
    )
    mortar_floor = mw.material("sandstone", tint=pal.floor_dirt, grime=0.85, scale=0.55)

    # 1. Raised brick hearth: 1.0 m wide x 0.9 m deep x 0.12 m high
    hearth = _make_brick_hearth(
        brick_upper_a,
        brick_upper_b,
        brick_scorched,
        brick_scorch_edge,
        brick_lower_a,
        brick_lower_b,
        mortar_pale,
        mortar_soot,
        mortar_floor,
    )
    hearth_top = 0.120

    # Stove set back from hearth front edge: centered at Z = -0.10 m
    stove_z = -0.100
    center_stove = mw.Point(0.0, 0.0, stove_z)

    # 2. Four short turned cast-iron legs (y = 0.120 .. 0.256)
    legs = _make_legs(stove_z, hearth_top, iron_dark)

    # 3. Cast-iron box body (0.60 m wide x 0.50 m deep x 0.70 m tall: y = 0.250 .. 0.950)
    base_plate = mw.box(
        0.630, 0.035, 0.530, bevel=0.007, material=iron_dark, name="base_plate"
    ).place("bottom", at=mw.Point(0.0, 0.250, stove_z))

    # Projecting front ash shelf beneath the firebox door (heavy soot)
    ash_lip = mw.box(
        0.440, 0.022, 0.070, bevel=0.005, material=iron_soot_heavy, name="ash_lip"
    ).place("bottom_back", at=base_plate.at("bottom_front").move(back=0.015))

    # Hollow stove carcass (sooty inside firebox)
    body_h = 0.605
    body_y0 = 0.285
    body_shell = mw.box(
        0.580, body_h, 0.450, wall=0.028, open="front", material=iron_soot_heavy, name="body_shell"
    ).place("bottom_back", at=mw.Point(0.0, body_y0, stove_z - 0.240))

    # Exterior rough dark cast-iron side & back panels (no broad rust wash)
    side_panel_l = mw.box(
        0.008, body_h - 0.016, 0.436, material=iron_dark, name="side_panel_left"
    ).place("right", at=mw.Point(+0.288, body_y0 + body_h / 2.0, stove_z - 0.015))
    side_panel_r = side_panel_l.mirrored("left", at=center_stove, name="side_panel_right")
    back_panel = mw.box(
        0.540, body_h - 0.016, 0.008, material=iron_dark, name="back_panel"
    ).place("front", at=mw.Point(0.0, body_y0 + body_h / 2.0, stove_z - 0.238))

    # Front cast-iron face plate in rough dark cast iron with firebox opening
    front_z = stove_z + 0.225  # +0.125 (front surface at +0.140)
    front_plate = mw.wall(
        mw.Point(-0.290, body_y0, front_z),
        mw.Point(+0.290, body_y0, front_z),
        height=body_h,
        thickness=0.030,
        material=iron_dark,
        openings=[
            mw.opening(
                at=0.290,
                width=0.310,
                height=0.330,
                sill=0.140,
                top="flat",
                name="firebox",
            )
        ],
        name="front_plate",
    )

    # Heavy soot blackening round and especially above the firebox door on the front face
    door_soot_surround = mw.wall(
        mw.Point(-0.235, 0.365, front_z + 0.0145),
        mw.Point(+0.235, 0.365, front_z + 0.0145),
        height=0.520,  # rises all the way to y = 0.885 above the door!
        thickness=0.005,
        material=iron_soot_heavy,
        openings=[
            mw.opening(
                at=0.235,
                width=0.314,
                height=0.334,
                sill=0.058,
                top="flat",
                name="soot_opening",
            )
        ],
        name="door_soot_surround",
    )

    # Dark soot-lined firebox backplate visible through the air grille and when door opens
    firebox_back = mw.box(
        0.500, 0.500, 0.014, material=firebox_soot, name="firebox_liner"
    ).place("bottom_back", at=mw.Point(0.0, body_y0 + 0.032, stove_z - 0.212))

    # Four corner pilasters in dark cast iron (total body ~0.604 x 0.504)
    pilaster_fl = mw.box(
        0.034, body_h, 0.034, bevel=0.005, material=iron_dark, name="pilaster_front_left"
    ).place("bottom", at=mw.Point(+0.285, body_y0, stove_z + 0.233))
    pilaster_fr = pilaster_fl.mirrored("left", at=center_stove, name="pilaster_front_right")
    pilaster_bl = pilaster_fl.mirrored("front", at=center_stove, name="pilaster_back_left")
    pilaster_br = pilaster_fr.mirrored("front", at=center_stove, name="pilaster_back_right")

    # Side cast-iron panel frame ribs (dark cast iron)
    side_rail_top_l = mw.box(
        0.012, 0.028, 0.440, material=iron_dark, name="side_trim_top_l"
    ).place("right", at=mw.Point(+0.294, body_y0 + body_h - 0.055, stove_z))
    side_rail_bot_l = mw.box(
        0.012, 0.028, 0.440, material=iron_dark, name="side_trim_bot_l"
    ).place("right", at=mw.Point(+0.294, body_y0 + 0.055, stove_z))
    side_rib_mid_l = mw.box(
        0.012, body_h - 0.130, 0.028, material=iron_dark, name="side_rib_mid_l"
    ).place("right", at=mw.Point(+0.294, body_y0 + body_h / 2.0, stove_z))
    side_trim_l = mw.group("side_trim_left", side_rail_top_l, side_rail_bot_l, side_rib_mid_l)
    side_trim_r = side_trim_l.mirrored("left", at=center_stove, name="side_trim_right")

    # Thin crevice rust fillets tucked strictly into structural seams (base, frieze, pilasters)
    rust_seams_parts = [
        # Base-to-body seam crevice around left, right, front, and back
        mw.box(0.018, 0.018, 0.460, material=iron_rust_seam, name="rust_base_l").place(
            "bottom_right", at=mw.Point(+0.288, body_y0, stove_z - 0.010)
        ),
        mw.box(0.018, 0.018, 0.460, material=iron_rust_seam, name="rust_base_r").place(
            "bottom_left", at=mw.Point(-0.288, body_y0, stove_z - 0.010)
        ),
        mw.box(0.560, 0.018, 0.018, material=iron_rust_seam, name="rust_base_b").place(
            "bottom_front", at=mw.Point(0.0, body_y0, stove_z - 0.238)
        ),
        # Vertical crevice beads tucked inside pilaster seams on left, right, and back
        mw.box(0.012, body_h - 0.020, 0.014, material=iron_rust_seam, name="rust_pil_fl").place(
            "right", at=mw.Point(+0.291, body_y0 + body_h / 2.0, stove_z + 0.214)
        ),
        mw.box(0.012, body_h - 0.020, 0.014, material=iron_rust_seam, name="rust_pil_bl").place(
            "right", at=mw.Point(+0.291, body_y0 + body_h / 2.0, stove_z - 0.214)
        ),
        mw.box(0.012, body_h - 0.020, 0.014, material=iron_rust_seam, name="rust_pil_fr").place(
            "left", at=mw.Point(-0.291, body_y0 + body_h / 2.0, stove_z + 0.214)
        ),
        mw.box(0.012, body_h - 0.020, 0.014, material=iron_rust_seam, name="rust_pil_br").place(
            "left", at=mw.Point(-0.291, body_y0 + body_h / 2.0, stove_z - 0.214)
        ),
        mw.box(0.014, body_h - 0.020, 0.012, material=iron_rust_seam, name="rust_back_l").place(
            "front", at=mw.Point(+0.266, body_y0 + body_h / 2.0, stove_z - 0.241)
        ),
        mw.box(0.014, body_h - 0.020, 0.012, material=iron_rust_seam, name="rust_back_r").place(
            "front", at=mw.Point(-0.266, body_y0 + body_h / 2.0, stove_z - 0.241)
        ),
    ]
    rust_seams = mw.merge("body_rust_crevices", *rust_seams_parts)

    # Moulded top edge (3 stepped bevelled tiers: y = 0.890 .. 0.950)
    # Recessed neck frieze under overhanging cornice catches patchy crevice rust
    top_frieze = mw.box(
        0.616, 0.018, 0.516, bevel=0.005, material=iron_rust_seam, name="top_frieze"
    ).place("bottom", at=mw.Point(0.0, 0.890, stove_z))
    top_cornice = mw.box(
        0.656, 0.028, 0.556, bevel=0.009, material=iron_dark, name="top_cornice"
    ).place("bottom", at=top_frieze.at("top"))
    top_plate = mw.box(
        0.616, 0.014, 0.516, bevel=0.004, material=iron_dark, name="top_plate"
    ).place("bottom", at=top_cornice.at("top"))

    # Removable cast-iron circular hotplate ring on front half of stove top
    hotplate = mw.lathe(
        [(0.105, 0.0), (0.105, 0.005), (0.098, 0.008), (0.0, 0.008)],
        sides=16,
        material=iron_dark,
        name="hotplate_lid",
    ).place("bottom", at=mw.Point(0.0, 0.950, stove_z + 0.115)).smooth(crease=40)

    body = mw.group(
        "body",
        base_plate,
        ash_lip,
        body_shell,
        side_panel_l,
        side_panel_r,
        back_panel,
        front_plate,
        door_soot_surround,
        firebox_back,
        pilaster_fl,
        pilaster_fr,
        pilaster_bl,
        pilaster_br,
        side_trim_l,
        side_trim_r,
        rust_seams,
        top_frieze,
        top_cornice,
        top_plate,
        hotplate,
    )

    # 4. Hinged firebox door with cast grille for air and polished brass knob
    # Hinges on the stove's own left (+X edge)
    door_w, door_h, door_t = 0.370, 0.390, 0.022
    door_y0 = 0.395
    door_z_back = front_z + 0.016  # +0.141 (clears door_soot_surround flush)
    door_z_mid = door_z_back + door_t / 2.0

    frame_rail = 0.048
    frame_stile = 0.048
    door_bot = mw.box(
        door_w, frame_rail, door_t, bevel=0.004, material=iron_soot_door, name="door_frame_bot"
    ).place("bottom_back", at=mw.Point(0.0, door_y0, door_z_back))
    door_top = mw.box(
        door_w, frame_rail, door_t, bevel=0.004, material=iron_soot_door, name="door_frame_top"
    ).place("top_back", at=mw.Point(0.0, door_y0 + door_h, door_z_back))
    inner_h = door_h - 2 * frame_rail
    door_left_stile = mw.box(
        frame_stile, inner_h + 0.008, door_t, bevel=0.004, material=iron_soot_door, name="door_stile_left"
    ).place("bottom_left_back", at=mw.Point(+door_w / 2.0, door_y0 + frame_rail - 0.004, door_z_back))
    door_right_stile = mw.box(
        frame_stile, inner_h + 0.008, door_t, bevel=0.004, material=iron_soot_door, name="door_stile_right"
    ).place("bottom_right_back", at=mw.Point(-door_w / 2.0, door_y0 + frame_rail - 0.004, door_z_back))

    grille_h = 0.135
    mid_rail_y0 = door_y0 + frame_rail + grille_h  # 0.578
    door_mid_rail = mw.box(
        door_w - 2 * frame_stile + 0.008, 0.026, door_t, bevel=0.003, material=iron_soot_door, name="door_mid_rail"
    ).place("bottom_back", at=mw.Point(0.0, mid_rail_y0, door_z_back))

    upper_panel_h = (door_y0 + door_h - frame_rail) - (mid_rail_y0 + 0.026) + 0.008
    door_upper_panel = mw.box(
        door_w - 2 * frame_stile + 0.008,
        upper_panel_h,
        0.014,
        material=iron_soot_heavy,
        name="door_upper_panel",
    ).place("bottom_back", at=mw.Point(0.0, mid_rail_y0 + 0.022, door_z_back))
    door_plaque = mw.box(
        0.210, 0.088, 0.010, bevel=0.003, material=iron_soot_door, name="door_plaque"
    ).place("back", at=door_upper_panel.at("front"))

    # Cast air grille: 7 vertical cast-iron bars + horizontal damper bar
    grille_y_mid = door_y0 + frame_rail + grille_h / 2.0
    grille_bars: list[mw.Part] = []
    n_bars = 7
    bar_span = 0.234
    for i in range(n_bars):
        bx = -bar_span / 2.0 + i * (bar_span / (n_bars - 1))
        grille_bars.append(
            mw.box(
                0.012, grille_h + 0.012, 0.014, material=iron_soot_door, name=f"grille_bar_{i}"
            ).place("center", at=mw.Point(bx, grille_y_mid, door_z_mid))
        )
    grille_cross = mw.box(
        door_w - 2 * frame_stile + 0.008,
        0.016,
        0.012,
        material=iron_soot_door,
        name="grille_crossbar",
    ).place("center", at=mw.Point(0.0, grille_y_mid, door_z_mid))
    grille = mw.merge("door_air_grille", *grille_bars, grille_cross)

    # Hinges on the stove's own left (+X edge of door)
    hinge_x = +door_w / 2.0 + 0.008  # +0.193
    hinge_z = door_z_back + 0.008    # +0.149
    hinge_ys = (door_y0 + 0.085, door_y0 + door_h - 0.085)

    fixed_hinges: list[mw.Part] = []
    moving_hinges: list[mw.Part] = []
    for idx, hy in enumerate(hinge_ys, start=1):
        fixed_plate = mw.box(
            0.034, 0.064, 0.010, material=iron_dark, name=f"hinge_fixed_leaf_{idx}"
        ).place("back_right", at=mw.Point(hinge_x - 0.004, hy, door_z_back))
        knuckle_bot = mw.cylinder(
            0.010, 0.018, sides=12, material=iron_dark, name=f"hinge_knuckle_bot_{idx}"
        ).place("center", at=mw.Point(hinge_x, hy - 0.020, hinge_z)).smooth(45)
        knuckle_top = mw.cylinder(
            0.010, 0.018, sides=12, material=iron_dark, name=f"hinge_knuckle_top_{idx}"
        ).place("center", at=mw.Point(hinge_x, hy + 0.020, hinge_z)).smooth(45)
        fixed_hinges.extend([fixed_plate, knuckle_bot, knuckle_top])

        mov_strap = mw.box(
            0.054, 0.024, 0.008, material=iron_soot_door, name=f"hinge_door_strap_{idx}"
        ).place("left_back", at=mw.Point(hinge_x, hy, door_z_back + door_t - 0.002))
        mov_knuckle = mw.cylinder(
            0.0105, 0.022, sides=12, material=iron_soot_door, name=f"hinge_door_knuckle_{idx}"
        ).place("center", at=mw.Point(hinge_x, hy, hinge_z)).smooth(45)
        moving_hinges.extend([mov_strap, mov_knuckle])

    hinges_fixed_group = mw.group("hinges_fixed", *fixed_hinges)

    # Bright hand-polished brass knob on the stove's own right (-X edge of door)
    knob_profile = [
        (0.020, 0.000),
        (0.020, 0.006),
        (0.009, 0.011),
        (0.009, 0.024),
        (0.022, 0.037),
        (0.017, 0.050),
        (0.000, 0.056),
    ]
    door_knob = (
        mw.lathe(knob_profile, sides=16, smooth=False, material=brass_polished, name="door_knob")
        .turn(90, about="left")
        .place("back", at=mw.Point(-door_w / 2.0 + 0.026, mid_rail_y0 + 0.013, door_z_back + door_t - 0.002))
        .smooth(crease=60)
    )

    door = mw.group(
        "firebox_door",
        door_bot,
        door_top,
        door_left_stile,
        door_right_stile,
        door_mid_rail,
        door_upper_panel,
        door_plaque,
        grille,
        *moving_hinges,
        door_knob,
    ).hinge(at=mw.Point(hinge_x, door_y0 + door_h / 2.0, hinge_z), about="up", max=100.0)

    # 5. Brass rail round the top on short brackets (y = 0.922 m)
    brass_rail = _make_brass_rail(stove_z, 0.922, brass_polished, brass_dull)

    # 6. Round stove pipe (0.15 m diameter) rising from back of top to 2.2 m above floor, with collar
    pipe_z = stove_z - 0.125  # -0.225 (back of the stove top)
    pipe_y0 = 0.950
    pipe_top_y = 2.200

    # Wide blackened soot apron on the stove top directly round the pipe collar
    collar_soot_apron = mw.lathe(
        [
            (0.180, 0.000),
            (0.175, 0.0025),
            (0.000, 0.0025),
        ],
        sides=16,
        material=iron_soot_heavy,
        name="collar_soot_apron",
    ).place("bottom", at=mw.Point(0.0, pipe_y0, pipe_z)).smooth(crease=40)

    # Cast-iron flue collar where pipe leaves stove (heavy matte soot, y = 0.950 .. 1.035)
    collar = mw.lathe(
        [
            (0.106, 0.000),
            (0.106, 0.014),
            (0.090, 0.024),
            (0.086, 0.072),
            (0.092, 0.079),
            (0.074, 0.085),
        ],
        sides=16,
        material=iron_soot_heavy,
        name="pipe_collar",
    ).place("bottom", at=mw.Point(0.0, pipe_y0, pipe_z)).smooth(crease=40)

    collar_bolt = mw.cylinder(
        0.007, 0.009, sides=6, material=iron_soot_heavy, name="collar_bolt"
    ).place("bottom", at=mw.Point(0.095, pipe_y0 + 0.014, pipe_z))
    collar_bolts = collar_bolt.around(4, about="up", at=mw.Point(0.0, pipe_y0, pipe_z), start=45.0)

    # Smooth rolled sheet-iron stove pipe: exact 0.15 m diameter, rising to y = 2.200 m
    # Lower section (above collar to slip-joint) is heavily sooted; upper section is dark matte flue steel
    pipe_start_y = pipe_y0 + 0.075  # 1.025 (sits 10 mm inside collar)
    pipe_mid_y = 1.600
    pipe_lower = mw.cylinder(
        0.075,
        pipe_mid_y - pipe_start_y,
        sides=16,
        material=pipe_lower_soot,
        name="stove_pipe_lower",
    ).place("bottom", at=mw.Point(0.0, pipe_start_y, pipe_z)).smooth(crease=45)

    pipe_upper = mw.lathe(
        [
            (0.075, 0.000),
            (0.075, pipe_top_y - pipe_mid_y),
        ],
        sides=16,
        wall=0.004,
        material=pipe_steel_soot,
        name="stove_pipe",
    ).place("bottom", at=mw.Point(0.0, pipe_mid_y, pipe_z)).smooth(crease=45)

    # Rolled slip-joint seam band where the two flue sections meet
    pipe_seam = mw.cylinder(
        0.079, 0.032, sides=16, material=pipe_lower_soot, name="pipe_seam_band"
    ).place("center", at=mw.Point(0.0, pipe_mid_y, pipe_z)).smooth(crease=45)

    # Small flue damper handle on the stove's own right side of the pipe
    damper_y = 1.180
    damper_stem = mw.rod(
        mw.Point(-0.070, damper_y, pipe_z),
        mw.Point(-0.125, damper_y, pipe_z),
        0.005,
        sides=8,
        material=iron_soot_door,
        name="damper_stem",
    ).smooth(45)
    damper_tab = mw.box(
        0.012, 0.042, 0.018, material=iron_soot_door, name="damper_tab"
    ).place("left", at=mw.Point(-0.122, damper_y, pipe_z))

    flue = mw.group(
        "flue",
        collar_soot_apron,
        collar,
        collar_bolts,
        pipe_lower,
        pipe_upper,
        pipe_seam,
        damper_stem,
        damper_tab,
    )

    return mw.asset(
        "stove",
        hearth,
        legs,
        body,
        hinges_fixed_group,
        door,
        brass_rail,
        flue,
        budget=6000,
        palette=pal,
        detail="medium",
        style="realistic",
        textures=1024,
    )
