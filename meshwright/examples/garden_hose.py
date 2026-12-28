"""Garden hose draped on a wall hook with a flat coiled hose beside it (flat style)."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "flagstone": "#8b8c87",
            "wood_post": "#765436",
            "wood_board": "#8c6642",
            "iron_hook": "#34383d",
            "hose_green": "#3d7a4a",
            "brass": "#c8a244",
        }
    )

    # Grounded flagstone pad + timber garden mounting post and backing panel
    pad = (
        mw.box(1.18, 0.05, 0.72, bevel=0.008, color=pal.flagstone, name="flagstone_pad")
        .place("bottom", at=mw.ORIGIN)
    )
    pad_top_y = pad.at("top").y

    post_x = -0.30
    post_z = -0.18
    post = (
        mw.box(0.12, 1.24, 0.12, bevel=0.008, color=pal.wood_post, name="wall_post")
        .place("bottom", at=mw.Point(post_x, pad_top_y, post_z))
    )
    board = (
        mw.box(0.42, 0.56, 0.032, bevel=0.005, color=pal.wood_board, name="mount_board")
        .place("back", at=mw.Point(post_x, 0.88, post.at("front").z))
    )

    # Curved metal wall hose-hanger hook mounted on the backing board
    hook_y = 0.96
    hook_z = board.at("front").z
    hook_plate = (
        mw.box(0.08, 0.16, 0.012, bevel=0.002, color=pal.iron_hook, name="hook_plate")
        .place("back", at=mw.Point(post_x, hook_y, hook_z))
    )
    hook_arm_path = mw.path(
        (post_x, hook_y - 0.02, hook_plate.at("front").z - 0.002),
        (post_x, hook_y - 0.015, hook_plate.at("front").z + 0.085),
        (post_x, hook_y + 0.035, hook_plate.at("front").z + 0.118),
        smooth=True,
    )
    hook_arm = (
        mw.tube(hook_arm_path, 0.014, sides=10, color=pal.iron_hook, name="hook_arm")
        .smooth(crease=45)
    )
    hook_saddle = (
        mw.cylinder(0.038, 0.095, sides=12, color=pal.iron_hook, name="hook_saddle")
        .smooth(crease=45)
        .turn(90.0, about="left")
        .place("center", at=mw.Point(post_x, hook_y + 0.008, hook_plate.at("front").z + 0.052))
    )
    wall_hook = mw.group("wall_hook", hook_plate, hook_arm, hook_saddle)

    # Coiled garden hose loops hung over the wall hook saddle, sagging into open overlapping loops
    hose_r = 0.012
    loop_r = 0.18 + rng.uniform(-0.008, 0.008)
    hang_coil_path = mw.path.coil(
        turns=3.25,
        radius=loop_r,
        hung_on=hook_saddle,
        about="front",
        rope_radius=hose_r,
        seed=seed + 1,
    )
    hanging_hose = mw.rope(
        hang_coil_path,
        radius=hose_r,
        twist=0,
        settle=True,
        slack=0.06,
        over=[hook_saddle, hook_arm, board, pad],
        pin_ends=(False, False),
        sides=8,
        color=pal.hose_green,
        seed=seed + 1,
        name="hanging_hose",
    )

    # Brass nozzle fitted directly onto the exact settled end of the hanging hose
    nozzle = (
        mw.lathe(
            [(0.015, 0.0), (0.016, 0.024), (0.010, 0.055), (0.007, 0.075)],
            sides=10,
            color=pal.brass,
            name="hose_nozzle",
        )
        .turn(180.0, about="front")
        .place("top", at=hanging_hose.at("end").move(up=0.014))
    )

    # Flat coil of garden hose lying neatly on the flagstone pad beside the wall post
    coil_cx = 0.28 + rng.uniform(-0.02, 0.02)
    coil_cz = 0.06 + rng.uniform(-0.02, 0.02)
    coil_r = 0.22
    coil_path = mw.path.coil(
        turns=4.5,
        radius=coil_r,
        rise=0.0,
        lying_on=pad,
        center=(coil_cx, coil_cz),
        seed=seed + 2,
    )
    hose_coil = mw.rope(
        coil_path,
        radius=hose_r,
        twist=0,
        sides=8,
        color=pal.hose_green,
        seed=seed + 2,
        name="hose_coil",
    )

    # Brass coupling collar on the outer tail of the ground coil
    coupling = (
        mw.cylinder(0.015, 0.028, sides=10, color=pal.brass, name="coil_coupling")
        .turn(90.0, about="left")
        .place("center", at=mw.Point(coil_cx + coil_r, pad_top_y + hose_r, coil_cz))
    )

    wall_group = mw.group("wall_mount", pad, post, board, wall_hook)
    return mw.asset(
        "garden_hose",
        wall_group,
        hanging_hose,
        nozzle,
        hose_coil,
        coupling,
        budget=5000,
        palette=pal,
        style="flat",
    )
