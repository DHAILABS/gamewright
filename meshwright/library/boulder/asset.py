"""Granite field boulder: sunk low-bellied mass, ragged lichen colonies, damp soil stain, and far form."""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "granite": "#62666b",
            "lichen": "#828c5a",
            "soil": "#5b4c3a",
        }
    )

    stone = mw.material("granite", tint=pal.granite, wear=0.25, grime=0.18, seed=seed)
    boulder = (
        mw.rock(
            1.36,
            0.80,
            1.12,
            seed=seed,
            kind="boulder",
            sink=0.16,
            budget=800,
            roundness=0.46,
            facets=6,
            crags=0.58,
            material=stone,
            name="boulder",
        )
        .cover(
            pal.lichen,
            kind="lichen",
            facing="up",
            within=38.0,
            amount=0.45,
            grain=0.16,
            seed=seed,
        )
        .stain(pal.soil, from_ground=0.20, amount=0.72, seed=seed)
    )

    return mw.asset(
        "boulder",
        boulder,
        budget=800,
        palette=pal,
        style="realistic",
        far="auto",
        far_budget=100,
    )
