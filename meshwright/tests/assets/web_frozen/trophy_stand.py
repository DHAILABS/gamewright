# Frozen copy of web/frontend/scripts/assets/trophy_stand.py at 1658272 (the web session's hosted test of slice 32's materials on v2026.12.06.10).
# Slice 32b's tests build this copy; never update it to follow web/.
"""Trophy stand: a gold cup on a marble plinth, with a velvet cushion, a pearl, and an old painted tin box.

Test asset for slice 32 (materials) through the hosted service: named bases (`gold`, `marble`,
`velvet`, `brushed_steel`, `rubber_worn`, `galvanised`), a parametric `mw.base` (a pearl with
iridescence and a clear coat) and `mw.layers` with masks (worn paint with rust on the edges, a
painted stripe, dust on top of the plinth).
"""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "marble": "#e8e4dc",
            "velvet": "#6b1730",
            "paint": "#1f5a4a",
            "stripe": "#e7d9a8",
            "pearl": "#f1ece4",
            "dust": "#9a9284",
            "rubber": "#26262a",
        }
    )

    # Plinth: marble with a thin layer of dust on what faces up.
    dust = mw.mask.facing("up") * mw.mask.noise(0.08, kind="cloud")
    marble = mw.layers(
        mw.material("marble", tint=pal.marble, seed=seed),
        [mw.layer(mw.material("felt", tint=pal.dust, seed=seed), mask=dust, opacity=0.5)],
    )
    plinth = mw.box(0.34, 0.12, 0.26, material=marble, bevel=0.008, name="plinth").place("bottom", at=mw.ORIGIN)
    feet = [
        mw.cylinder(0.018, 0.012, sides=12, material=mw.material("rubber_worn", tint=pal.rubber, seed=seed),
                    name=f"foot_{i + 1}").place("top", at=plinth.at("bottom").move(left=x, front=z, up=0.004))
        for i, (x, z) in enumerate(((0.14, 0.1), (-0.14, 0.1), (0.14, -0.1), (-0.14, -0.1)))
    ]
    plinth = plinth.move(up=0.008)
    feet = [f.move(up=0.008) for f in feet]

    # Brushed steel plaque on the front of the plinth, with a painted stripe across it.
    plaque_mat = mw.layers(
        mw.material("brushed_steel", seed=seed),
        [mw.layer(mw.material("plastic_matte", tint=pal.paint, seed=seed),
                  mask=mw.mask.stripes("v", width=0.008, gap=0.03, offset=0.0))],
    )
    plaque = mw.box(0.16, 0.05, 0.004, material=plaque_mat, bevel=0.001, name="plaque").place(
        "back", at=plinth.at("front")
    )

    # Velvet cushion on the left of the plinth, with a pearl resting on it.
    cushion = mw.blob(
        mw.ellipsoid(0.065, 0.022, 0.065), detail=0.005, budget=600,
        material=mw.material("velvet", tint=pal.velvet, seed=seed), name="cushion",
    ).place("bottom", at=plinth.at("top").move(left=0.085))
    pearl_base = mw.base(pal.pearl, roughness=0.18, specular=0.8, coat=0.8, coat_roughness=0.05,
                         iridescence=0.9, iridescence_thickness=(250, 500), name="pearl")
    pearl = mw.blob(mw.sphere(0.022), detail=0.003, budget=400, material=mw.material(pearl_base),
                    name="pearl").place("bottom", at=cushion.at("top").move(down=0.006))

    # Gold cup on the right.
    gold = mw.material("gold", wear=0.1, seed=seed)
    stem = mw.lathe(
        [(0.0, 0.0), (0.04, 0.0), (0.042, 0.006), (0.012, 0.016), (0.009, 0.06), (0.016, 0.07), (0.0, 0.085)],
        sides=40, material=gold, name="cup_stem",
    ).smooth(40).place("bottom", at=plinth.at("top").move(right=0.07))
    cup = mw.lathe(
        [(0.014, 0.0), (0.045, 0.03), (0.055, 0.08), (0.058, 0.12)],
        sides=40, wall=0.003, material=gold, name="cup",
    ).smooth(40).place("bottom", at=stem.at("top").move(down=0.012))
    handles = []
    for side, sign in (("left", 1.0), ("right", -1.0)):
        c = stem.at("bottom")
        loop = mw.arc(
            mw.Point(c.x + sign * 0.05, c.y + 0.115, c.z),
            mw.Point(c.x + sign * 0.085, c.y + 0.15, c.z),
            mw.Point(c.x + sign * 0.055, c.y + 0.18, c.z),
        )
        handles.append(mw.tube(loop, 0.005, material=gold, name=f"cup_handle_{side}").smooth(40))

    # An old painted tin box pushed against the plinth (a free-standing one reads as a floating part): galvanised tin under worn paint, rust on the edges.
    rust = mw.mask.edges(0.008) * mw.mask.noise(0.04, kind="spots")
    worn = mw.mask.noise(0.06, kind="cloud").threshold(0.62)
    tin = mw.layers(
        mw.material("galvanised", seed=seed),
        [
            mw.layer(mw.material("plastic_glossy", tint=pal.paint, seed=seed), mask=~worn),
            mw.layer(mw.material("plastic_glossy", tint=pal.stripe, seed=seed),
                     mask=mw.mask.stripes("v", width=0.015, gap=0.2, offset=-0.07) * ~worn),
            mw.layer(mw.material("cast_iron", coating="rust", wear=0.8, seed=seed), mask=rust),
        ],
    )
    box = mw.box(0.16, 0.1, 0.11, material=tin, bevel=0.004, name="tin_box").place(
        "bottom", at=mw.ORIGIN.move(left=0.2495, front=0.03)
    )
    lid = mw.box(0.166, 0.012, 0.116, material=tin, bevel=0.003, name="tin_lid").place(
        "bottom", at=box.at("top")
    )

    return mw.asset("trophy_stand", plinth, feet, plaque, cushion, pearl, stem, cup, handles, box, lid,
                    palette=pal, budget=16000, style="realistic")
