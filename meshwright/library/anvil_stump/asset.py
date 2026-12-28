"""Blacksmith's anvil on a hooped log stump with a leaning hammer."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette("palette.json")

    # --- Stump & iron hoop ---
    # 8-sided thick log stump (~0.50 m across, 0.45 m tall) with subtle root flare
    stump_profile = [
        (0.275, 0.00),
        (0.252, 0.11),
        (0.242, 0.45),
    ]
    stump = mw.lathe(
        stump_profile,
        sides=8,
        color=[pal.log, pal.log_b],
        cap_color=pal.log_end,
        name="stump",
    ).place("bottom", at=mw.ORIGIN)

    # Iron hoop near the top rim of the stump to keep the log from splitting
    hoop = stump.band(
        0.365,
        0.425,
        thickness=0.012,
        color=pal.hoop,
        name="hoop",
    )

    # --- Blacksmith's anvil (working face at y = 0.70 m) ---
    # Total anvil height = 0.25 m sitting on stump top (y = 0.45 m)
    anvil_base = mw.box(
        0.28, 0.026, 0.20, color=pal.iron, name="anvil_base"
    ).place("bottom", at=stump.at("top"))

    anvil_plinth = mw.box(
        0.245, 0.039, 0.175, color=pal.iron, taper=(0.72, 0.68), name="anvil_plinth"
    ).place("bottom", at=anvil_base.at("top"))

    anvil_waist = mw.box(
        0.162, 0.075, 0.112, color=pal.iron, taper=(1.08, 1.08), name="anvil_waist"
    ).place("bottom", at=anvil_plinth.at("top"))

    anvil_body = mw.box(
        0.186, 0.085, 0.124, color=pal.iron, taper=(1.32, 1.19), name="anvil_body"
    ).place("bottom", at=anvil_waist.at("top"))

    # Undercut tapered heel projecting toward asset's left (+X), flat top flush with body
    anvil_heel = (
        mw.box(
            0.056,
            0.140,
            0.140,
            color=pal.iron,
            taper=(0.50, 0.90),
            name="anvil_heel",
        )
        .turn(-84.29, about="front")
        .place("top_right", at=anvil_body.at("top_left").move(right=0.022))
    )

    # Bright worked steel face spanning body and heel (top at y = 0.700 m)
    face_width = anvil_heel.at("left").x - anvil_body.at("right").x
    anvil_face = mw.box(
        face_width, 0.025, 0.148, color=pal.steel, name="anvil_face"
    ).place("bottom_right", at=anvil_body.at("top_right"))

    # Dropped step (table) on the horn side (-X)
    anvil_step = mw.box(
        0.072, 0.088, 0.122, color=pal.iron, name="anvil_step"
    ).place("top_left", at=anvil_body.at("top_right").move(left=0.024, up=0.005))

    # 8-sided conical horn projecting toward asset's right (-X)
    horn_profile = [
        (0.044, 0.00),
        (0.031, 0.085),
        (0.007, 0.200),
    ]
    anvil_horn = (
        mw.lathe(horn_profile, sides=8, color=pal.iron, name="anvil_horn")
        .turn(84, about="front")
        .place("top_left", at=anvil_step.at("top_right").move(left=0.020, down=0.002))
    )

    # Wrought-iron hold-down cleats pinning the anvil base to the stump top
    cleat_front = mw.box(
        0.045, 0.034, 0.032, color=pal.hoop, name="anvil_cleat_front"
    ).place("bottom_back", at=anvil_base.at("bottom_front").move(back=0.014))

    cleat_back = mw.box(
        0.045, 0.034, 0.032, color=pal.hoop, name="anvil_cleat_back"
    ).place("bottom_front", at=anvil_base.at("bottom_back").move(front=0.014))

    # Shift anvil slightly toward +X so horn and heel balance over the stump
    anvil = mw.group(
        "anvil",
        anvil_base,
        anvil_plinth,
        anvil_waist,
        anvil_body,
        anvil_heel,
        anvil_face,
        anvil_step,
        anvil_horn,
        cleat_front,
        cleat_back,
    ).move(left=0.03)

    # --- Blacksmith's cross-peen hammer leaning against the stump ---
    handle = mw.lathe(
        [(0.017, 0.0), (0.014, 0.36)],
        sides=8,
        color=pal.pole,
        name="hammer_handle",
    ).place("bottom", at=mw.ORIGIN)

    head = mw.box(
        0.088, 0.048, 0.048, color=pal.iron, name="hammer_head"
    ).place("center", at=handle.at("top").move(down=0.034))

    face = mw.box(
        0.018, 0.046, 0.046, color=pal.steel, name="hammer_face"
    ).place("left", at=head.at("right"))

    peen = (
        mw.box(
            0.048, 0.042, 0.048, color=pal.iron, taper=(0.22, 1.0), name="hammer_peen"
        )
        .turn(-90, about="front")
        .place("right", at=head.at("left"))
    )

    # Lean hammer squarely against the front bark face below the iron hoop
    # Stump front face at y=0.31 sits at z=0.246
    hammer = (
        mw.group("hammer", handle, head, face, peen)
        .turn(-25, about="left")
        .place("bottom_back", at=mw.Point(0.02, 0.0, 0.245))
    )

    stump_group = mw.group("stump_base", stump, hoop)
    return mw.asset(
        "anvil_stump",
        stump_group,
        anvil,
        hammer,
        budget=300,
        palette=pal,
    )
