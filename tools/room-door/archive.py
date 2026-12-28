"""The Lantern Archive, in gamewright metres. Build with the local meshwright CLI."""

import json
import math
import runpy
from pathlib import Path

import meshwright as mw

HERE = Path(__file__).resolve().parent
ROOM = HERE.parents[1] / "games/room"
doorway = runpy.run_path(str(HERE / "courtyard.py"))["doorway"]


WOOD = "#82573c"
ROCK = "#a59f98"
BRASS = "#d79d57"
IRON = "#27292c"


def box(color, x, y, z, w, h, d):
    return mw.box(w, h, d, color=color).move(left=x, up=y, front=z)


def gem(color, x, y, z, r):
    return mw.lathe(
        [(0, -1.65 * r), (r, 0), (0, 1.65 * r)], sides=6, smooth=False, color=color
    ).move(left=x, up=y, front=z)


def wall(name, half, door=None):
    parts = []
    jamb = door["opening"] / 2 + 0.205 if door else 0
    panels = []
    for side in (-1, 1):
        panels.append(
            box(ROCK, side * (half + jamb) / 2, 1.8, 0, half - jamb, 3.6, 0.245)
        )
        for y in (0.055, 3.49):
            panels.append(
                box(IRON, side * (half + jamb) / 2, y, 0, half - jamb, 0.11, 0.268)
            )
        if not door:
            continue
        x = side * min(1.35, half - 0.14)
        suffix = "_left" if side < 0 else "_right"
        # Recessed vertical battens on the flanks and flush light bars on the reveals.
        if half > 1.65:
            span = half - 1.61
            count = math.ceil(span / 0.087)
            battens = [
                box(IRON, side * (half - span / 2), 1.8, 0.128, span, 3.6, 0.024)
            ]
            for i in range(count):
                battens.append(
                    box(
                        WOOD,
                        side * (1.61 + span * (i + 0.5) / count),
                        1.8,
                        0.154,
                        span / count * 0.68,
                        3.6,
                        0.057,
                    )
                )
            parts.append(mw.merge(name + suffix + "_oak", *battens))
        parts.append(
            mw.merge(
                name + suffix + "_sconce",
                box(IRON, x, 1.72, 0.155, 0.087, 1.46, 0.075),
                box(BRASS, x, 1.72, 0.196, 0.054, 1.38, 0.014),
            )
        )
        parts.append(
            box("#ffdfaf", x, 1.72, 0.205, 0.033, 1.33, 0.012)
            .named(name + suffix + "_flame")
            .glow("#ffcd89")
        )
    if door:
        h = door["lintel"]
        panels.append(box(ROCK, 0, (3.6 + h) / 2, 0, 2 * jamb, 3.6 - h, 0.245))
        _, frame = doorway(name + "_", modern=True)
        parts.extend(frame)
        # Brushed reveals, room number, a recessed reader and machined vents.
        numeral = "01" if name == "entrance" else "02"
        plate = mw.box(
            0.30, 0.37, 0.028, bevel=0.004, color=IRON, name=name + "_sign"
        ).emboss(
            mw.text(numeral, 0.134, weight=0.095),
            0.004,
            on="front",
            color="#ffdead",
            at=(0, 0.042),
        )
        parts.append(plate.move(left=-0.96, up=1.51, front=0.134))
        fittings = [
            box(BRASS, -0.96, 1.405, 0.15, 0.225, 0.004, 0.007),
            box(IRON, 0.925, 1.27, 0.148, 0.134, 0.223, 0.053),
            box("#14171b", 0.925, 1.27, 0.177, 0.121, 0.208, 0.012),
            box(BRASS, 0, 2.151, 0.153, 1.383, 0.009, 0.009),
            box(IRON, 0, 2.28, 0.14, 1.34, 0.127, 0.048),
            *(
                box("#54514b", 0, 2.23 + i * 0.02, 0.168, 1.305, 0.007, 0.014)
                for i in range(6)
            ),
        ]
        for sign in (-1, 1):
            fittings.extend(
                [
                    box(IRON, sign * 0.599, 1, 0.131, 0.195, 2, 0.027),
                    box(BRASS, sign * 0.535, 1, 0.146, 0.011, 1.99, 0.01),
                    box(BRASS, sign * 0.68, 1, 0.146, 0.008, 1.99, 0.01),
                ]
            )
        parts.append(mw.merge(name + "_fittings", *fittings))
        parts.append(
            box("#94ffda", 0.925, 1.337, 0.184, 0.072, 0.009, 0.005)
            .named(name + "_status_light")
            .glow("#59edab")
        )
    return mw.group(name, mw.merge(name + "_masonry", *panels), *parts)


