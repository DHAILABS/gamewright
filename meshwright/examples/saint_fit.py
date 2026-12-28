"""Rebuilding a given model procedurally: a lathe-turned saint fitted to the carved figure.

`mw.reference("carved_figure")` ghosts the imported model on every sheet view and reports how
well this asset's silhouette matches it (`report["reference"]["overlap"]`, per view). The figure
here is all meshwright primitives, so it takes every style, material and check; the reference is
never exported.
"""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    mw.reference("carved_figure", scale=0.01)  # the model's file is in centimetres

    robe_mat = mw.material("plaster", tint="#2f4a6e", wear=0.2, grime=0.15, seed=seed)
    skin_mat = mw.material("plaster", tint="#c8a07e", wear=0.1, grime=0.1, seed=seed + 1)
    stone = mw.material("limestone", tint="#8f8a80", wear=0.2, grime=0.2, seed=seed + 2)
    gilt = mw.material("brass", wear=0.3, seed=seed + 3)

    plinth = mw.box(0.2, 0.06, 0.16, bevel=0.004, material=stone, name="plinth").place("bottom", at=mw.ORIGIN)
    step = mw.box(0.17, 0.012, 0.134, material=stone, name="step").place("bottom", at=plinth.at("top"))
    # Robe: elliptical sections (wider than deep) flaring to the hem, narrowing at the shoulders.
    robe = mw.loft(
        [
            mw.section((0, y, 0), 2 * r, 2 * r * 0.8)
            for r, y in [
                (0.088, 0.0), (0.086, 0.03), (0.081, 0.07), (0.075, 0.11), (0.07, 0.16), (0.067, 0.21),
                (0.068, 0.25), (0.066, 0.28), (0.06, 0.3), (0.05, 0.315), (0.036, 0.325), (0.022, 0.33),
            ]
        ],
        sides=24,
        material=robe_mat,
        name="robe",
    ).place("bottom", at=step.at("top").move(down=0.002))
    hood = mw.lathe(
        [(0.0, 0.0), (0.04, 0.012), (0.053, 0.05), (0.047, 0.09), (0.0, 0.118)],
        sides=24,
        smooth=True,
        material=robe_mat,
        name="hood",
    ).place("bottom", at=robe.at("top").move(down=0.012, back=0.009))
    face = mw.lathe(
        [(0.0, 0.0), (0.03, 0.015), (0.034, 0.04), (0.026, 0.07), (0.0, 0.08)],
        sides=16,
        smooth=True,
        material=skin_mat,
        name="face",
    ).place("center", at=hood.at("center").move(front=0.022, down=0.004))
    hands = mw.lathe(
        [(0.0, 0.0), (0.022, 0.008), (0.024, 0.022), (0.0, 0.04)],
        sides=12,
        smooth=True,
        material=skin_mat,
        name="hands",
    ).place("center", at=robe.at("center").move(up=0.03, front=0.058))
    # Halo: a gilt disc turned to face front, just touching the back of the hood.
    halo = mw.cylinder(0.075, 0.009, sides=32, material=gilt, name="halo").turn(90, about="left").place(
        "back", at=hood.at("back").move(back=0.004, up=0.004)
    )
    # Sleeves: the ghost showed them missing (worst view: left). Shoulder, elbow, wrist, hands.
    sleeves = []
    for side, sign in (("left", 1.0), ("right", -1.0)):
        pts = [(0.062 * sign, 0.35, 0.0), (0.068 * sign, 0.29, 0.026), (0.024 * sign, 0.268, 0.058)]
        sleeve = mw.tube(mw.path(*pts, smooth=True), radius=0.02, sides=14, color="#2f4a6e", name=f"sleeve_{side}")
        sleeves.append(sleeve.material(robe_mat))
    return mw.asset(
        "saint_fit",
        mw.group("figure", plinth, step, robe, hood, face, hands, halo, *sleeves),
        style="realistic",
    )
