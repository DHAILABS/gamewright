"""Wrought-iron street lamp: bevelled base, post, bent scroll bracket, hanging chain, riveted ring."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    sag = rng.jitter(0.14, 0.015)

    pal = mw.palette(
        {
            "iron_dark": "#262a30",
            "iron_mid": "#3a404a",
            "bronze": "#8c6d3f",
            "glass_warm": "#f0c869",
            "stone": "#72767c",
        }
    )

    # Bevelled stone plinth and stepped cast-iron base
    plinth = mw.box(
        0.46, 0.14, 0.46, color=pal.stone, bevel=0.022, round=True, name="plinth"
    ).place("bottom", at=mw.ORIGIN)

    base_block = mw.box(
        0.30, 0.24, 0.30, color=pal.iron_dark, taper=0.76, bevel=0.016, name="base_block"
    ).place("bottom", at=plinth.at("top").move(down=0.004))

    # Turned collar and main lamp post (smooth-shaded)
    collar_low = (
        mw.lathe(
            [(0.115, 0.0), (0.105, 0.04), (0.072, 0.10), (0.056, 0.14)],
            smooth=True,
            color=pal.iron_mid,
            name="collar_low",
        )
        .smooth()
        .place("bottom", at=base_block.at("top").move(down=0.004))
    )

    post = (
        mw.cylinder(0.048, 2.35, color=pal.iron_dark, name="post")
        .smooth()
        .place("bottom", at=collar_low.at("top").move(down=0.01))
    )

    # Riveted iron collar ring midway up the post
    ring_y = post.at("bottom").y + 0.55
    collar_ring_path = mw.ring((0.0, ring_y, 0.0), 0.056, about="up")
    collar_ring = mw.tube(
        collar_ring_path, 0.012, color=pal.iron_mid, name="collar_ring"
    ).smooth()

    rivet_path = mw.ring((0.0, ring_y, 0.0), 0.068, about="up")
    rivet = mw.box(0.012, 0.010, 0.010, color=pal.bronze, bevel=0.002, name="rivet")
    rivets = rivet.along(rivet_path, count=12, align=True, name="collar_rivets")

    # Top finial cap on the post
    finial = (
        mw.lathe(
            [(0.068, 0.0), (0.058, 0.03), (0.040, 0.09), (0.020, 0.16), (0.0, 0.20)],
            smooth=True,
            color=pal.bronze,
            name="finial",
        )
        .smooth()
        .place("bottom", at=post.at("top").move(down=0.005))
    )

    # Horizontal bracket arm bending gently up into a hook at the front (+Z)
    arm_y = post.at("top").y - 0.14
    bracket_arm = (
        mw.box(0.032, 0.036, 0.72, color=pal.iron_dark, bevel=0.004, name="bracket_arm")
        .place("back", at=mw.Point(0.0, arm_y, 0.02))
        .bend(28.0, along="front", toward="up")
    )

    # Scroll brace under the bracket arm (curved swept iron strap)
    scroll_path = mw.path(
        (0.0, arm_y - 0.42, 0.042),
        (0.0, arm_y - 0.36, 0.16),
        (0.0, arm_y - 0.18, 0.26),
        (0.0, arm_y - 0.04, 0.36),
        (0.0, arm_y + 0.02, 0.46),
    )
    scroll_brace = mw.sweep(
        mw.rect(0.022, 0.016, round=0.003),
        scroll_path,
        color=pal.iron_mid,
        name="scroll_brace",
    )

    # Hanging lantern suspended under the bracket arm tip
    tip_pt = bracket_arm.at("top_front").move(back=0.05, down=0.02)
    hanger_rod = mw.rod(
        tip_pt,
        tip_pt.move(down=0.14),
        0.009,
        sides=8,
        color=pal.iron_mid,
        name="hanger_rod",
    )

    lantern_hood = (
        mw.lathe(
            [(0.125, 0.0), (0.090, 0.055), (0.032, 0.105), (0.0, 0.125)],
            sides=6,
            color=pal.iron_dark,
            name="lantern_hood",
        )
        .place("top", at=hanger_rod.at("bottom").move(up=0.01))
    )
    lantern_glass = (
        mw.lathe(
            [(0.078, 0.0), (0.105, 0.22)],
            sides=6,
            color=pal.glass_warm,
            name="lantern_glass",
        )
        .place("top", at=lantern_hood.at("bottom").move(up=0.005))
    )
    lantern_base = (
        mw.lathe(
            [(0.0, 0.0), (0.042, 0.03), (0.088, 0.06)],
            sides=6,
            color=pal.iron_dark,
            name="lantern_base",
        )
        .place("top", at=lantern_glass.at("bottom").move(up=0.004))
    )
    lantern = mw.group("lantern", hanger_rod, lantern_hood, lantern_glass, lantern_base)

    # Decorative swag chain hanging from the post to the bracket tip using hang() + along()
    chain_start = mw.Point(0.0, arm_y - 0.10, 0.045)
    chain_end = tip_pt.move(down=0.025)
    chain_path = mw.hang(chain_start, chain_end, sag=sag)
    link = mw.box(0.012, 0.016, 0.042, color=pal.bronze, bevel=0.003, name="link")
    chain = link.along(chain_path, spacing=0.028, align=True, name="chain")

    return mw.asset(
        "street_lamp",
        mw.group("base", plinth, base_block, collar_low),
        post,
        collar_ring,
        rivets,
        finial,
        mw.group("bracket", bracket_arm, scroll_brace),
        chain,
        lantern,
        budget=6000,
        palette=pal,
        detail="medium",
    )