def floor(rx, rz):
    tiles = [box(IRON, 0, -0.09, 0, 2 * rx, 0.08, 2 * rz)]
    for i in range(math.ceil(2 * rx)):
        for j in range(math.ceil(2 * rz)):
            tiles.append(
                box(ROCK, -rx + i + 0.5, -0.03, -rz + j + 0.5, 0.996, 0.06, 0.996)
            )
    return mw.merge("stone_floor", *tiles), mw.merge(
        "inlay",
        *(box(BRASS, x, 0.0005, 0, 0.012, 0.002, 2 * rz) for x in (-0.91, 0.91)),
    )


def rose(z):
    def disc(name, color, r, d, front):
        return (
            mw.cylinder(r, d, sides=96, color=color, name=name)
            .turn(90, about="left")
            .move(front=front)
        )

    return mw.group(
        "rose",
        disc("mount", IRON, 0.866, 0.18, -0.085),
        disc("halo", "#ffc578", 0.83, 0.018, 0.011).glow("#ffac56"),
        disc("rim", BRASS, 0.813, 0.025, 0.026),
        disc("dial", IRON, 0.805, 0.02, 0.043),
        mw.merge(
            "ticks",
            *(
                box(
                    BRASS, 0.729, 0, 0.055, 0.084 if i % 5 == 0 else 0.031, 0.007, 0.011
                ).turn(i * 6, about="front", around=mw.ORIGIN)
                for i in range(60)
            ),
        ),
    ).move(up=1.68, front=z)


def build(seed=0):
    layout = json.loads((ROOM / "archive.json").read_text())
    door = json.loads((ROOM / "courtyard.json").read_text())
    rx, rz = layout["half_size"]
    beams = range(1 - math.ceil(rz), math.ceil(rz))
    parts = [
        *floor(rx, rz),
        wall("north", rx).move(back=rz + 0.11),
        wall("south", rx).move(front=rz + 0.11),
        rose(-rz + 0.16),
        mw.merge(
            "roof",
            box(IRON, 0, 3.65, 0, 2 * rx, 0.12, 2 * rz),
            *(box(WOOD, 0, 3.55, z, 2 * rx, 0.095, 0.06) for z in beams),
        ),
        mw.merge(
            "ceiling_light",
            *(box("#ffebcc", x, 3.49, 0, 0.057, 0.046, 2 * rz) for x in (-1.18, 1.18)),
        ).glow("#ffdaa9"),
    ]
    for side, name in ((-1, "west_wall"), (1, "east_wall")):
        x = side * rx
        parts.append(
            mw.merge(
                name,
                box(ROCK, x + side * 0.1, 1.8, 0, 0.2, 3.6, 2 * rz),
                box(IRON, x, 0.068, 0, 0.042, 0.136, 2 * rz),
            )
        )
    for p in layout["partitions"]:
        if p["asset"] != door["asset"]:
            raise ValueError(f"archive.json: unknown asset on {p['id']}")
        x, z = p["pose"]["xz"]
        yaw = p["pose"].get("yaw_deg", 0)
        parts.append(
            wall(p["id"], p["width"] / 2, door)
            .turn(yaw, about="down", around=mw.ORIGIN)
            .move(left=x, front=z)
        )
    x, z = layout["altar"]
    parts.append(
        mw.merge(
            "altar",
            *(
                box(c, x, y, z, w, h, w)
                for y, w, h, c in [
                    (0.1, 0.84, 0.2, IRON),
                    (0.49, 0.62, 0.58, ROCK),
                    (0.8, 0.77, 0.08, BRASS),
                    (0.88, 0.84, 0.08, IRON),
                ]
            ),
        )
    )
    parts.append(
        mw.lathe(
            [
                (0, -0.34),
                (0.202, -0.059),
                (0.205, -0.04),
                (0.147, 0.218),
                (0.074, 0.34),
            ],
            sides=10,
            smooth=False,
            color="#37ada7",
            name="relic",
        ).move(left=x, up=1.41, front=z)
    )
    parts.insert(
        -1,
        mw.cylinder(0.285, 0.014, sides=64, color="#b6fffa", name="well_light")
        .move(left=x, up=0.923, front=z)
        .glow("#70fff7"),
    )
    mw.allow(
        "floating_parts", parts[-1], reason="The collectible levitates above its altar"
    )
    sx, sz = layout["spawn"]["xz"]
    return mw.asset(
        "archive",
        *parts,
        budget=18000,
        cutaway=2.1,
        interior=[(sx, 1.52, sz), (0, 1.52, -2.515), (2.25, 1.52, -2.5)],
    )
