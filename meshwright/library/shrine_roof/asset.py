"""Small shingled gable roof for a wayside shrine, niche or well (library part `shrine_roof`).

Seeded wood shingles in overlapping courses on two slopes, a ridge board, and a timber wall plate
underneath that sits on whatever the roof covers. `make()` returns a Group standing on y = 0; use
it through `lib.part("shrine_roof")(...)`, or as one mesh with `lib.mesh("shrine_roof")`.
"""

from __future__ import annotations

import meshwright as mw

SHINGLES = ["#6f4c33", "#7b5638", "#64442e", "#82603f"]


def make(
    width: float = 0.78,
    depth: float = 0.62,
    pitch: float = 42.0,
    overhang: float = 0.09,
    courses: int = 6,
    seed: int = 3,
    name: str = "shrine_roof",
) -> mw.Group:
    """Gable roof `width` along its ridge (left-right) over a `depth` front-to-back footprint."""
    plate = mw.box(width, 0.05, depth, color="#5b4129", name=f"{name}_plate").place("bottom", at=mw.ORIGIN)
    roof = mw.roof(
        plate,
        pitch=pitch,
        thickness=0.025,
        color=SHINGLES[0],
        overhang=overhang,
        ridge="left",
        courses=courses,
        colors=SHINGLES,
        gables="#5b4129",
        seed=seed,
        name=f"{name}_slope",
    )
    top = roof.ridge_point("center")
    ridge = mw.box(width + 2 * overhang + 0.02, 0.035, 0.05, color="#4e3824", name=f"{name}_ridge").place(
        "bottom", at=(top.x, top.y - 0.012, top.z)
    )
    # The eaves hang below the plate: stand the whole roof on y = 0.
    return mw.group(name, [plate, roof, ridge]).place("bottom", at=mw.ORIGIN)


def build(seed: int = 0) -> mw.Asset:
    return mw.asset("shrine_roof", make())
