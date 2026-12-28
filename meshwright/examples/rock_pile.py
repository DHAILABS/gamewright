"""Rock pile: displaced boulders with moss cover(), merged into one Part, varied by seed, with far()."""

from __future__ import annotations

import math

import meshwright as mw

PALETTE = mw.palette(
    {
        "granite_dark": "#5a5e63",
        "granite_mid": "#76797d",
        "granite_light": "#8e9195",
        "moss_deep": "#4f683d",
        "moss_light": "#65804c",
    }
)


def _boulder_specs(seed: int) -> list[dict[str, float | str]]:
    rng = mw.Random(seed)
    rock_shades = [PALETTE.granite_dark, PALETTE.granite_mid, PALETTE.granite_light]

    # Central main boulder
    main_r = round(rng.jitter(0.68, 0.09), 3)
    main_h = round(rng.jitter(0.95, 0.16), 3)
    specs: list[dict[str, float | str]] = [
        {
            "name": "rock_main",
            "r": main_r,
            "h": main_h,
            "x": 0.0,
            "y": 0.0,
            "z": 0.0,
            "yaw": round(rng.uniform(0.0, 360.0), 1),
            "tilt": round(rng.uniform(-8.0, 8.0), 1),
            "shade_idx": 1,
        }
    ]

    # 4 to 6 companion boulders clustered tightly around the main boulder
    ring_count = 4 + (seed % 3)
    base_angle = rng.uniform(0.0, 360.0)
    for i in range(ring_count):
        ang_deg = base_angle + i * (360.0 / ring_count) + rng.uniform(-18.0, 18.0)
        ang = math.radians(ang_deg)
        r = round(rng.uniform(0.32, 0.50), 3)
        h = round(rng.uniform(0.42, 0.72), 3)
        dist = main_r * 0.62 + r * 0.45
        specs.append(
            {
                "name": f"rock_{i + 1}",
                "r": r,
                "h": h,
                "x": round(math.cos(ang) * dist, 3),
                "y": 0.0,
                "z": round(math.sin(ang) * dist, 3),
                "yaw": round(rng.uniform(0.0, 360.0), 1),
                "tilt": round(rng.uniform(-14.0, 14.0), 1),
                "shade_idx": int(rng.choice([0, 1, 2])),
            }
        )

    # One perched capstone boulder nestled on the upper shoulder
    cap_ang = math.radians(base_angle + 35.0)
    cap_r = round(rng.uniform(0.28, 0.36), 3)
    cap_h = round(rng.uniform(0.34, 0.48), 3)
    specs.append(
        {
            "name": "rock_cap",
            "r": cap_r,
            "h": cap_h,
            "x": round(math.cos(cap_ang) * main_r * 0.34, 3),
            "y": round(main_h * 0.58, 3),
            "z": round(math.sin(cap_ang) * main_r * 0.34, 3),
            "yaw": round(rng.uniform(0.0, 360.0), 1),
            "tilt": round(rng.uniform(-12.0, 12.0), 1),
            "shade_idx": 2,
        }
    )

    _ = rock_shades
    return specs


def _make_boulder(spec: dict[str, float | str], *, sides: int, detail: bool) -> mw.Part:
    shades = [PALETTE.granite_dark, PALETTE.granite_mid, PALETTE.granite_light]
    r = float(spec["r"])
    h = float(spec["h"])
    col = shades[int(spec["shade_idx"])]
    name = str(spec["name"])

    if detail:
        profile = [
            (r * 0.72, 0.0),
            (r * 0.96, h * 0.24),
            (r * 1.00, h * 0.52),
            (r * 0.82, h * 0.78),
            (r * 0.44, h * 0.94),
            (0.0, h),
        ]
    else:
        profile = [
            (r * 0.75, 0.0),
            (r * 1.00, h * 0.42),
            (r * 0.76, h * 0.80),
            (0.0, h),
        ]

    rock = (
        mw.lathe(profile, sides=sides, color=col, name=name)
        .turn(float(spec["tilt"]), about="front")
        .turn(float(spec["yaw"]), about="up")
        .place("bottom", at=(float(spec["x"]), float(spec["y"]), float(spec["z"])))
    )
    if detail:
        rock = rock.displace(r * 0.14, scale=r * 0.95)
        if float(spec["y"]) == 0.0:
            rock = rock.place("bottom", at=(float(spec["x"]), 0.0, float(spec["z"])))
    return rock


def build(seed: int = 0) -> mw.Asset:
    specs = _boulder_specs(seed)
    boulders = [_make_boulder(s, sides=8, detail=True) for s in specs]

    pile = (
        mw.merge("boulders", boulders)
        .cover(PALETTE.moss_deep, facing="up", within=42.0, amount=0.72)
        .place("bottom", at=mw.ORIGIN)
    )
    return mw.asset("rock_pile", pile, budget=1000, palette=PALETTE)


def far(seed: int = 0) -> mw.Asset:
    specs = _boulder_specs(seed)
    boulders = [_make_boulder(s, sides=5, detail=False) for s in specs]

    pile = (
        mw.merge("boulders_far", boulders)
        .cover(PALETTE.moss_deep, facing="up", within=42.0, amount=0.72)
        .place("bottom", at=mw.ORIGIN)
    )
    return mw.asset("rock_pile_far", pile, budget=260, palette=PALETTE)
