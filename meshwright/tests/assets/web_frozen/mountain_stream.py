# Frozen copy of web/frontend/scripts/assets/mountain_stream.py at 86e9830 (the web session's carousel asset on v2026.12.06.10). Slice 23c tests build this copy; never update it to follow web/.
"""A 9 metre tile of hillside, cut out of a landscape. A stream runs down past a rock cliff. A dirt path crosses it on a plank footbridge, among spruce trees and boulders."""

import math

import meshwright as mw

SIZE = 9.0
HALF = SIZE / 2.0
# The stream runs downhill from the back edge to the front edge, square to both edges.
STREAM = [(1.6, -HALF), (1.6, -3.2), (0.7, -1.4), (0.3, 0.4), (0.0, 1.8), (-1.1, 3.3), (-1.1, HALF)]
# The bridge crosses square to the stream, so it runs along the hillside and stays nearly level.
BRIDGE_MID = (0.3, 0.4)
BRIDGE_DIR = (0.98, 0.2)
BRIDGE_LEN = 3.0


def _bridge_end(sign: float, reach: float = BRIDGE_LEN / 2.0) -> tuple[float, float]:
    return (BRIDGE_MID[0] + sign * reach * BRIDGE_DIR[0], BRIDGE_MID[1] + sign * reach * BRIDGE_DIR[1])


def _spruce(pal: mw.Palette, bark: mw.Material, height: float, tiers: int, name: str, spin: float) -> mw.Part:
    """A small spruce: a tapering trunk and overlapping tiers of low-sided cones, darker lower down."""
    trunk = mw.lathe([(0.032 * height, 0.0), (0.01 * height, height * 0.88)], sides=6, material=bark,
                     name=f"{name}_trunk").place("bottom", at=mw.ORIGIN)
    shades = [pal.needle_dark, pal.needle, pal.needle_light]
    start = 0.17 * height
    step = (height - start) / (tiers + 0.9)
    crown = []
    for i in range(tiers):
        t = i / (tiers - 1)
        radius = height * (0.2 - 0.14 * t) * (1.0 + 0.14 * math.sin(i * 2.4 + spin))
        tall = step * 1.9
        base = mw.Point(0.0, start + step * i, 0.0)
        cone = (
            mw.lathe([(radius * 0.3, 0.0), (radius, tall * 0.06), (radius * 0.4, tall * 0.5), (0.0, tall)],
                     sides=12, color=shades[min(2, int(t * 3.0))], name=f"{name}_tier_{i + 1}")
            .place("bottom", at=base)
            # Each tier leans a little its own way, so the tree is not a stack of rings.
            .turn(5.0 * math.sin(i * 1.7 + spin), about="left", around=base)
            .turn(spin + 97.0 * i, about="up")
        )
        crown.append(cone)
    crown = mw.merge(f"{name}_crown", *crown).displace(0.035 * height / 3.0, scale=0.3, seed=int(spin))
    return mw.merge(name, trunk, crown).smooth(50)


def _tuft(pal: mw.Palette, height: float, blades: int, name: str) -> mw.Part:
    """A grass tuft: thin tapering blades leaning out from one root."""
    parts = []
    for i in range(blades):
        blade = (
            mw.box(0.035, height * (0.65 + 0.35 * ((i * 7) % 5) / 4.0), 0.004, taper=(0.15, 1.0),
                   color=pal.grass_dry if i % 3 == 0 else pal.grass, name=f"{name}_blade_{i + 1}")
            .place("bottom", at=mw.ORIGIN)
            .turn(12.0 + 7.0 * (i % 3), about="left", around=mw.ORIGIN)
            .turn(360.0 * i / blades + 17.0, about="up", around=mw.ORIGIN)
        )
        parts.append(blade)
    return mw.merge(name, *parts)


