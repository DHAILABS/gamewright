"""Round oak table with a draped linen tablecloth and folded napkin (realistic style)."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "oak_warm": "#8a5f38",
            "oak_dark": "#5f3e22",
            "linen_ivory": "#dbd3c4",
            "linen_sage": "#6d7d66",
            "brass_ring": "#c9a44c",
        }
    )

    oak_mat = mw.material("oak", tint=pal.oak_warm, coating="varnish", wear=0.20, grime=0.14, seed=seed)
    oak_foot_mat = mw.material("oak", tint=pal.oak_dark, coating="varnish", wear=0.25, grime=0.26, seed=seed + 1)
    cloth_mat = mw.material("linen", tint=pal.linen_ivory, wear=0.08, grime=0.10, seed=seed + 2)
    napkin_mat = mw.material("linen", tint=pal.linen_sage, wear=0.06, grime=0.05, seed=seed + 3)
    brass_mat = mw.material("brass", tint=pal.brass_ring, wear=0.15, grime=0.08, seed=seed + 4)

    top_r = 0.50
    top_t = 0.036

    # Turned central pedestal column (split base/shaft/collar for crisp, low-stretch UVs)
    pedestal_base = (
        mw.lathe(
            [(0.115, 0.00), (0.115, 0.09), (0.092, 0.16)],
            sides=18,
            material=oak_foot_mat,
            name="pedestal_base",
        )
        .smooth(crease=45)
        .place("bottom", at=mw.ORIGIN)
    )
    pedestal_shaft = (
        mw.lathe(
            [
                (0.090, 0.00),
                (0.072, 0.14),
                (0.088, 0.28),
                (0.070, 0.42),
                (0.095, 0.544),
            ],
            sides=18,
            material=oak_mat,
            name="pedestal_shaft",
        )
        .smooth(crease=45)
        .place("bottom", at=pedestal_base.at("top"))
    )

    foot_path = mw.path(
        (0.06, 0.10, 0.0),
        (0.20, 0.075, 0.0),
        (0.32, 0.025, 0.0),
        (0.35, 0.022, 0.0),
        smooth=True,
    )
    foot_one = (
        mw.sweep(mw.rect(0.044, 0.044, round=0.008), foot_path, material=oak_foot_mat, name="foot")
        .smooth(crease=45)
        .place("bottom", at=mw.Point(0.20, 0.0, 0.0))
    )
    feet = foot_one.around(4, about="up", at=mw.ORIGIN, start=45.0, name="feet")

    # Round oak tabletop with softly bevelled edge
    tabletop = (
        mw.lathe(
            [
                (top_r - 0.012, 0.0),
                (top_r, 0.009),
                (top_r, top_t - 0.009),
                (top_r - 0.012, top_t),
            ],
            sides=24,
            material=oak_mat,
            name="tabletop",
        )
        .smooth(crease=45)
        .place("bottom", at=pedestal_shaft.at("top"))
    )

    # Square linen tablecloth draped over the round tabletop by deterministic relaxation
    # (square cloth over round oak top lets the varnished oak rim peek between the 4 draped corners)
    cloth_turn = rng.uniform(-12.0, 12.0)
    tablecloth = (
        mw.cloth(
            width=1.12,
            height=1.12,
            thickness=0.005,
            density=0.056,
            material=cloth_mat,
            seed=seed,
            name="cloth_drape",
        )
        .turn(90.0, about="left")
        .turn(cloth_turn, about="up")
        .place("bottom", at=tabletop.at("top").move(up=0.005))
        .drape_over(tabletop, pedestal_shaft)
        .settle(gravity=1.0, stiffness="linen")
    )

    # Folded sage linen napkin resting cleanly on top of the settled tablecloth with a brass ring
    cloth_surface_y = tabletop.at("top").y + 0.0115
    napkin_x = rng.uniform(0.10, 0.15)
    napkin_z = rng.uniform(0.09, 0.14)
    napkin_rot = rng.uniform(-22.0, -8.0)

    napkin_lower = (
        mw.box(0.20, 0.010, 0.115, bevel=0.003, material=napkin_mat, name="napkin_lower")
        .place("bottom", at=mw.Point(napkin_x, cloth_surface_y, napkin_z))
        .turn(napkin_rot, about="up")
    )
    napkin_upper = (
        mw.box(0.194, 0.009, 0.110, bevel=0.003, material=napkin_mat, name="napkin_upper")
        .place("bottom", at=napkin_lower.at("top").move(down=0.001))
        .turn(napkin_rot, about="up")
    )
    napkin_ring = (
        mw.lathe(
            [
                (0.020, 0.0),
                (0.022, 0.006),
                (0.022, 0.024),
                (0.020, 0.030),
            ],
            sides=16,
            wall=0.004,
            material=brass_mat,
            name="napkin_ring",
        )
        .smooth(crease=45)
        .turn(90.0, about="front")
        .turn(napkin_rot, about="up")
        .place("bottom", at=napkin_lower.at("bottom").move(down=0.001))
    )

    table_group = mw.group("table", pedestal_base, pedestal_shaft, feet, tabletop)
    napkin_group = mw.group("napkin", napkin_lower, napkin_upper, napkin_ring)

    return mw.asset(
        "tablecloth",
        table_group,
        tablecloth,
        napkin_group,
        budget=6000,
        palette=pal,
        style="realistic",
    )
