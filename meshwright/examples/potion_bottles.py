"""Three glass potion bottles of different shapes with coloured liquids at different levels, corks, and a paper label."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "tray_oak": "#a6825a",
            "bottle_tint": "#d6ebe0",
            "frosted_tint": "#e6eeea",
            "ruby_potion": "#b82432",
            "emerald_potion": "#1e9b5c",
            "amber_potion": "#d68a1c",
            "cork_tan": "#b5895a",
            "parchment": "#ded3bc",
            "wax_seal": "#8e2824",
        }
    )

    mat_tray = mw.material("oak", tint=pal.tray_oak, wear=0.22, grime=0.14, seed=seed)
    mat_clear_glass = mw.material("glass", clarity=0.92, seed=seed)
    mat_green_glass = mw.material("glass", tint=pal.bottle_tint, clarity=0.90, seed=seed + 1)
    mat_frosted_glass = mw.material("frosted_glass", tint=pal.frosted_tint, clarity=0.72, seed=seed + 2)
    mat_ruby = mw.material("liquid", tint=pal.ruby_potion, clarity=0.72, seed=seed)
    mat_emerald = mw.material("liquid", tint=pal.emerald_potion, clarity=0.80, seed=seed + 1)
    mat_amber = mw.material("liquid", tint=pal.amber_potion, clarity=0.86, seed=seed + 2)
    mat_cork = mw.material("bark", tint=pal.cork_tan, wear=0.18, grime=0.10, seed=seed)
    mat_paper = mw.material("linen", tint=pal.parchment, wear=0.12, grime=0.08, seed=seed)
    mat_wax = mw.material("glazed_ceramic", tint=pal.wax_seal, wear=0.10, seed=seed)

    # Low oak apothecary tray grounded at y = 0 so all three bottles rest in one contact cluster
    # and showcase coloured tinted shadows across the timber surface.
    tray_w, tray_h, tray_d = 0.38, 0.016, 0.16
    tray = mw.box(tray_w, tray_h, tray_d, material=mat_tray, bevel=0.003, name="tray").place(
        "bottom", at=mw.ORIGIN
    )
    tray_top = tray.at("top").y

    # --- 1. Left bottle: tall round-shouldered clear glass apothecary bottle with ruby liquid & paper label ---
    x_left = 0.115
    z_left = rng.jitter(0.0, 0.006)
    wall_1 = 0.0045
    bottle_1_body = (
        mw.lathe(
            [
                (0.036, 0.0),
                (0.039, 0.010),
                (0.039, 0.044),
                (0.039, 0.078),
                (0.039, 0.108),
                (0.037, 0.122),
                (0.032, 0.135),
                (0.025, 0.146),
            ],
            sides=24,
            wall=wall_1,
            material=mat_clear_glass,
            name="ruby_bottle",
        )
        .smooth()
        .place("bottom", at=mw.Point(x_left, tray_top, z_left))
    )
    bottle_1_neck = (
        mw.lathe(
            [
                (0.025, 0.0),
                (0.019, 0.008),
                (0.018, 0.036),
                (0.023, 0.042),
                (0.022, 0.048),
            ],
            sides=24,
            wall=0.004,
            material=mat_clear_glass,
            name="ruby_bottle_neck",
        )
        .smooth()
        .place("bottom", at=bottle_1_body.at("top").move(down=0.002))
    )

    # Ruby liquid filled high (~74% of body) seated cleanly on the inner glass floor
    ruby_liquid = (
        mw.lathe(
            [
                (0.0305, 0.0),
                (0.0325, 0.008),
                (0.0325, 0.048),
                (0.0325, 0.088),
                (0.0315, 0.094),
            ],
            sides=24,
            material=mat_ruby,
            name="ruby_liquid",
        )
        .smooth()
        .place("bottom", at=mw.Point(x_left, tray_top + wall_1, z_left))
    )

    # Tapered cork stopper plugged deep into the bottle neck
    cork_1 = (
        mw.lathe(
            [
                (0.013, 0.0),
                (0.0145, 0.036),
                (0.0165, 0.056),
                (0.0155, 0.060),
            ],
            sides=18,
            material=mat_cork,
            name="ruby_cork",
        )
        .smooth()
        .place("bottom", at=bottle_1_neck.at("bottom").move(up=0.006))
    )

    # Wrapped parchment paper label band around the bottle body + wax stamp on front
    paper_label = (
        bottle_1_body.band(0.036, 0.084, thickness=0.0014, material=mat_paper, name="paper_label")
        .smooth()
    )
    wax_stamp = (
        mw.cylinder(0.008, 0.004, sides=14, material=mat_wax, name="label_seal")
        .smooth()
        .turn(90, about="left")
        .place("back", at=paper_label.at("front").move(back=0.001))
    )

    group_1 = mw.group(
        "tall_bottle", bottle_1_body, bottle_1_neck, ruby_liquid, cork_1, paper_label, wax_stamp
    )

    # --- 2. Center bottle: bulbous round-bellied green-tinted flask with emerald liquid ---
    x_mid = -0.005
    z_mid = rng.jitter(0.006, 0.005)
    wall_2 = 0.0045
    bottle_2_body = (
        mw.lathe(
            [
                (0.036, 0.0),
                (0.048, 0.016),
                (0.055, 0.038),
                (0.056, 0.058),
                (0.051, 0.080),
                (0.041, 0.098),
                (0.031, 0.110),
            ],
            sides=24,
            wall=wall_2,
            material=mat_green_glass,
            name="emerald_flask",
        )
        .smooth()
        .place("bottom", at=mw.Point(x_mid, tray_top, z_mid))
    )
    bottle_2_neck = (
        mw.lathe(
            [
                (0.031, 0.0),
                (0.021, 0.012),
                (0.019, 0.038),
                (0.025, 0.044),
                (0.024, 0.050),
            ],
            sides=24,
            wall=0.004,
            material=mat_green_glass,
            name="emerald_flask_neck",
        )
        .smooth()
        .place("bottom", at=bottle_2_body.at("top").move(down=0.002))
    )

    # Emerald liquid filled to mid-belly (~55% level)
    emerald_liquid = (
        mw.lathe(
            [
                (0.031, 0.0),
                (0.043, 0.014),
                (0.0495, 0.036),
                (0.0505, 0.052),
                (0.0485, 0.062),
            ],
            sides=24,
            material=mat_emerald,
            name="emerald_liquid",
        )
        .smooth()
        .place("bottom", at=mw.Point(x_mid, tray_top + wall_2, z_mid))
    )

    # Rounded mushroom cork stopper
    cork_2 = (
        mw.lathe(
            [
                (0.014, 0.0),
                (0.0155, 0.034),
                (0.0215, 0.042),
                (0.0225, 0.050),
                (0.017, 0.056),
            ],
            sides=18,
            material=mat_cork,
            name="emerald_cork",
        )
        .smooth()
        .place("bottom", at=bottle_2_neck.at("bottom").move(up=0.008))
    )

    group_2 = mw.group("round_flask", bottle_2_body, bottle_2_neck, emerald_liquid, cork_2)

    # --- 3. Right bottle: faceted octagonal frosted-glass vial with low amber liquid ---
    x_right = -0.122
    z_right = rng.jitter(-0.004, 0.005)
    wall_3 = 0.004
    bottle_3_body = (
        mw.lathe(
            [
                (0.036, 0.0),
                (0.035, 0.038),
                (0.034, 0.074),
                (0.028, 0.092),
                (0.023, 0.100),
            ],
            sides=8,
            wall=wall_3,
            material=mat_frosted_glass,
            name="amber_vial",
        )
        .place("bottom", at=mw.Point(x_right, tray_top, z_right))
    )
    bottle_3_neck = (
        mw.lathe(
            [
                (0.023, 0.0),
                (0.018, 0.008),
                (0.018, 0.028),
                (0.022, 0.034),
            ],
            sides=8,
            wall=0.0038,
            material=mat_frosted_glass,
            name="amber_vial_neck",
        )
        .place("bottom", at=bottle_3_body.at("top").move(down=0.002))
    )

    # Amber liquid filled low (~36% level)
    amber_liquid = (
        mw.lathe(
            [
                (0.0305, 0.0),
                (0.0295, 0.035),
            ],
            sides=8,
            material=mat_amber,
            name="amber_liquid",
        )
        .place("bottom", at=mw.Point(x_right, tray_top + wall_3, z_right))
    )

    # Tall tapered cork seated into neck
    cork_3 = (
        mw.lathe(
            [
                (0.013, 0.0),
                (0.0145, 0.028),
                (0.0165, 0.048),
                (0.015, 0.052),
            ],
            sides=16,
            material=mat_cork,
            name="amber_cork",
        )
        .smooth()
        .place("bottom", at=bottle_3_neck.at("bottom").move(up=0.004))
    )

    group_3 = mw.group("frosted_vial", bottle_3_body, bottle_3_neck, amber_liquid, cork_3)

    return mw.asset(
        "potion_bottles",
        tray,
        group_1,
        group_2,
        group_3,
        palette=pal,
        budget=5500,
        detail="medium",
        style="realistic",
    )
