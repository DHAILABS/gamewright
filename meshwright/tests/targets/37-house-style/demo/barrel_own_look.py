"""The barrel with a look of its own (toon): it keeps it, and house_style_drift says so."""

import random

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)

    pal = mw.house_palette()

    stave_shades = [pal.wood_light, pal.wood, pal.wood_dark]
    offset = rng.randrange(len(stave_shades))
    staves = stave_shades[offset:] + stave_shades[:offset]

    bulge = 0.30 + rng.uniform(-0.01, 0.01)
    profile = [
        (0.24, 0.00),
        (0.275, 0.16),
        (bulge, 0.42),
        (0.275, 0.68),
        (0.24, 0.84),
    ]

    body = mw.lathe(
        profile,
        sides=12,
        color=staves,
        cap_color=pal.wood,
        name="body",
    ).place("bottom", at=mw.ORIGIN)

    hoop_bottom = body.band(0.06, 0.11, thickness=0.012, color=pal.iron, name="hoop_bottom")
    hoop_mid = body.band(0.39, 0.45, thickness=0.012, color=pal.iron, name="hoop_mid")
    hoop_top = body.band(0.73, 0.78, thickness=0.012, color=pal.iron, name="hoop_top")

    lid = mw.cylinder(0.225, 0.025, sides=12, color=pal.wood, name="lid").place(
        "bottom", at=body.at("top")
    )
    bung = mw.cylinder(0.028, 0.018, sides=8, color=pal.wood_dark, name="bung").place(
        "bottom", at=lid.at("top").move(front=0.09)
    )

    hoops = mw.group("hoops", hoop_bottom, hoop_mid, hoop_top)
    top_parts = mw.group("top", lid, bung)
    return mw.asset("barrel", body, hoops, top_parts, budget=500, outline_budget=1500, look="toon")
