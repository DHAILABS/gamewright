"""Roadside shrine kitbashed from an imported carved figure, a library roof and procedural stones.

- The carved saint is an existing model: `models/carved_figure.glb`, imported with
  `meshwright model import ... --name carved_figure` (made by `tests/model_fixtures.py`, in
  centimetres). `mw.mesh` sizes it, keeps its painted robe and face, and replaces its stone plinth
  and gilt halo with this asset's own materials.
- The roof is the library part `shrine_roof`, used as one mesh with `lib.mesh`.
- The whitewashed pillar, the niche and the stone steps are built here.
"""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    lib = mw.library()
    plaster = mw.material("plaster", tint="#e6dfd0", wear=0.25, grime=0.35, seed=seed)
    niche_paint = mw.material("plaster", tint="#3f5f86", wear=0.3, grime=0.2, seed=seed + 1)
    granite = mw.material("granite", tint="#6c6e70", wear=0.22, grime=0.2, seed=seed + 2)
    limestone = mw.material("limestone", tint="#a39d8e", wear=0.2, grime=0.25, seed=seed + 3)
    iron = mw.material("cast_iron", tint="#2e2f31", wear=0.3, grime=0.2, seed=seed + 4)
    brass = mw.material("brass", wear=0.35, grime=0.15, seed=seed + 5)

    # Two rough stone steps, sunk a little into the ground.
    step_low = mw.rock(1.0, 0.22, 0.86, seed=seed * 31 + 1, kind="slab", sink=0.05, budget=560,
                       roundness=0.25, facets=6, crags=0.35, material=granite, name="step_low")
    step_high = mw.rock(0.66, 0.16, 0.58, seed=seed * 31 + 2, kind="slab", budget=480,
                        roundness=0.2, facets=7, crags=0.3, material=granite, name="step_high").place(
        "bottom", at=step_low.at("top").move(down=0.03))

    # Whitewashed masonry pillar with a moulded cap carrying the niche.
    pillar = mw.box(0.34, 1.0, 0.34, bevel=0.012, material=plaster, name="pillar").place(
        "bottom", at=step_high.at("top").move(down=0.02))
    cap = mw.box(0.5, 0.07, 0.46, bevel=0.01, material=plaster, name="cap").place(
        "bottom", at=pillar.at("top"))

    # The niche: a hollow box open to the front, painted blue inside.
    niche = mw.box(0.54, 0.62, 0.42, wall=0.05, open="front", material=plaster,
                   name="niche").place("bottom", at=cap.at("top"))
    backdrop = mw.box(0.42, 0.5, 0.01, material=niche_paint, name="niche_back").place(
        "back", at=niche.at("back").move(front=0.05)).place("bottom", at=niche.at("bottom").move(up=0.05))

    # The imported carved figure: sized to 0.44 m, painted robe and face kept, plinth and halo
    # given this asset's limestone and brass.
    figure = mw.mesh(
        "carved_figure",
        name="figure",
        size=0.44,
        materials={"stone": limestone, "gilt": brass},
    ).place("bottom", at=niche.at("bottom").move(up=0.05, front=0.03))

    # The library roof as one mesh, its wall plate set on the niche (the eaves hang lower).
    plate_y = lib.part("shrine_roof")().part("shrine_roof_plate").at("bottom").y
    roof = lib.mesh("shrine_roof", name="roof").place("bottom", at=niche.at("top").move(down=plate_y))

    # A small forged cross on the ridge.
    ridge_top = roof.at("top")
    upright = mw.box(0.022, 0.2, 0.022, material=iron, name="cross_upright").place("bottom", at=ridge_top)
    arm = mw.box(0.12, 0.022, 0.022, material=iron, name="cross_arm").place(
        "center", at=upright.at("top").move(down=0.06))

    return mw.asset(
        "shrine",
        mw.group("steps", step_low, step_high),
        mw.group("pillar_and_niche", pillar, cap, niche, backdrop),
        figure,
        roof,
        mw.group("cross", upright, arm),
        budget=9000,
        style="realistic",
        far="auto",
        far_budget=500,
    )
