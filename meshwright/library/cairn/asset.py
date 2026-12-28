"""Trail cairn: stacked weathered field stones with crevice moss and ground soil stain."""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "granite": "#65696e",
            "slate": "#4c535c",
            "limestone": "#989285",
            "moss": "#43582e",
            "lichen": "#828c5a",
            "soil": "#554534",
        }
    )

    mat_base = mw.material("granite", tint=pal.granite, wear=0.22, grime=0.20, seed=seed)
    mat_mid = mw.material("slate", tint=pal.slate, wear=0.25, grime=0.16, seed=seed + 1)
    mat_upper = mw.material("limestone", tint=pal.limestone, wear=0.20, grime=0.14, seed=seed + 2)
    mat_cap = mw.material("granite", tint=pal.granite, wear=0.20, grime=0.12, seed=seed + 3)

    # Broad planted base slab/boulder sunk slightly into the ground
    base = (
        mw.rock(
            0.82,
            0.28,
            0.70,
            seed=seed * 17 + 1,
            kind="slab",
            sink=0.06,
            budget=640,
            roundness=0.30,
            facets=6,
            crags=0.45,
            material=mat_base,
            name="base_stone",
        )
        .cover(pal.moss, kind="moss", facing="up", within=42.0, amount=0.38, grain=0.16, seed=seed + 11)
        .stain(pal.soil, from_ground=0.14, amount=0.65, seed=seed + 21)
    )

    # Second flat slate flagstone seated solidly on top of the base stone
    slab_1 = (
        mw.rock(
            0.62,
            0.16,
            0.52,
            seed=seed * 17 + 2,
            kind="slab",
            budget=520,
            roundness=0.22,
            facets=7,
            crags=0.42,
            material=mat_mid,
            name="mid_slab",
        )
        .place(
            "bottom",
            at=base.at("top").move(
                down=0.030,
                left=rng.uniform(-0.022, 0.022),
                front=rng.uniform(-0.022, 0.022),
            ),
        )
        .cover(pal.moss, kind="moss", facing="up", within=42.0, amount=0.34, grain=0.14, seed=seed + 12)
    )

    # Third split limestone slab resting on the middle slab
    stone_3 = (
        mw.rock(
            0.46,
            0.14,
            0.39,
            seed=seed * 17 + 3,
            kind="slab",
            budget=440,
            roundness=0.26,
            facets=6,
            crags=0.36,
            material=mat_upper,
            name="upper_stone",
        )
        .place(
            "bottom",
            at=slab_1.at("top").move(
                down=0.026,
                left=rng.uniform(-0.018, 0.018),
                front=rng.uniform(-0.018, 0.018),
            ),
        )
        .cover(pal.lichen, kind="lichen", facing="up", within=40.0, amount=0.38, grain=0.12, seed=seed + 13)
    )

    # Compact weathered granite capstone crowning the cairn
    capstone = (
        mw.rock(
            0.29,
            0.13,
            0.24,
            seed=seed * 17 + 4,
            kind="cobble",
            budget=340,
            roundness=0.52,
            facets=4,
            crags=0.28,
            material=mat_cap,
            name="capstone",
        )
        .place(
            "bottom",
            at=stone_3.at("top").move(
                down=0.022,
                left=rng.uniform(-0.012, 0.012),
                front=rng.uniform(-0.012, 0.012),
            ),
        )
        .cover(pal.lichen, kind="lichen", facing="up", within=42.0, amount=0.42, grain=0.10, seed=seed + 14)
    )

    # Two small wedged chock stones tucked into the foot of the cairn (tagged fine)
    chock_l = (
        mw.rock(
            0.23,
            0.11,
            0.19,
            seed=seed * 17 + 5,
            kind="cobble",
            sink=0.02,
            budget=180,
            roundness=0.42,
            facets=4,
            material=mat_mid,
            name="chock_left",
        )
        .place("bottom", at=mw.Point(0.32, -0.02, 0.14))
        .stain(pal.soil, from_ground=0.08, amount=0.60, seed=seed + 22)
        .detail("fine")
    )
    chock_r = (
        mw.rock(
            0.20,
            0.10,
            0.17,
            seed=seed * 17 + 6,
            kind="cobble",
            sink=0.02,
            budget=140,
            roundness=0.45,
            facets=3,
            material=mat_upper,
            name="chock_right",
        )
        .place("bottom", at=mw.Point(-0.31, -0.02, -0.11))
        .stain(pal.soil, from_ground=0.07, amount=0.60, seed=seed + 23)
        .detail("fine")
    )

    return mw.asset(
        "cairn",
        mw.group("stack", base, slab_1, stone_3, capstone),
        mw.group("chocks", chock_l, chock_r),
        budget=2400,
        palette=pal,
        style="realistic",
        far="auto",
        far_budget=180,
    )
