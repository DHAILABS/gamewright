"""Plastic toy robot (slice 32): glossy and matte shells, rubber feet, chrome joints, a translucent
visor lit from inside, a painted chest stripe and paint worn off the edges, all from named bases,
one parametric base and layers. Build it in any style: realistic, painted, toon, flat."""

import math

import meshwright as mw


def ball(radius: float, material: mw.Material, name: str) -> mw.Part:
    """A turned ball (a lathe of a half circle)."""
    pts = [
        (max(radius * math.sin(math.pi * i / 10), 0.0005), radius - radius * math.cos(math.pi * i / 10))
        for i in range(11)
    ]
    return mw.lathe(pts, sides=16, material=material, name=name).smooth()


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "shell_red": "#c8352c",
            "shell_cream": "#ece4d4",
            "limb_grey": "#7d838c",
            "rubber": "#26282b",
            "visor": "#5ad2ff",
            "stripe": "#f2c230",
        }
    )

    # Paint worn off the edges shows the grey plastic underneath; a yellow stripe painted round the
    # chest runs along u (UVs are metres; on side faces v is minus the height, so the stripe from
    # v = -0.185 to -0.163 sits 0.163 to 0.185 m above the ground).
    bare = mw.material("plastic_matte", tint=pal.limb_grey, seed=seed)
    stripe = mw.material("plastic_glossy", tint=pal.stripe, seed=seed)
    worn_edges = (mw.mask.edges(0.004) * mw.mask.noise(0.02, kind="cloud", seed=seed)).threshold(0.5)
    torso_mat = mw.layers(
        mw.material("plastic_glossy", tint=pal.shell_red, seed=seed),
        [
            mw.layer(stripe, mask=mw.mask.stripes("u", width=0.022, offset=-0.185)),
            mw.layer(bare, mask=worn_edges),
        ],
    )
    head_mat = mw.layers(
        mw.material("plastic_matte", tint=pal.shell_cream, seed=seed),
        [mw.layer(bare, mask=worn_edges * 0.8)],
    )
    limb_mat = mw.material("plastic_matte", tint=pal.limb_grey, seed=seed)
    chrome = mw.material("chrome", seed=seed)
    feet_mat = mw.material("rubber_worn", tint=pal.rubber, seed=seed)
    # The visor: a parametric translucent plastic, tinted, lit from inside by a glow.
    visor_base = mw.base(
        pal.visor, roughness=0.25, transmission=0.6, thickness=0.004, subsurface=0.3, name="visor_plastic"
    )
    visor_mat = mw.material(visor_base, glow=pal.visor, glow_strength=1.6, seed=seed)

    feet = []
    legs = []
    for side, x in (("left", 0.045), ("right", -0.045)):
        feet.append(
            mw.box(0.07, 0.03, 0.10, bevel=0.008, material=feet_mat, name=f"foot_{side}").place(
                "bottom", at=mw.Point(x, 0.0, 0.01)
            )
        )
        legs.append(
            mw.cylinder(0.02, 0.075, sides=16, material=limb_mat, name=f"leg_{side}").place(
                "bottom", at=mw.Point(x, 0.028, 0.0)
            )
        )
    hips = mw.cylinder(0.018, 0.13, sides=16, material=chrome, name="hips").turn(90, about="front").place(
        "center", at=mw.Point(0.0, 0.108, 0.0)
    )
    torso = mw.box(0.15, 0.13, 0.10, bevel=0.012, material=torso_mat, name="torso").place(
        "bottom", at=mw.Point(0.0, 0.112, 0.0)
    )
    neck = ball(0.024, chrome, "neck").place("bottom", at=torso.at("top").move(down=0.010))
    head = mw.box(0.12, 0.09, 0.095, bevel=0.012, material=head_mat, name="head").place(
        "bottom", at=neck.at("top").move(down=0.012)
    )
    visor = mw.box(0.09, 0.03, 0.01, bevel=0.004, material=visor_mat, name="visor").place(
        "back", at=head.at("front").move(down=0.01, back=0.004)
    )
    arms = []
    for side, sgn in (("left", 1.0), ("right", -1.0)):
        sx = sgn * 0.091
        shoulder = ball(0.02, chrome, f"shoulder_{side}").place("center", at=mw.Point(sx, 0.215, 0.0))
        arm = mw.cylinder(0.016, 0.085, sides=16, material=limb_mat, name=f"arm_{side}").place(
            "top", at=mw.Point(sx, 0.212, 0.0)
        )
        hand = ball(0.019, chrome, f"hand_{side}").place("top", at=arm.at("bottom").move(up=0.004))
        arms.append(mw.group(f"arm_unit_{side}", shoulder, arm, hand))

    return mw.asset(
        "toy_robot",
        *feet,
        *legs,
        hips,
        torso,
        neck,
        head,
        visor,
        *arms,
        palette=pal,
        style="realistic",
    )
