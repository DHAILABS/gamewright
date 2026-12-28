"""Faceted floating ice floe slabs with layered displacement and snow-dusted tops."""

from __future__ import annotations

import meshwright as mw


def _make_ice_slab(
    width: float,
    thickness: float,
    depth: float,
    pal: mw.Palette,
    *,
    seed: int,
    facets: int,
    name: str,
) -> mw.Part:
    """Build a multi-ring angular ice slab with layered waterline strata and crisp planar facets."""
    rings = [
        (0.00, 0.80, 0.80),
        (0.16, 0.94, 0.93),
        (0.34, 1.02, 1.00),
        (0.52, 0.98, 1.01),
        (0.70, 1.00, 0.97),
        (0.86, 0.96, 0.95),
        (1.00, 0.88, 0.88),
    ]
    sections = [
        mw.section(
            mw.Point(0.0, frac * thickness, 0.0),
            width * sw,
            depth * sd,
            round=0.30,
        )
        for frac, sw, sd in rings
    ]
    return (
        mw.loft(sections, sides=12, color=pal.ice_mid, name=name)
        .facet(facets, depth=0.11, seed=seed + 100)
        .displace(0.048, scale=0.11, kind="layered", along="up", seed=seed)
        .gradient(pal.ice_deep, pal.ice_pale, along="up", start=0.0, end=0.88)
        .cover(pal.snow, facing="up", within=30.0, amount=0.85, seed=seed + 200)
    )


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "ice_deep": "#5f93ae",
            "ice_mid": "#8dbbd2",
            "ice_pale": "#bddae8",
            "snow": "#d8e2e8",
        }
    )

    # Main floating floe slab, sunk slightly (~20% of thickness) into the water plane y = 0.
    main_h = rng.jitter(0.42, 0.03)
    main_floe = (
        _make_ice_slab(1.75, main_h, 1.45, pal, seed=seed + 1, facets=6, name="main_floe")
        .turn(rng.jitter(8.0, 12.0), about="up")
        .place("bottom", at=mw.Point(0.0, -0.08, 0.0))
    )

    # Rafted side slab overlapping the left-front edge of the main floe.
    side_a = (
        _make_ice_slab(1.12, 0.34, 0.95, pal, seed=seed + 11, facets=5, name="side_floe_left")
        .turn(rng.jitter(-24.0, 10.0), about="up")
        .turn(4.0, about="front")
        .place("bottom", at=mw.Point(0.86, -0.06, 0.28))
    )

    # Second shelf wedged along the right-back flank.
    side_b = (
        _make_ice_slab(1.05, 0.32, 0.88, pal, seed=seed + 21, facets=5, name="side_floe_right")
        .turn(rng.jitter(32.0, 10.0), about="up")
        .turn(-3.5, about="left")
        .place("bottom", at=mw.Point(-0.82, -0.06, -0.24))
    )

    # Pressure-ridge slab: split a fractured ice block and tilt one angular chunk up on the seam.
    ridge_src = (
        mw.box(0.74, 0.24, 0.56, color=pal.ice_pale, name="ridge_src")
        .facet(4, depth=0.14, seed=seed + 32)
        .displace(0.025, scale=0.10, kind="layered", along="up", seed=seed + 31)
    )
    ridge_chunks = ridge_src.split(2, seed=seed + 33, name="pressure_ridge").parts
    ridge_slab = (
        ridge_chunks[0]
        .named("pressure_ridge")
        .gradient(pal.ice_deep, pal.ice_pale, along="up")
        .cover(pal.snow, facing="up", within=34.0, amount=0.75, seed=seed + 34)
        .turn(26.0, about="front")
        .turn(rng.jitter(14.0, 12.0), about="up")
        .place("bottom", at=mw.Point(0.42, 0.06, 0.16))
        .detail("mid")
    )

    # Small trailing ice block tucked against the front margin (dropped in automatic far form).
    spur = (
        _make_ice_slab(0.56, 0.24, 0.48, pal, seed=seed + 41, facets=5, name="front_spur")
        .turn(rng.jitter(-18.0, 15.0), about="up")
        .place("bottom", at=mw.Point(-0.22, -0.04, 0.66))
        .detail("fine")
    )

    return mw.asset(
        "ice_floe",
        main_floe,
        mw.group("flanking_floes", side_a, side_b),
        ridge_slab,
        spur,
        budget=2500,
        palette=pal,
        style="flat",
        far="auto",
        far_budget=160,
    )
