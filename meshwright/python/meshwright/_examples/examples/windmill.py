"""Windmill: sails via around(), displaced stone base, gradient tower, merged sails, and far form."""

from __future__ import annotations

import meshwright as mw

PALETTE = mw.palette(
    {
        "stone_base": "#6d6860",
        "plaster_low": "#b4a68e",
        "plaster_high": "#ddd4c4",
        "cap_slate": "#444c56",
        "timber_dark": "#4e3521",
        "timber_mid": "#6e4d30",
        "sail_cloth": "#d9ceb8",
        "iron": "#363a40",
    }
)


def _params(seed: int) -> dict[str, float | int]:
    rng = mw.Random(seed)
    sail_counts = [4, 6, 4, 5]
    sail_count = sail_counts[seed % len(sail_counts)]
    sail_start = round(12.0 + rng.uniform(0.0, 32.0), 2)
    tower_h = round(rng.jitter(4.3, 0.35), 3)
    base_h = round(rng.jitter(0.95, 0.08), 3)
    sail_len = round(rng.jitter(2.35, 0.18), 3)
    return {
        "sail_count": sail_count,
        "sail_start": sail_start,
        "tower_h": tower_h,
        "base_h": base_h,
        "sail_len": sail_len,
    }


def build(seed: int = 0) -> mw.Asset:
    p = _params(seed)
    sail_count = int(p["sail_count"])
    sail_start = float(p["sail_start"])
    tower_h = float(p["tower_h"])
    base_h = float(p["base_h"])
    sail_len = float(p["sail_len"])

    # 1. Displaced stone base (multi-ring lathe so vertices displace organically and stay closed)
    base_profile = [
        (1.52, 0.0),
        (1.48, base_h * 0.25),
        (1.41, base_h * 0.55),
        (1.33, base_h * 0.82),
        (1.26, base_h),
    ]
    stone_base = (
        mw.lathe(base_profile, sides=10, color=PALETTE.stone_base, name="stone_base")
        .displace(0.045, scale=0.65)
        .place("bottom", at=mw.ORIGIN)
    )
    base_top_y = stone_base.at("top").y

    # 2. Tapered masonry tower with an upward colour gradient (exported as COLOR_0)
    tower_profile = [
        (1.22, 0.0),
        (1.14, tower_h * 0.25),
        (1.04, tower_h * 0.55),
        (0.93, tower_h * 0.80),
        (0.84, tower_h),
    ]
    tower = (
        mw.lathe(tower_profile, sides=10, color=PALETTE.plaster_low, name="tower")
        .place("bottom", at=(0.0, base_top_y - 0.12, 0.0))
        .gradient(PALETTE.plaster_low, PALETTE.plaster_high, along="up")
    )
    tower_top_y = tower.at("top").y

    # 3. Recessed timber entrance door on the front lower wall
    door_h = 1.65
    door_w = 0.78
    door_frame = mw.box(
        door_w + 0.16,
        door_h + 0.10,
        0.22,
        color=PALETTE.timber_dark,
        name="door_frame",
    ).place("bottom", at=(0.0, 0.0, 1.32))
    door_panel = mw.box(
        door_w,
        door_h,
        0.10,
        color=PALETTE.timber_mid,
        name="door_panel",
    ).place("bottom", at=(0.0, 0.0, 1.39))

    # 4. Conical slate cap and finial
    cap_h = 1.25
    cap_profile = [
        (1.02, 0.0),
        (0.98, 0.14),
        (0.70, cap_h * 0.52),
        (0.32, cap_h * 0.84),
        (0.0, cap_h),
    ]
    cap = mw.lathe(cap_profile, sides=10, color=PALETTE.cap_slate, name="cap").place(
        "bottom", at=(0.0, tower_top_y - 0.08, 0.0)
    )
    finial = mw.cylinder(
        0.045,
        0.42,
        sides=6,
        color=PALETTE.iron,
        name="finial",
    ).place("bottom", at=(0.0, cap.at("top").y - 0.12, 0.0))

    # 5. Windshaft axle + sails built with around() and merged into one Part
    hub_y = tower_top_y - 0.34
    hub_z = 1.36
    hub_pt = mw.Point(0.0, hub_y, hub_z)

    axle = mw.rod(
        (0.0, hub_y, 0.45),
        (0.0, hub_y, hub_z + 0.10),
        0.13,
        sides=8,
        color=PALETTE.timber_dark,
        name="axle",
    )

    hub_cap = mw.cylinder(
        0.18,
        0.16,
        sides=8,
        color=PALETTE.iron,
        name="hub_cap",
    ).turn(90, about="left").place("center", at=hub_pt)

    # One sail pointing upward from hub_pt
    spar = mw.box(0.09, sail_len, 0.09, color=PALETTE.timber_dark, name="spar").place(
        "bottom", at=(0.0, hub_y, hub_z)
    )
    cloth_h = sail_len * 0.72
    cloth = mw.box(
        0.46,
        cloth_h,
        0.035,
        color=PALETTE.sail_cloth,
        name="cloth",
    ).place("top", at=(0.24, hub_y + sail_len - 0.06, hub_z + 0.03))

    bars = []
    for i in range(4):
        frac = 0.32 + i * 0.21
        bar = mw.box(
            0.52,
            0.055,
            0.055,
            color=PALETTE.timber_mid,
            name=f"bar_{i + 1}",
        ).place("center", at=(0.22, hub_y + sail_len * frac, hub_z + 0.01))
        bars.append(bar)

    one_sail = mw.group("sail", spar, cloth, bars)
    sails_ring = one_sail.around(
        sail_count,
        about="front",
        at=hub_pt,
        start=sail_start,
        name="sails_ring",
    )
    sails = mw.merge("sails", hub_cap, sails_ring)

    return mw.asset(
        "windmill",
        stone_base,
        tower,
        door_frame,
        door_panel,
        cap,
        finial,
        axle,
        sails,
        budget=1400,
        palette=PALETTE,
    )