def _fern(pal: mw.Palette, length: float, fronds: int, name: str) -> mw.Part:
    """A fern: flat leaf-shaped fronds that rise from one root, then bend outwards."""
    low_shape = [(0.0, 0.0), (0.085 * length, 0.25 * length), (0.07 * length, 0.5 * length),
                 (-0.07 * length, 0.5 * length), (-0.085 * length, 0.25 * length)]
    tip_shape = [(0.07 * length, 0.0), (0.0, 0.5 * length), (-0.07 * length, 0.0)]
    parts = []
    for i in range(fronds):
        rise = 30.0 + 8.0 * (i % 3)
        spin = 360.0 * i / fronds + 23.0 * (i % 2)
        low = (
            mw.extrude(low_shape, 0.004, color=pal.fern, name=f"{name}_frond_{i + 1}")
            .place("bottom", at=mw.ORIGIN)
            .turn(rise, about="left", around=mw.ORIGIN)
            .turn(spin, about="up", around=mw.ORIGIN)
        )
        lift = 0.5 * length
        tip = (
            mw.extrude(tip_shape, 0.004, color=pal.fern_light, name=f"{name}_tip_{i + 1}")
            .place("bottom", at=mw.ORIGIN)
            .turn(rise + 38.0, about="left", around=mw.ORIGIN)
            .move(up=lift * math.cos(math.radians(rise)), front=lift * math.sin(math.radians(rise)))
            .turn(spin, about="up", around=mw.ORIGIN)
        )
        parts += [low, tip]
    return mw.merge(name, *parts)


