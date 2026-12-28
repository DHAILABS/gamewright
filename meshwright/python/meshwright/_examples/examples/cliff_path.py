"""Cliff path: an 8 m tile of hillside with a path climbing along a cliff face.

Grass on the flats, rock on the steep, scree at the cliff's foot, a dirt path carved into the
slope, fallen rocks below the face and a waymarker post stood on the ground with `height_at`.
Build it in every style: `--style realistic`, `--style painted`, `--style toon`.
"""

import meshwright as mw

STYLE = "realistic"


def build(seed: int) -> mw.Asset:
    # The cliff runs diagonally up the hillside, facing the front; its foot follows the ground.
    face = mw.cliff([(-3.3, 1.3), (-0.4, -0.4), (2.9, -2.6)], height=2.1, depth=1.3,
                    seed=seed, strata=0.7, ledges=2, rocks=8, overhang=0.25)
    # The path climbs along the cliff's foot, from the front edge to the left edge.
    path = mw.carve([(-2.9, 4.0), (-2.5, 2.5), (0.2, 0.75), (2.6, -0.9), (4.0, -1.5)],
                    width=1.0, depth=0.14)
    marker_at = (-1.55, 3.1)
    terrain = mw.terrain(
        8.0, 8.0, kind="hills", height=0.6, rise=3.4, seed=seed, erosion=0.5,
        path=path, cliffs=[face], flatten=[(*marker_at, 0.35)],
        paint=mw.splat(grass="up", rock="steep", dirt="path", scree="foot"),
    )
    x, z = marker_at
    post = mw.box(0.12, 0.9, 0.12, material=mw.material("weathered_wood"), bevel=0.01, name="marker")
    post = post.place("bottom", at=mw.Point(x, terrain.height_at(x, z) - 0.1, z))
    return mw.asset("cliff_path", terrain, post, style=STYLE, budget=20000)