def far(seed: int = 0) -> mw.Asset:
    p = _params(seed)
    sail_count = int(p["sail_count"])
    sail_start = float(p["sail_start"])
    tower_h = float(p["tower_h"])
    base_h = float(p["base_h"])
    sail_len = float(p["sail_len"])

    stone_base = mw.lathe(
        [(1.52, 0.0), (1.26, base_h)],
        sides=6,
        color=PALETTE.stone_base,
        name="stone_base_far",
    ).place("bottom", at=mw.ORIGIN)
    base_top_y = stone_base.at("top").y

    tower = (
        mw.lathe(
            [(1.22, 0.0), (0.84, tower_h)],
            sides=6,
            color=PALETTE.plaster_low,
            name="tower_far",
        )
        .place("bottom", at=(0.0, base_top_y - 0.12, 0.0))
        .gradient(PALETTE.plaster_low, PALETTE.plaster_high, along="up")
    )
    tower_top_y = tower.at("top").y

    cap = mw.lathe(
        [(1.02, 0.0), (0.0, 1.25)],
        sides=6,
        color=PALETTE.cap_slate,
        name="cap_far",
    ).place("bottom", at=(0.0, tower_top_y - 0.08, 0.0))

    hub_y = tower_top_y - 0.34
    hub_z = 1.36
    hub_pt = mw.Point(0.0, hub_y, hub_z)

    axle = mw.rod(
        (0.0, hub_y, 0.45),
        (0.0, hub_y, hub_z + 0.08),
        0.13,
        sides=5,
        color=PALETTE.timber_dark,
        name="axle_far",
    )

    spar = mw.box(0.09, sail_len, 0.09, color=PALETTE.timber_dark, name="spar_far").place(
        "bottom", at=(0.0, hub_y, hub_z)
    )
    cloth = mw.box(
        0.48,
        sail_len * 0.72,
        0.04,
        color=PALETTE.sail_cloth,
        name="cloth_far",
    ).place("top", at=(0.24, hub_y + sail_len - 0.06, hub_z + 0.03))
    one_sail = mw.group("sail_far", spar, cloth)
    sails_ring = one_sail.around(
        sail_count,
        about="front",
        at=hub_pt,
        start=sail_start,
        name="sails_far_ring",
    )
    sails = mw.merge("sails_far", sails_ring)

    return mw.asset(
        "windmill_far",
        stone_base,
        tower,
        cap,
        axle,
        sails,
        budget=260,
        palette=PALETTE,
    )