def _bridge(wood: mw.Material, dark: mw.Material, rng: mw.Random) -> mw.Group:
    """A footbridge along +X with its deck top at y = 0: two log stringers, planks, posts, rails."""
    half = BRIDGE_LEN / 2.0
    parts = []
    for side, z in (("front", 0.36), ("back", -0.36)):
        parts.append(
            mw.rod((-half, -0.125, z), (half, -0.125, z), 0.09, sides=8, material=dark, name=f"stringer_{side}")
        )
    count = 13
    pitch = BRIDGE_LEN / count
    for i in range(count):
        plank = mw.box(pitch - 0.025, 0.045, rng.jitter(1.08, 0.05), material=wood, bevel=0.006,
                       name=f"plank_{i + 1}")
        plank = plank.turn(rng.jitter(0.0, 2.0), about="up").place(
            "top", at=mw.Point(-half + pitch * (i + 0.5), rng.jitter(0.0, 0.004), rng.jitter(0.0, 0.02)))
        parts.append(plank)
    for side, z in (("front", 0.56), ("back", -0.56)):
        tops = []
        for end, x in (("a", -half + 0.2), ("b", 0.0), ("c", half - 0.2)):
            post = mw.box(0.1, 1.5, 0.1, material=dark, bevel=0.012, name=f"post_{side}_{end}").place(
                "top", at=mw.Point(x, 0.92, z))
            parts.append(post)
            tops.append(post)
        parts.append(mw.rod((-half + 0.02, 0.8, z), (half - 0.02, 0.8, z), 0.045, sides=8, material=wood,
                            name=f"rail_{side}"))
        parts.append(mw.box(BRIDGE_LEN - 0.3, 0.09, 0.03, material=wood, bevel=0.005,
                            name=f"mid_rail_{side}").place("center", at=mw.Point(0.0, 0.42, z)))
    return mw.group("bridge", parts)


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette({
        "needle": "#27502f", "needle_dark": "#1c3a26", "needle_light": "#356439", "bark": "#5a4534",
        "grass": "#5f8a38", "grass_dry": "#9a9c50", "fern": "#356b2a", "fern_light": "#4b8433",
        "stone": "#77746c", "moss": "#55752a", "cobble": "#6d6a62",
        "wood": "#8a6d4c", "wood_dark": "#5e4936", "water": "#35808c",
        # The built-in splat layers and the cliff bring these colours.
        "turf": "#2f4019", "turf_dark": "#2b3b22", "rock": "#58544d", "scree": "#5c5852", "soil": "#5b4634",
    })

    # The cliff cuts off the back right corner. Both ends run square off the tile, so they are cut flat.
    face = mw.cliff([(-HALF, -0.9), (-3.4, -1.0), (-1.7, -2.0), (-0.5, -3.4), (-0.4, -HALF)],
                    height=2.4, depth=1.3, taper=False, budget=2000, seed=seed, strata=0.7, ledges=2, rocks=5, overhang=0.2)
    stream = mw.carve(STREAM, width=1.7, depth=0.36, kind="stream")
    # The path stops at each bank, so it does not fill the stream bed under the bridge.
    a, b = _bridge_end(1.0, 1.25), _bridge_end(-1.0, 1.25)
    path_a = [(HALF, 2.4), (3.2, 1.5), a]
    path_b = [b, (-2.4, -0.1), (-3.5, 0.3), (-HALF, 0.6)]
    land = mw.terrain(
        SIZE, SIZE, kind="hills", height=0.5, rise=2.6, seed=seed, erosion=0.5, cell=0.19,
        path=[stream, mw.carve(path_a, width=0.95, depth=0.07), mw.carve(path_b, width=0.95, depth=0.07)],
        cliffs=[face],
        paint=mw.splat(grass="up", rock="steep", dirt="path", gravel="stream", scree="foot", moss="hollow"),
    )
    # The stream bed is cut below the slab's base at the front edge: raise the tile so it rests on y = 0.
    land = land.move(up=-land.at("bottom").y)
    ground = land.part("ground")

    # Water: a thin ribbon swept along the stream, a little above the bed and never running uphill.
    line = mw.path(*[(x, 0.0, z) for x, z in STREAM])
    samples = 28
    level = None
    bed = []
    for i in range(samples + 1):
        p = line.at(i / samples)
        y = ground.height_at(p.x, p.z)
        level = y if level is None else min(level, y)
        bed.append((p.x, level, p.z))
    water = mw.sweep(mw.rect(1.15, 0.03), mw.path(*[(x, y + 0.13, z) for x, y, z in bed]),
                     material=mw.material("liquid", tint=pal.water, clarity=0.62), name="water")

    # Bridge, pitched to meet the ground at both ends.
    (ax, az), (bx, bz) = _bridge_end(1.0), _bridge_end(-1.0)
    ha, hb = ground.height_at(ax, az), ground.height_at(bx, bz)
    wood = mw.material("weathered_wood", tint=pal.wood, grime=0.2, seed=seed)
    dark = mw.material("weathered_wood", tint=pal.wood_dark, grime=0.35, seed=seed + 1)
    bridge = (
        _bridge(wood, dark, rng)
        .turn(math.degrees(math.atan2(ha - hb, BRIDGE_LEN)), about="front", around=mw.ORIGIN)
        .turn(-math.degrees(math.atan2(BRIDGE_DIR[1], BRIDGE_DIR[0])), about="up", around=mw.ORIGIN)
        .move(left=BRIDGE_MID[0], up=(ha + hb) / 2.0 + 0.12, front=BRIDGE_MID[1])
    )

    # Boulders fallen from the cliff, some at the water's edge.
    granite = mw.material("granite", tint=pal.stone, grime=0.35, seed=seed)
    boulders = []
    for i, (x, z, w, h, d) in enumerate([
        (-2.3, 1.9, 1.5, 1.0, 1.2), (-3.2, 2.7, 0.8, 0.5, 0.7), (2.9, -0.6, 1.2, 0.8, 1.0),
        (0.9, -2.3, 0.8, 0.55, 0.7), (-0.6, 2.9, 0.6, 0.4, 0.5), (3.8, 3.8, 0.8, 0.5, 0.7),
    ]):
        rock = mw.rock(w, h, d, seed=seed + 11 * i, kind="boulder", budget=250, material=granite,
                       roundness=0.3, name=f"boulder_{i + 1}")
        rock = rock.turn(rng.jitter(0.0, 90.0), about="up").place(
            "bottom", at=mw.Point(x, ground.height_at(x, z) - 0.25 * h, z))
        boulders.append(rock.cover(pal.moss, kind="moss", amount=0.7, within=55.0, seed=seed + i))

    bark = mw.material("bark", tint=pal.bark, seed=seed)
    trees = []
    for i, (x, z, h, tiers) in enumerate([
        (3.3, -3.4, 3.6, 8), (2.7, -2.2, 2.5, 6), (3.9, -1.9, 3.0, 7), (-1.9, -3.9, 2.8, 7),
        (-3.6, -3.4, 2.2, 6), (-3.7, 1.3, 2.6, 6), (-2.0, 3.6, 1.5, 5), (3.8, 0.6, 1.6, 5),
    ]):
        tree = _spruce(pal, bark, h, tiers, f"spruce_{i + 1}", spin=37.0 * i)
        trees.append(tree.place("bottom", at=mw.Point(x, land.height_at(x, z) - 0.08, z)))

    # A fallen spruce trunk on the grass in front, with moss on top and two broken branch stubs.
    long, yaw = 2.8, 30.0
    ends = [(1.3 + sign * 0.5 * long * math.cos(math.radians(yaw)), 3.5 - sign * 0.5 * long * math.sin(math.radians(yaw)))
            for sign in (-1.0, 1.0)]
    h0, h1 = (ground.height_at(x, z) for x, z in ends)
    log = (
        mw.lathe([(0.0, 0.0), (0.21, 0.0), (0.19, 0.7), (0.16, 1.9), (0.13, long), (0.0, long)], sides=10,
                 material=bark, cap_color=pal.wood, name="fallen_log")
        .place("center", at=mw.ORIGIN)
        .turn(-90.0, about="front")
        .displace(0.015, scale=0.3, seed=seed, detail=0.45)
    )
    stubs = [
        mw.rod((x, 0.1, z), (x + 0.06, 0.1 + tall, z - 0.1), 0.03, sides=6, material=bark, name=f"log_stub_{i + 1}")
        for i, (x, z, tall) in enumerate([(-0.5, -0.05, 0.36), (0.45, 0.04, 0.28)])
    ]
    log = log.cover(pal.moss, kind="moss", within=50.0, amount=0.5, grain=0.2, seed=seed)
    log = (
        mw.group("log", log, stubs)
        .turn(math.degrees(math.atan2(h1 - h0, long)), about="front", around=mw.ORIGIN)
        .turn(yaw, about="up", around=mw.ORIGIN)
        .move(left=1.3, up=(h0 + h1) / 2.0 + 0.13, front=3.5)
    )

    # Keep-out shapes for the scatters: tall strips along the stream and the paths. Not in the asset.
    def strip(points: list[tuple[float, float]], width: float) -> mw.Part:
        return mw.sweep(mw.rect(width, 8.0), mw.path(*[(x, 2.0, z) for x, z in points]), color=pal.soil,
                        name="keep_out")

    keep_out = [strip(STREAM, 1.9), strip(path_a, 1.1), strip(path_b, 1.1)]
    solid = [bridge, *boulders, *trees, log, land.part("cliff")]

    # Cobbles on the stream bed: scattered over the ground, kept out of everything but the bed.
    def bank(side: float) -> mw.Part:
        pts = []
        for i in range(samples + 1):
            p, d = line.at(i / samples), line.direction(i / samples)
            pts.append((p.x - side * 3.0 * d[2], 2.0, p.z + side * 3.0 * d[0]))
        return mw.sweep(mw.rect(5.0, 8.0), mw.path(*pts), color=pal.soil, name="keep_out")

    cobble_mat = mw.material("granite", tint=pal.cobble, grime=0.15, seed=seed + 5)
    cobbles = mw.scatter(
        [mw.rock(w, w * 0.7, w * 0.8, seed=seed + 40 + i, kind="cobble", budget=28, material=cobble_mat,
                 name=f"cobble_{i + 1}") for i, w in enumerate((0.46, 0.32, 0.22))],
        over=ground, facing="up", within=40.0, avoid=[bank(1.0), bank(-1.0), bridge], count=28, spacing=0.04,
        scale=(0.7, 1.25), weights=[4.0, 3.0, 2.0], align=0.0, sink=0.18, merge=True, name="cobbles", seed=seed,
    )

    tufts = mw.scatter(
        [_tuft(pal, 0.3, 7, "tuft"), _tuft(pal, 0.2, 5, "tuft_short")],
        over=ground, facing="up", within=28.0, avoid=keep_out + solid, count=110, spacing=0.1,
        scale=(0.8, 1.4), align=0.3, tilt=8.0, sink=0.1, name="tufts", seed=seed + 3,
    )
    ferns = mw.scatter(
        _fern(pal, 0.4, 8, "fern"),
        over=ground, facing="up", within=32.0, avoid=keep_out + solid, count=20, spacing=0.2,
        scale=(0.65, 1.2), align=0.3, tilt=6.0, name="ferns", seed=seed + 1,
    )

    return mw.asset("mountain_stream", land, water, bridge, boulders, trees, log, cobbles, tufts, ferns,
                    palette=pal, budget=40000, style="realistic")
