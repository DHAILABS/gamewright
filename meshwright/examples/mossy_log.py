"""Mossy fallen log: a tapering bark log with moss cushions on top, mushroom clusters on its bare
sides, and pebbles and fern sprigs scattered on the forest floor round it (`mw.scatter`)."""

from __future__ import annotations

import math

import meshwright as mw


def _mushroom(pal: mw.Palette, cap_r: float, stem_h: float, name: str) -> mw.Group:
    stem = mw.cylinder(cap_r * 0.24, stem_h, sides=8, color=pal.stem, name=f"{name}_stem").place(
        "bottom", at=mw.ORIGIN
    )
    cap = mw.lathe(
        [(0.0, 0.0), (cap_r, 0.0), (cap_r * 0.97, cap_r * 0.22), (cap_r * 0.62, cap_r * 0.58), (0.0, cap_r * 0.7)],
        sides=12,
        color=pal.cap,
        name=f"{name}_cap",
    ).place("bottom", at=stem.at("top").move(down=stem_h * 0.12))
    return mw.group(name, stem, cap)


def _frond_outline(length: float, start: float, end: float, pinnae: int) -> list[tuple[float, float]]:
    """The toothed outline of a fern frond between `start` and `end` (shares of its length),
    shifted so it begins at y = 0: narrow pinnae in pairs, widest a third of the way up."""
    right = []
    for i in range(pinnae + 1):
        t = start + (end - start) * i / pinnae
        w = 0.17 * length * math.sin(math.pi * min(1.0, t * 1.15)) ** 0.7 + 0.004
        y = (t - start) * length
        right.append((0.004 if i in (0, pinnae) else w * (1.0 if i % 2 else 0.25), y))
    left = [(-x, y) for x, y in reversed(right)]
    return right + left


def _fern(pal: mw.Palette, length: float, fronds: int, name: str) -> mw.Group:
    """A sprig of arching fronds from one root: each frond rises steeply, then bends outwards."""
    bend = 0.45
    parts = []
    for i in range(fronds):
        rise = 28.0 + 7.0 * (i % 3)
        fall = rise + 34.0
        spin = 360.0 * i / fronds + 23.0 * (i % 2)
        low = (
            mw.extrude(_frond_outline(length, 0.0, bend, 10), 0.003, color=pal.fern, name=f"{name}_frond_{i + 1}")
            .place("bottom", at=mw.ORIGIN)
            .turn(rise, about="left", around=mw.ORIGIN)
            .turn(spin, about="up", around=mw.ORIGIN)
        )
        lift = length * bend
        high = (
            mw.extrude(_frond_outline(length, bend, 1.0, 12), 0.003, color=pal.fern, name=f"{name}_tip_{i + 1}")
            .place("bottom", at=mw.ORIGIN)
            .turn(fall, about="left", around=mw.ORIGIN)
            .move(up=lift * math.cos(math.radians(rise)), front=lift * math.sin(math.radians(rise)))
            .turn(spin, about="up", around=mw.ORIGIN)
        )
        parts += [low, high]
    return mw.group(name, parts).place("bottom", at=mw.ORIGIN)


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "bark": "#5b4636",
            "wood": "#8a6c4c",
            "moss": "#62802e",
            "soil": "#4a3b2b",
            "cap": "#c08a3e",
            "stem": "#e6dcc0",
            "stone": "#7d7a72",
            "fern": "#4c7a2a",
        }
    )

    bark = mw.material("bark", tint=pal.bark, grime=0.2, scale=0.35, seed=seed)
    length = 1.5
    log = (
        mw.lathe(
            [(0.0, 0.0), (0.185, 0.0), (0.18, 0.25), (0.172, 0.7), (0.163, 1.15), (0.156, length), (0.0, length)],
            sides=20,
            material=bark,
            cap_color=pal.wood,
            name="log",
        )
        .turn(90.0, about="front")
        .turn(8.0, about="up")
        .displace(0.012, scale=0.18, seed=seed, detail=0.2)
        .place("bottom", at=mw.ORIGIN)
        .move(down=0.025)
    )
    # A broken branch stub on the top of the log.
    stub = (
        mw.cylinder(0.035, 0.16, sides=12, material=bark, cap_color=pal.wood, name="branch_stub")
        .turn(-38.0, about="front")
        .turn(8.0, about="up")
        .place("bottom", at=log.at("top").move(left=0.22, down=0.04, back=0.03))
    )
    log = log.cover(pal.moss, kind="moss", facing="up", within=72.0, amount=0.85, grain=0.12, seed=seed).stain(
        pal.soil, from_ground=0.07, amount=0.6, seed=seed
    )

    # Mushrooms in clusters on the bark of the log's sides, where the moss is not.
    mushrooms = mw.scatter(
        [_mushroom(pal, 0.03, 0.04, "mushroom_big"), _mushroom(pal, 0.02, 0.03, "mushroom_small")],
        over=log,
        facing="sides",
        within=40.0,
        height=(0.05, 0.3),
        mask="not cover",
        clusters=(4, 0.12),
        count=32,
        spacing=0.003,
        scale=(0.75, 1.25),
        weights=[1.0, 2.0],
        align=0.35,
        tilt=10.0,
        name="mushrooms",
        seed=seed,
    )

    stone = mw.material("granite", tint=pal.stone, grime=0.15, seed=seed)
    pebble_kinds = [
        mw.rock(0.05, 0.028, 0.04, seed=seed + i, kind="pebble", budget=40, material=stone, name=f"pebble_{i + 1}")
        for i in range(3)
    ]
    pebbles = mw.scatter(
        pebble_kinds,
        region=1.0,
        avoid=log,
        count=30,
        spacing=0.02,
        scale=(0.6, 1.5),
        tilt=12.0,
        merge=True,
        name="pebbles",
        seed=seed,
    )

    ferns = mw.scatter(
        [_fern(pal, 0.42, 6, "fern"), _fern(pal, 0.3, 5, "fern_small")],
        region=1.1,
        avoid=log,
        count=6,
        spacing=0.03,
        scale=(0.8, 1.2),
        tilt=6.0,
        name="ferns",
        seed=seed,
    )

    return mw.asset(
        "mossy_log",
        log,
        stub,
        mushrooms,
        pebbles,
        ferns,
        budget=8000,
        # Toon draws an outline round every copy (copies are not shared there).
        outline_budget=12000,
        palette=pal,
        style="realistic",
    )
