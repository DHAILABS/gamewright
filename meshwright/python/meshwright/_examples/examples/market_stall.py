"""Wooden market stall with cloth awning (wind morph + clip), planked counter, hanging sign, and instanced apple crates.

Showcases every Slice 19 game-engine feature in one clean asset:
- `collision="auto"` (merged Godot-native `OMI_physics_body` / `OMI_physics_shape` shapes)
- `lod=[1.0, 0.5, 0.25, 0.1]` (four detail levels with switch distances and far form)
- `awning.morph("wind", ...)` + `mw.clip("breeze", ..., morphs={"wind": ...})` (Godot blend shapes)
- `lightmap_uv=True` (non-overlapping `TEXCOORD_1` with chart margin)
- Automatic glTF mesh instancing across repeated timber posts, crate boards, and apples

Defaults to `style="neutral"` for Godot 4; run with `--style painted` for baked painterly shading.
"""

from __future__ import annotations

import math

import meshwright as mw


def _make_crate_parts(
    center_x: float,
    base_y: float,
    center_z: float,
    yaw_deg: float,
    *,
    bottom_proto: mw.Part,
    tray_proto: mw.Part,
    long_slat_proto: mw.Part,
    short_slat_proto: mw.Part,
    corner_proto: mw.Part,
    apple_protos: list[mw.Part],
    crate_idx: int,
    rng: mw.Random,
) -> mw.Group:
    """Assemble one produce crate filled with instanced apples from shared prototypes."""
    cw, ch, cd = 0.44, 0.20, 0.32
    slat_t = 0.014
    post_w = 0.028

    parts: list[mw.Part] = []

    # Solid bottom board + raised grocer display tray so fruit heaps visibly above the rim
    parts.append(
        bottom_proto.named(f"crate{crate_idx}_bottom").place("bottom", at=mw.ORIGIN)
    )
    parts.append(
        tray_proto.named(f"crate{crate_idx}_tray").place("bottom", at=mw.Point(0.0, 0.112, 0.0))
    )

    # Four internal corner posts tying bottom, tray, and slats together
    px = cw * 0.5 - slat_t - post_w * 0.5
    pz = cd * 0.5 - slat_t - post_w * 0.5
    for idx, (sx, sz) in enumerate([(-1, -1), (1, -1), (-1, 1), (1, 1)], start=1):
        parts.append(
            corner_proto.named(f"crate{crate_idx}_post_{idx}").place(
                "bottom", at=mw.Point(sx * px, 0.012, sz * pz)
            )
        )

    # Front, back, left, and right horizontal slats (3 rows)
    row_ys = [0.018, 0.080, 0.142]
    for ri, ry in enumerate(row_ys, start=1):
        parts.append(
            long_slat_proto.named(f"crate{crate_idx}_fslat_{ri}").place(
                "bottom", at=mw.Point(0.0, ry, cd * 0.5 - slat_t * 0.5)
            )
        )
        parts.append(
            long_slat_proto.named(f"crate{crate_idx}_bslat_{ri}").place(
                "bottom", at=mw.Point(0.0, ry, -cd * 0.5 + slat_t * 0.5)
            )
        )
        parts.append(
            short_slat_proto.named(f"crate{crate_idx}_lslat_{ri}").place(
                "bottom", at=mw.Point(-cw * 0.5 + slat_t * 0.5, ry, 0.0)
            )
        )
        parts.append(
            short_slat_proto.named(f"crate{crate_idx}_rslat_{ri}").place(
                "bottom", at=mw.Point(cw * 0.5 - slat_t * 0.5, ry, 0.0)
            )
        )

    # Two tightly nested layers of instanced apples resting on the display tray (y = 0.126)
    tray_top_y = 0.126
    apple_n = 0
    # Bottom layer: 4 x 3 = 12 apples resting directly on the tray
    for ix in range(4):
        for iz in range(3):
            apple_n += 1
            ax = -0.126 + ix * 0.084 + rng.jitter(0.0, 0.003)
            az = -0.082 + iz * 0.082 + rng.jitter(0.0, 0.003)
            proto = apple_protos[(crate_idx + apple_n) % len(apple_protos)]
            parts.append(
                proto.named(f"crate{crate_idx}_apple_{apple_n}")
                .turn(rng.uniform(0.0, 360.0), about="up")
                .place("bottom", at=mw.Point(ax, tray_top_y, az))
            )

    # Upper layer: 3 x 2 = 6 apples nestled snugly into the pockets of the bottom layer
    for ix in range(3):
        for iz in range(2):
            apple_n += 1
            ax = -0.084 + ix * 0.084 + rng.jitter(0.0, 0.002)
            az = -0.041 + iz * 0.082 + rng.jitter(0.0, 0.002)
            proto = apple_protos[(crate_idx + apple_n + 1) % len(apple_protos)]
            parts.append(
                proto.named(f"crate{crate_idx}_apple_{apple_n}")
                .turn(rng.uniform(0.0, 360.0), about="up")
                .place("bottom", at=mw.Point(ax, tray_top_y + 0.050, az))
            )

    return (
        mw.group(f"crate_{crate_idx}", *parts)
        .turn(yaw_deg, about="up", around=mw.ORIGIN)
        .place("bottom", at=mw.Point(center_x, base_y, center_z))
    )


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "oak": "#785233",
            "pine": "#a88055",
            "crate_wood": "#966f46",
            "sign_wood": "#5d3f28",
            "iron": "#353940",
            "brass": "#c69e47",
            "awning_red": "#a93c33",
            "apple_red": "#b83228",
            "apple_gold": "#c99b34",
            "apple_green": "#698f3c",
        }
    )

    mat_oak = mw.material("oak", tint=pal.oak, wear=0.30, grime=0.22, seed=seed)
    mat_pine = mw.material("pine", tint=pal.pine, wear=0.26, grime=0.16, seed=seed + 1)
    mat_crate = mw.material("weathered_wood", tint=pal.crate_wood, wear=0.32, grime=0.20, seed=seed + 2)
    mat_sign = mw.material("oak", tint=pal.sign_wood, coating="paint", coating_tint=pal.sign_wood, wear=0.24, grime=0.16, seed=seed + 3)
    mat_iron = mw.material("cast_iron", coating="blacking", coating_tint=pal.iron, wear=0.35, grime=0.18, seed=seed + 4)
    mat_brass = mw.material("brass", tint=pal.brass, wear=0.18, grime=0.10, seed=seed + 5)
    mat_awning = mw.material("canvas", tint=pal.awning_red, wear=0.18, grime=0.12, seed=seed + 6)
    mat_apple_red = mw.material("glazed_ceramic", tint=pal.apple_red, wear=0.05, grime=0.04, seed=seed + 7)
    mat_apple_gold = mw.material("glazed_ceramic", tint=pal.apple_gold, wear=0.05, grime=0.04, seed=seed + 8)
    mat_apple_green = mw.material("glazed_ceramic", tint=pal.apple_green, wear=0.05, grime=0.04, seed=seed + 9)

    # ------------------------------------------------------------------
    # 1. Stall timber posts & base shoes (instanced prototypes)
    # ------------------------------------------------------------------
    stall_w = 2.28
    stall_d = 1.06
    post_w = 0.095
    front_h = 2.06
    back_h = 2.38
    counter_y = 0.84
    px = stall_w * 0.5 - post_w * 0.5
    pz = stall_d * 0.5 - post_w * 0.5

    front_post_proto = mw.box(post_w, front_h, post_w, bevel=0.008, material=mat_oak, name="front_post")
    back_post_proto = mw.box(post_w, back_h, post_w, bevel=0.008, material=mat_oak, name="back_post")
    shoe_proto = mw.box(post_w + 0.036, 0.06, post_w + 0.036, bevel=0.006, material=mat_oak, name="post_shoe").detail("fine")

    post_fl = front_post_proto.named("post_fl").place("bottom", at=mw.Point(-px, 0.0, pz))
    post_fr = front_post_proto.named("post_fr").place("bottom", at=mw.Point(px, 0.0, pz))
    post_bl = back_post_proto.named("post_bl").place("bottom", at=mw.Point(-px, 0.0, -pz))
    post_br = back_post_proto.named("post_br").place("bottom", at=mw.Point(px, 0.0, -pz))

    shoes = mw.group(
        "post_shoes",
        shoe_proto.named("shoe_fl").place("bottom", at=mw.Point(-px, 0.0, pz)),
        shoe_proto.named("shoe_fr").place("bottom", at=mw.Point(px, 0.0, pz)),
        shoe_proto.named("shoe_bl").place("bottom", at=mw.Point(-px, 0.0, -pz)),
        shoe_proto.named("shoe_br").place("bottom", at=mw.Point(px, 0.0, -pz)),
    )

    # ------------------------------------------------------------------
    # 2. Sloped roof frame: ridge beam, mid purlin, front eaves, 5 rafters, braces
    # ------------------------------------------------------------------
    beam_h = 0.085
    beam_d = 0.085
    beam_w = stall_w + 0.22

    ridge_beam = (
        mw.box(beam_w, beam_h, beam_d, bevel=0.007, material=mat_oak, name="ridge_beam")
        .place("bottom", at=mw.Point(0.0, back_h - 0.02, -pz))
    )
    eaves_beam = (
        mw.box(beam_w, beam_h, beam_d, bevel=0.007, material=mat_oak, name="eaves_beam")
        .place("bottom", at=mw.Point(0.0, front_h - 0.02, pz))
    )

    # Sloped rafters spanning from back ridge to front eaves with clean overhang
    # Turning +slope_deg about 'left' tilts the back (-Z) UP and front (+Z) DOWN.
    dy = back_h - front_h
    dz = 2.0 * pz
    slope_rad = math.atan2(dy, dz)
    slope_deg = math.degrees(slope_rad)
    rafter_len = math.hypot(dy, dz) + 0.12
    mid_y = (back_h + front_h) * 0.5 + beam_h * 0.52
    mid_z = 0.0

    rafter_proto = (
        mw.box(0.064, 0.064, rafter_len, bevel=0.006, material=mat_oak, name="rafter")
        .turn(slope_deg, about="left")
        .collide("none")
    )
    rafter_xs = [-px, -px * 0.5, 0.0, px * 0.5, px]
    rafters = mw.group(
        "rafters",
        *[
            rafter_proto.named(f"rafter_{i + 1}").place("center", at=mw.Point(rx, mid_y, mid_z))
            for i, rx in enumerate(rafter_xs)
        ],
    )

    # Horizontal purlins seated flush atop the sloped rafters to carry the canvas awning smoothly
    def _rafter_top_y(z_pos: float) -> float:
        return mid_y + 0.036 - (z_pos - mid_z) * math.tan(slope_rad)

    purlin_proto = (
        mw.box(beam_w, 0.044, 0.056, bevel=0.005, material=mat_oak, name="purlin")
        .turn(slope_deg, about="left")
        .collide("none")
    )
    z_back_p = -pz
    z_mid_p = 0.0
    z_front_p = pz
    back_purlin = purlin_proto.named("back_purlin").place("center", at=mw.Point(0.0, _rafter_top_y(z_back_p), z_back_p))
    mid_purlin = purlin_proto.named("mid_purlin").place("center", at=mw.Point(0.0, _rafter_top_y(z_mid_p), z_mid_p))
    front_purlin = purlin_proto.named("front_purlin").place("center", at=mw.Point(0.0, _rafter_top_y(z_front_p), z_front_p))

    # Front diagonal knee braces under the eaves beam (placed clearly below the awning valance)
    brace_proto = mw.box(0.055, 0.42, 0.055, bevel=0.005, material=mat_oak, name="brace").detail("fine")
    brace_fl = (
        brace_proto.named("brace_fl")
        .turn(-45.0, about="front")
        .place("center", at=mw.Point(-px + 0.16, front_h - 0.16, pz))
    )
    brace_fr = (
        brace_proto.named("brace_fr")
        .turn(45.0, about="front")
        .place("center", at=mw.Point(px - 0.16, front_h - 0.16, pz))
    )

    # Decorative brass end finials on front eaves beam
    finial_proto = (
        mw.box(0.068, 0.068, 0.068, bevel=0.008, material=mat_brass, name="finial")
        .detail("fine")
    )
    finial_l = (
        finial_proto.named("finial_l")
        .place("right", at=eaves_beam.at("left").move(right=0.006))
    )
    finial_r = (
        finial_proto.named("finial_r")
        .place("left", at=eaves_beam.at("right").move(left=0.006))
    )

    frame_group = mw.group(
        "stall_frame",
        post_fl,
        post_fr,
        post_bl,
        post_br,
        shoes,
        ridge_beam,
        eaves_beam,
        rafters,
        back_purlin,
        mid_purlin,
        front_purlin,
        brace_fl,
        brace_fr,
        finial_l,
        finial_r,
    )

    # ------------------------------------------------------------------
    # 3. Planked counter, front/side aprons, cross-bearers, and lower shelf
    # ------------------------------------------------------------------
    apron_h = counter_y - 0.04
    apron_y = 0.04
    apron_board_h = apron_h / 4.0 - 0.004
    front_board_proto = mw.box(stall_w - post_w * 0.4, apron_board_h, 0.032, bevel=0.004, material=mat_pine, name="front_board")
    front_apron_boards = [
        front_board_proto.named(f"front_board_{i + 1}").place(
            "bottom", at=mw.Point(0.0, apron_y + i * (apron_h / 4.0), pz - 0.01)
        )
        for i in range(4)
    ]

    side_board_proto = mw.box(0.032, apron_board_h, stall_d - post_w * 0.4, bevel=0.004, material=mat_pine, name="side_board")
    side_apron_boards = []
    for side_tag, sx in [("l", -px + 0.01), ("r", px - 0.01)]:
        for i in range(4):
            side_apron_boards.append(
                side_board_proto.named(f"side_{side_tag}_board_{i + 1}").place(
                    "bottom", at=mw.Point(sx, apron_y + i * (apron_h / 4.0), 0.0)
                )
            )

    # Cross-bearers under the countertop joining posts, aprons, and all 5 counter planks solidly
    bearer_proto = mw.box(0.065, 0.070, stall_d - 0.02, bevel=0.004, material=mat_oak, name="counter_bearer")
    bearers = [
        bearer_proto.named("bearer_left").place("top", at=mw.Point(-px + 0.06, counter_y + 0.003, 0.0)),
        bearer_proto.named("bearer_mid").place("top", at=mw.Point(0.0, counter_y + 0.003, 0.0)),
        bearer_proto.named("bearer_right").place("top", at=mw.Point(px - 0.06, counter_y + 0.003, 0.0)),
    ]

    back_rail = (
        mw.box(stall_w - post_w * 0.4, 0.09, 0.045, bevel=0.005, material=mat_oak, name="back_rail")
        .place("bottom", at=mw.Point(0.0, 0.24, -pz))
    )

    shelf = (
        mw.box(stall_w - post_w * 0.8, 0.036, stall_d - post_w * 0.9, bevel=0.004, material=mat_oak, name="lower_shelf")
        .place("bottom", at=mw.Point(0.0, 0.24, 0.0))
    )

    # Countertop: 5 bevelled planks running left-to-right with front customer lip
    top_t = 0.046
    top_w = stall_w + 0.08
    top_d = stall_d + 0.10
    plank_n = 5
    plank_d = (top_d - 0.006 * (plank_n - 1)) / plank_n
    top_plank_proto = mw.box(top_w, top_t, plank_d, bevel=0.005, material=mat_pine, name="counter_plank")
    counter_planks = []
    z_start = -top_d * 0.5 + plank_d * 0.5 + 0.03
    for i in range(plank_n):
        pz_i = z_start + i * (plank_d + 0.006)
        counter_planks.append(
            top_plank_proto.named(f"counter_plank_{i + 1}").place(
                "bottom", at=mw.Point(0.0, counter_y, pz_i)
            )
        )

    counter_top_y = counter_y + top_t

    counter_group = mw.group(
        "counter",
        *front_apron_boards,
        *side_apron_boards,
        *bearers,
        back_rail,
        shelf,
        *counter_planks,
    )

    # ------------------------------------------------------------------
    # 4. Cloth awning with `wind` morph target + looping `breeze` clip
    # ------------------------------------------------------------------
    # Place top edge cleanly above the back purlin so the canvas rests smoothly on all 3 purlins
    # with the scalloped front valance hanging freely past the front purlin.
    awning_w = beam_w + 0.04
    awning_len = rafter_len + 0.24
    roof_normal_y = math.cos(slope_rad)
    roof_normal_z = math.sin(slope_rad)
    awning_z_center = z_back_p + (awning_len * 0.5) * math.cos(slope_rad)
    awning_y_center = _rafter_top_y(awning_z_center) + 0.055 / roof_normal_y
    awning_center = mw.Point(
        0.0,
        awning_y_center + 0.018 * roof_normal_y,
        awning_z_center + 0.018 * roof_normal_z,
    )
    awning_pre = (
        mw.cloth(
            width=awning_w,
            height=awning_len,
            thickness=0.008,
            density=0.085,
            material=mat_awning,
            seed=seed,
            name="awning",
        )
        .cut_edge("bottom", shape="scallop", count=7, depth=0.065)
        .turn(90.0 - slope_deg, about="right")
        .place("center", at=awning_center)
        .pin("top")
        .drape_over(back_purlin, mid_purlin, front_purlin, ridge_beam, eaves_beam, rafters)
    )
    awning_calm = awning_pre.settle(gravity=1.0, stiffness="canvas", wind=(0.0, 0.0, 0.0), steps=520)
    awning_gust = awning_pre.settle(gravity=1.0, stiffness="canvas", wind=(0.45, 2.6, 3.2), steps=520)
    awning = awning_calm.morph("wind", awning_gust).collide("convex")

    breeze_clip = mw.clip(
        "breeze",
        2.0,
        morphs={"wind": [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]},
    )

    # ------------------------------------------------------------------
    # 5. Hanging wooden shop sign on right upper post
    # ------------------------------------------------------------------
    bracket_y = 1.78
    bracket_arm = (
        mw.box(0.54, 0.032, 0.032, bevel=0.004, material=mat_iron, name="sign_arm")
        .place("center", at=mw.Point(px + 0.26, bracket_y, pz))
    )
    bracket_strut = (
        mw.box(0.026, 0.28, 0.026, bevel=0.003, material=mat_iron, name="sign_strut")
        .turn(-45.0, about="front")
        .place("center", at=mw.Point(px + 0.12, bracket_y - 0.10, pz))
        .detail("fine")
    )
    ring_proto = (
        mw.box(0.024, 0.072, 0.024, bevel=0.004, material=mat_iron, name="sign_ring")
        .detail("fine")
    )
    sign_cx = px + 0.30
    ring_l = ring_proto.named("sign_ring_l").place("top", at=mw.Point(sign_cx - 0.12, bracket_y + 0.004, pz))
    ring_r = ring_proto.named("sign_ring_r").place("top", at=mw.Point(sign_cx + 0.12, bracket_y + 0.004, pz))
    sign_board = (
        mw.box(0.42, 0.24, 0.030, bevel=0.006, material=mat_sign, name="sign_board")
        .place("top", at=mw.Point(sign_cx, bracket_y - 0.062, pz))
    )
    sign_trim = (
        mw.box(0.36, 0.18, 0.036, bevel=0.004, material=mat_pine, name="sign_inset")
        .place("center", at=sign_board.at("center"))
        .detail("fine")
    )
    sign_group = mw.group(
        "hanging_sign",
        bracket_arm,
        bracket_strut,
        ring_l,
        ring_r,
        sign_board,
        sign_trim,
    )

    # ------------------------------------------------------------------
    # 6. Instanced produce crates filled with instanced apples on counter
    # ------------------------------------------------------------------
    cw, ch, cd = 0.44, 0.20, 0.32
    slat_t = 0.014
    c_post_w = 0.028

    crate_bottom_proto = mw.box(cw - 2 * slat_t, 0.016, cd - 2 * slat_t, bevel=0.003, material=mat_crate, name="crate_bottom")
    crate_tray_proto = mw.box(cw - 2 * slat_t - 0.002, 0.016, cd - 2 * slat_t - 0.002, bevel=0.002, material=mat_crate, name="crate_tray")
    crate_long_proto = mw.box(cw, 0.048, slat_t, bevel=0.002, material=mat_crate, name="crate_long_slat")
    crate_short_proto = mw.box(slat_t, 0.048, cd - 2 * slat_t, bevel=0.002, material=mat_crate, name="crate_short_slat")
    crate_corner_proto = mw.box(c_post_w, ch - 0.014, c_post_w, bevel=0.002, material=mat_crate, name="crate_post").detail("fine")

    apple_profile = [
        (0.029, 0.000),
        (0.038, 0.020),
        (0.039, 0.044),
        (0.028, 0.072),
    ]
    apple_red = (
        mw.lathe(apple_profile, sides=8, material=mat_apple_red, name="apple_red")
        .smooth(50.0)
        .detail("fine")
        .collide("none")
    )
    apple_gold = (
        mw.lathe(apple_profile, sides=8, material=mat_apple_gold, name="apple_gold")
        .smooth(50.0)
        .detail("fine")
        .collide("none")
    )
    apple_green = (
        mw.lathe(apple_profile, sides=8, material=mat_apple_green, name="apple_green")
        .smooth(50.0)
        .detail("fine")
        .collide("none")
    )

    crates = mw.group(
        "produce_crates",
        _make_crate_parts(
            -0.68,
            counter_top_y,
            0.06,
            rng.uniform(-6.0, 6.0),
            bottom_proto=crate_bottom_proto,
            tray_proto=crate_tray_proto,
            long_slat_proto=crate_long_proto,
            short_slat_proto=crate_short_proto,
            corner_proto=crate_corner_proto,
            apple_protos=[apple_red, apple_red, apple_gold],
            crate_idx=1,
            rng=rng,
        ),
        _make_crate_parts(
            -0.02,
            counter_top_y,
            0.08,
            rng.uniform(-5.0, 5.0),
            bottom_proto=crate_bottom_proto,
            tray_proto=crate_tray_proto,
            long_slat_proto=crate_long_proto,
            short_slat_proto=crate_short_proto,
            corner_proto=crate_corner_proto,
            apple_protos=[apple_gold, apple_red, apple_green],
            crate_idx=2,
            rng=rng,
        ),
        _make_crate_parts(
            0.64,
            counter_top_y,
            0.04,
            rng.uniform(-6.0, 6.0),
            bottom_proto=crate_bottom_proto,
            tray_proto=crate_tray_proto,
            long_slat_proto=crate_long_proto,
            short_slat_proto=crate_short_proto,
            corner_proto=crate_corner_proto,
            apple_protos=[apple_green, apple_green, apple_gold],
            crate_idx=3,
            rng=rng,
        ),
    )

    return mw.asset(
        "market_stall",
        frame_group,
        counter_group,
        awning,
        sign_group,
        crates,
        budget=14000,
        palette=pal,
        style="neutral",
        clips=[breeze_clip],
        collision="auto",
        lod=[1.0, 0.5, 0.25, 0.1],
        lightmap_uv=True,
    )
