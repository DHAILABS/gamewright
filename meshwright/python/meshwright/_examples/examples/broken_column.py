"""Ruined fluted stone column split into a standing stump, fallen drums, and debris chips."""

from __future__ import annotations

import math

import meshwright as mw


def _fluted_outline(
    radius: float,
    flutes: int = 16,
    flute_depth: float = 0.016,
    steps_per_flute: int = 3,
) -> list[tuple[float, float]]:
    """Return a 2D CCW scalloped cross-section with crisp classical concave flutes."""
    pts: list[tuple[float, float]] = []
    step_angle = (2.0 * math.pi) / flutes
    for f in range(flutes):
        base_a = f * step_angle
        pts.append((radius * math.cos(base_a), radius * math.sin(base_a)))
        for s in range(1, steps_per_flute + 1):
            frac = s / (steps_per_flute + 1)
            ang = base_a + frac * step_angle
            scallop = math.sin(math.pi * frac)
            r = radius - flute_depth * scallop
            pts.append((r * math.cos(ang), r * math.sin(ang)))
    return pts


def _make_fluted_shaft(
    radius: float,
    height: float,
    flutes: int,
    flute_depth: float,
    steps_per_flute: int,
    material: mw.Material,
    name: str,
) -> mw.Part:
    outline = _fluted_outline(
        radius, flutes=flutes, flute_depth=flute_depth, steps_per_flute=steps_per_flute
    )
    return (
        mw.extrude(outline, height, material=material, name=name)
        .turn(90.0, about="left")
        .place("bottom", at=mw.ORIGIN)
    )


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "limestone": "#b7ad9a",
            "limestone_warm": "#c4b9a4",
            "plinth_stone": "#9c9486",
        }
    )

    mat_plinth = mw.material(
        "sandstone", tint=pal.plinth_stone, wear=0.35, grime=0.52, seed=seed
    )
    mat_shaft = mw.material(
        "sandstone", tint=pal.limestone, wear=0.38, grime=0.40, seed=seed + 1
    )
    mat_fracture = mw.material(
        "sandstone", tint=pal.limestone_warm, wear=0.42, grime=0.28, seed=seed + 2
    )

    # --- 1. Broad weathered flagstone pavement & stepped Attic column base ---
    flagstone = (
        mw.box(1.56, 0.12, 1.18, material=mat_plinth, bevel=0.012, name="flagstone")
        .facet(4, depth=0.04, seed=seed + 10)
        .place("bottom", at=mw.ORIGIN)
    )
    flag_top_y = flagstone.at("top").y

    plinth = mw.box(
        0.68, 0.14, 0.68, material=mat_plinth, bevel=0.010, name="plinth"
    ).place("bottom", at=mw.Point(-0.34, flag_top_y - 0.008, -0.06))
    col_x = plinth.at("center").x
    col_z = plinth.at("center").z
    plinth_top_y = plinth.at("top").y

    # Moulded Attic base (lower torus - scotia - upper torus)
    base_profile = [
        (0.31, 0.00),
        (0.322, 0.025),
        (0.315, 0.052),
        (0.292, 0.072),
        (0.264, 0.100),
        (0.286, 0.128),
        (0.284, 0.155),
        (0.264, 0.175),
        (0.246, 0.190),
    ]
    attic_base = (
        mw.lathe(base_profile, sides=20, material=mat_plinth, name="attic_base")
        .smooth(42.0)
        .place("bottom", at=mw.Point(col_x, plinth_top_y - 0.006, col_z))
    )
    stump_base_y = attic_base.at("top").y

    # --- 2. Split one weathered fluted shaft into a standing stump & a matching fallen drum ---
    full_shaft_h = rng.jitter(1.62, 0.08)
    full_shaft = (
        _make_fluted_shaft(
            radius=0.235,
            height=full_shaft_h,
            flutes=16,
            flute_depth=0.016,
            steps_per_flute=3,
            material=mat_shaft,
            name="shaft_raw",
        )
        .displace(0.005, scale=0.18, kind="cellular", seed=seed + 20)
    )
    # Sort the 2 split halves by vertical center so the lower half keeps the flat column base
    # and the upper half carries the matching diagonal fracture break.
    shaft_halves = sorted(
        full_shaft.split(2, seed=seed + 21, name="shaft_part").parts,
        key=lambda p: p.at("center").y,
    )
    stump_hi = (
        shaft_halves[0]
        .place("bottom", at=mw.Point(col_x, stump_base_y - 0.010, col_z))
    )
    stump = stump_hi.reduce(440).named("column_stump").bake_from(stump_hi.smooth(48.0))

    drum1_yaw = rng.jitter(20.0, 8.0)
    drum1_hi = (
        shaft_halves[1]
        .turn(90.0, about="front")
        .turn(drum1_yaw, about="up")
        .place("bottom", at=mw.Point(0.22, flag_top_y - 0.014, 0.22))
    )
    drum_1 = drum1_hi.reduce(380).named("fallen_drum_1").bake_from(drum1_hi.smooth(48.0))

    # --- 3. Second fractured drum split into broken halves ---
    drum2_raw = _make_fluted_shaft(
        radius=0.215,
        height=0.46,
        flutes=16,
        flute_depth=0.015,
        steps_per_flute=2,
        material=mat_fracture,
        name="drum_2_raw",
    ).displace(0.005, scale=0.15, kind="ridged", seed=seed + 40)
    drum2_halves = drum2_raw.split(2, seed=seed + 41, name="drum_2_piece").parts
    drum2_hi = (
        drum2_halves[0]
        .turn(82.0, about="left")
        .turn(rng.jitter(-28.0, 10.0), about="up")
        .place("bottom", at=mw.Point(0.32, flag_top_y - 0.014, -0.26))
    )
    drum_2 = drum2_hi.reduce(280).named("fallen_drum_2").bake_from(drum2_hi.smooth(45.0))

    # --- 4. Shattered stone chips resting on the flagstone (tagged fine for auto far LOD) ---
    chip_source = mw.box(
        0.32, 0.16, 0.24, material=mat_fracture, name="debris_src"
    ).facet(4, depth=0.14, seed=seed + 50)
    raw_chips = chip_source.split(4, seed=seed + 51, name="chip").parts
    chip_offsets = [
        (-0.34, 0.42, 18.0),
        (0.06, -0.34, -35.0),
        (0.56, -0.06, 42.0),
    ]
    chips: list[mw.Part] = []
    for idx, (cx, cz, yaw) in enumerate(chip_offsets):
        if idx >= len(raw_chips):
            break
        piece = (
            raw_chips[idx]
            .named(f"stone_chip_{idx + 1}")
            .turn(yaw, about="up")
            .place("bottom", at=mw.Point(cx, flag_top_y - 0.010, cz))
            .detail("fine")
        )
        chips.append(piece)

    return mw.asset(
        "broken_column",
        mw.group("base", flagstone, plinth, attic_base),
        stump,
        mw.group("fallen_drums", drum_1, drum_2),
        mw.group("debris", chips),
        budget=3000,
        palette=pal,
        style="realistic",
        far="auto",
        far_budget=180,
    )
