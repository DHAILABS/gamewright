# Frozen copy of web/frontend/scripts/assets/stream_ford.py at 71cd71d (the web session's hosted test of terrain on v2026.12.06.8). Slice 23b round 2 tests build this copy; never update it to follow web/.
"""Stream ford: a 6 m tile of rocky ground with a stream bed across it, stepping stones over the
stream, a dirt path down to each bank, a signpost, and reeds scattered on the ground.

Test asset for slice 26 (terrain) through the hosted service: `mw.terrain`, `mw.carve` for both
a stream and a path, `mw.splat`, `flatten`, `height_at` and `mw.scatter` over the ground.
"""

import meshwright as mw


def _reed(pal: mw.Palette, h: float, name: str) -> mw.Group:
    blades = []
    for i in range(4):
        blade = (
            mw.box(0.012, h * (0.7 + 0.1 * i), 0.004, color=pal.reed, name=f"{name}_blade_{i + 1}")
            .place("bottom", at=mw.ORIGIN)
            .turn(6.0 + 5.0 * i, about="left", around=mw.ORIGIN)
            .turn(90.0 * i + 20.0, about="up", around=mw.ORIGIN)
        )
        blades.append(blade)
    return mw.group(name, blades)


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"reed": "#6f8a3a", "stone": "#8b8880", "wood": "#7a5b3c"})

    stream = mw.carve([(-3.0, -0.6), (-1.2, 0.1), (0.9, -0.3), (3.0, 0.5)], width=1.3, depth=0.22, kind="stream")
    path = mw.carve([(0.3, 3.0), (0.1, 1.2), (-0.1, -1.4), (-0.4, -3.0)], width=0.8, depth=0.06)
    sign_at = (0.9, 1.6)
    ground = mw.terrain(
        6.0, 6.0, kind="rocky", height=0.35, seed=seed, erosion=0.4,
        path=[stream, path], flatten=[(*sign_at, 0.3)],
        paint=mw.splat(grass="up", rock="steep", dirt="path", gravel="stream", moss="hollow"),
    )
    # The stream bed is cut below the slab's base (y = 0). Raise the tile so the bed rests on y = 0.
    ground = ground.move(up=0.207)

    # Stepping stones across the stream, each set on the stream bed where the path crosses.
    granite = mw.material("granite", tint=pal.stone, grime=0.2, seed=seed)
    stones = []
    for i, z in enumerate((0.55, 0.15, -0.25, -0.65)):
        x = 0.05 + (0.08 if i % 2 else -0.08)
        stone = mw.rock(0.42, 0.2, 0.34, seed=seed + i, kind="pebble", budget=120, material=granite,
                        name=f"stepping_stone_{i + 1}")
        stones.append(stone.place("bottom", at=mw.Point(x, ground.height_at(x, z) - 0.04, z)))

    x, z = sign_at
    wood = mw.material("weathered_wood", tint=pal.wood, seed=seed)
    post = mw.box(0.09, 1.3, 0.09, material=wood, bevel=0.008, name="sign_post").place(
        "bottom", at=mw.Point(x, ground.height_at(x, z) - 0.15, z)
    )
    board = mw.box(0.5, 0.14, 0.03, material=wood, bevel=0.006, name="sign_board").place(
        "back", at=post.at("front").move(up=0.45)
    )

    reeds = mw.scatter(
        [_reed(pal, 0.35, "reed"), _reed(pal, 0.25, "reed_short")],
        over=ground, facing="up", within=30.0, avoid=stones + [post],
        count=40, spacing=0.12, scale=(0.8, 1.3), tilt=8.0, name="reeds", seed=seed,
    )

    return mw.asset("stream_ford", ground, stones, post, board, reeds, palette=pal,
                    budget=24000, style="realistic")
