"""Ruined stone building: two broken walls with an arched window, the stub of a third wall and a pillar, moss and lichen on old stone, fallen blocks and field stones, and a horned animal skeleton on the ground."""

from __future__ import annotations

import math

import meshwright as mw

PAL = mw.palette(
    {
        "stone_cool": "#6f706c",
        "stone_warm": "#9a917e",
        "stone_dark": "#5b5b57",
        "moss": "#4a5f35",
        "moss_dark": "#3c4d2c",
        "lichen": "#aab09a",
        "lichen_rust": "#b0903c",
        "earth": "#57503f",
        "bone": "#d6cdb4",
        "socket": "#2b2620",
    }
)

COURSE = 0.30      # height of one course of blocks
THICK = 0.52       # wall thickness
WIN_X = 0.35       # window centre along the back wall
WIN_R = 0.42       # half the window's width, and the radius of its arch
WIN_SILL = 0.90
WIN_SPRING = 1.80  # height where the arch starts; on a course line, so the arch rests on the blocks below
RING = 0.24        # depth of the arch stones
G = 0.12           # height of the ground's surface; the walls start below it


def _back_top(x: float) -> float:
    """How high the back wall still stands at x. Tallest by the corner, broken down to the right."""
    if x < 0.95:
        return 2.72 - 0.10 * max(0.0, x + 1.2)
    return max(0.62, 2.50 - 1.55 * (x - 0.95))


def _side_top(z: float) -> float:
    """How high the side wall still stands at z (it runs towards the viewer)."""
    return max(0.60, 2.45 - 0.95 * (z - 0.2))


def _window_gap(y0: float, y1: float) -> float:
    """Half-width of the window hole for a course between y0 and y1 (0 where the wall is solid)."""
    if y1 <= WIN_SILL or y0 >= WIN_SPRING + WIN_R + RING:
        return 0.0
    if y1 <= WIN_SPRING:
        return WIN_R
    outer = WIN_R + RING
    dy = min(outer, max(0.0, y1 - WIN_SPRING))
    return math.sqrt(outer * outer - dy * dy)


def _spans(lo: float, hi: float, gap: float, rng: mw.Random, shift: float) -> list[tuple[float, float]]:
    """Cuts the run lo..hi into block lengths, leaving the window hole empty."""
    runs = [(lo, hi)]
    if gap > 0.0:
        runs = [(lo, WIN_X - gap), (WIN_X + gap, hi)]
    out: list[tuple[float, float]] = []
    for a, b in runs:
        x = a
        first = True
        while b - x > 0.02:
            length = rng.uniform(0.52, 0.86)
            if first and shift:
                length *= 0.55
            first = False
            if b - (x + length) < 0.30:
                length = b - x
            out.append((x, x + length))
            x += length
    return out


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    # The stone, ground and bone surfaces are pictures in textures/ beside this script.
    grey = mw.image("old_grey_stone", size=1.0, kind="stone", relief=0.4)
    warm = mw.image("old_warm_stone", size=1.0, kind="stone", relief=0.4)
    stones = [
        mw.material(grey, wear=0.12, grime=0.40, seed=seed),
        mw.material(warm, tint=PAL.stone_warm, wear=0.12, grime=0.40, seed=seed + 1),
        mw.material(grey, tint=PAL.stone_dark, wear=0.10, grime=0.50, seed=seed + 2),
    ]
    mat_bone = mw.material(mw.image("old_bone", size=0.3, kind="stone", relief=0.3), grime=0.35, seed=seed + 5)
    mat_earth = mw.material(mw.image("mossy_ground", size=2.0, kind="ground", relief=0.8), grime=0.3, seed=seed + 6)

    def block(w: float, h: float, d: float, i: int) -> mw.Part:
        b = mw.box(w - 0.014, h - 0.012, d, material=stones[i % 3], bevel=0.016)
        if rng.random() < 0.30:
            b = b.facet(2, depth=0.10, seed=rng.randint(0, 9999))
        return b

    # --- Back wall: runs left-right at the back, with the arched window.
    x_lo, x_hi = -1.75, 2.35
    back: list[mw.Part] = []
    n = 0
    for c in range(10):
        y0, y1 = c * COURSE, (c + 1) * COURSE
        for a, b in _spans(x_lo, x_hi, _window_gap(y0, y1), rng, c % 2):
            mid = (a + b) / 2
            if y1 > _back_top(mid) + rng.uniform(-0.12, 0.12):
                continue
            n += 1
            back.append(
                block(b - a, COURSE, THICK + rng.uniform(-0.03, 0.03), n)
                .place("bottom", at=mw.Point(mid, y0, rng.uniform(-0.012, 0.012)))
            )

    # The window's arch: nine wedge-shaped stones round a half circle, standing a little proud.
    arch: list[mw.Part] = []
    count = 9
    for i in range(count):
        ang = math.radians(180.0 * (i + 0.5) / count)
        r_mid = WIN_R + RING / 2
        width = math.pi * r_mid / count
        stone = (
            mw.box(width + 0.03, RING, THICK + 0.05, material=stones[(i + 1) % 3], taper=(1.22, 1.0), bevel=0.014)
            .turn(math.degrees(ang) - 90.0, about="front")
            .place("center", at=mw.Point(WIN_X + r_mid * math.cos(ang), WIN_SPRING + r_mid * math.sin(ang), 0.0))
        )
        arch.append(stone)
    sill = mw.box(2 * WIN_R + 0.34, 0.12, THICK + 0.10, material=stones[1], bevel=0.016).place(
        "top", at=mw.Point(WIN_X, WIN_SILL + 0.02, 0.0)
    )

    # --- Side wall: from the corner towards the viewer, on the asset's right (viewer's left).
    side: list[mw.Part] = []
    sx = x_lo + THICK / 2
    for c in range(9):
        y0, y1 = c * COURSE, (c + 1) * COURSE
        for a, b in _spans(THICK / 2, 2.55, 0.0, rng, (c + 1) % 2):
            mid = (a + b) / 2
            if y1 > _side_top(mid) + rng.uniform(-0.12, 0.12):
                continue
            n += 1
            side.append(
                block(b - a, COURSE, THICK + rng.uniform(-0.03, 0.03), n)
                .turn(90.0, about="up")
                .place("bottom", at=mw.Point(sx + rng.uniform(-0.012, 0.012), y0, mid))
            )

    # --- What is left of the opposite wall: one or two courses, with a gap where the door was.
    rx = 2.95
    for c in range(3):
        y0, y1 = c * COURSE, (c + 1) * COURSE
        for a, b in _spans(1.45, 3.35, 0.0, rng, c % 2):
            mid = (a + b) / 2
            if 2.05 < mid < 2.75 and c > 0:
                continue  # the doorway
            if y1 > 0.95 - 0.28 * abs(mid - 1.8) + rng.uniform(-0.1, 0.1):
                continue
            n += 1
            side.append(
                block(b - a, COURSE, THICK + rng.uniform(-0.03, 0.03), n)
                .turn(90.0, about="up")
                .place("bottom", at=mw.Point(rx + rng.uniform(-0.012, 0.012), y0, mid))
            )

    # --- A round pillar that held the roof: two drums still standing, one fallen.
    pillar: list[mw.Part] = []
    px, pz = 2.05, 3.05
    for i, (r, h) in enumerate([(0.30, 0.16), (0.23, 0.46), (0.225, 0.42)]):
        y = G - 0.03 + sum(hh for _, hh in [(0.30, 0.16), (0.23, 0.46), (0.225, 0.42)][:i])
        drum = mw.cylinder(r, h - 0.012, sides=14, material=stones[(i + 1) % 3]).smooth(40.0)
        if i == 2:
            drum = drum.facet(2, depth=0.2, seed=seed + 60)
        pillar.append(drum.turn(rng.uniform(0, 40), about="up").place("bottom", at=mw.Point(px + rng.uniform(-0.01, 0.01), y, pz)))
    pillar.append(
        mw.cylinder(0.225, 0.44, sides=14, material=stones[0]).smooth(40.0)
        .turn(90.0, about="front").turn(35.0, about="up")
        .place("bottom", at=mw.Point(1.25, G - 0.05, 3.45))
    )

    walls = (
        mw.merge("walls", [*back, *side, *arch, sill, *pillar])
        .cover(PAL.lichen, kind="lichen", facing="front", within=80.0, amount=0.30, seed=seed + 11)
        .cover(PAL.lichen, kind="lichen", facing="left", within=80.0, amount=0.30, seed=seed + 15)
        .cover(PAL.lichen_rust, kind="lichen", facing="front", within=80.0, amount=0.10, seed=seed + 14)
        .cover(PAL.moss, kind="moss", facing="up", within=55.0, amount=0.65, sheltered=False, seed=seed + 13)
        .stain(PAL.earth, from_ground=0.55, amount=0.55, seed=seed + 16)
    )

    # --- Ground: a low mound of earth, mossy on top, and a few sunken floor slabs.
    edge = []
    for i in range(26):
        ang = 2 * math.pi * i / 26
        r = 3.25 + rng.uniform(-0.28, 0.28) + 0.25 * math.sin(3 * ang + 1.0)
        edge.append((r * math.cos(ang), r * math.sin(ang)))
    ground = (
        mw.extrude(edge, G, material=mat_earth, bevel=0.05, name="ground")
        .turn(-90.0, about="left")
        .place("bottom", at=mw.Point(0.55, 0.0, 1.2))
    )
    slabs: list[mw.Part] = []
    for i, (x, z, w, d, yaw) in enumerate(
        [(-0.55, 0.85, 0.9, 0.7, 4.0), (0.42, 0.78, 0.85, 0.62, -3.0), (-0.48, 1.62, 0.8, 0.72, -5.0), (0.5, 1.5, 0.95, 0.66, 6.0)]
    ):
        slabs.append(
            mw.box(w, 0.09, d, material=stones[i % 3], bevel=0.014)
            .turn(yaw, about="up")
            .turn(rng.uniform(-2.5, 2.5), about="left")
            .place("top", at=mw.Point(x, G + 0.03, z))
        )
    floor = mw.merge("floor_slabs", slabs).cover(PAL.moss, kind="moss", facing="up", within=40.0, amount=0.45, seed=seed + 31)

    # --- Fallen blocks at the broken end of the back wall and in front of it.
    fallen: list[mw.Part] = []
    for i, (x, z, yaw, tilt, w) in enumerate(
        [(2.05, 0.75, 25.0, 12.0, 0.7), (1.55, 1.15, -40.0, -8.0, 0.6), (2.55, 0.25, 70.0, 20.0, 0.55),
         (1.2, 0.62, 10.0, 6.0, 0.5), (2.2, 1.5, -15.0, 30.0, 0.62), (-0.9, 2.35, 55.0, 14.0, 0.58)]
    ):
        fallen.append(
            mw.box(w, COURSE - 0.02, 0.46, material=stones[i % 3], bevel=0.016)
            .facet(3, depth=0.14, seed=seed + 40 + i)
            .turn(tilt, about="front")
            .turn(yaw, about="up")
            .place("bottom", at=mw.Point(x, G - 0.04, z))
        )
    rocks: list[mw.Part] = []
    for i, (x, z, w, h, kind) in enumerate(
        [(2.75, 1.05, 0.55, 0.30, "cobble"), (1.35, 0.95, 0.34, 0.20, "cobble"), (-0.35, 2.95, 0.42, 0.24, "cobble"),
         (0.2, 3.3, 0.62, 0.34, "boulder"), (0.15, 0.62, 0.26, 0.15, "cobble"), (3.35, 1.2, 0.36, 0.2, "cobble"),
         (-1.1, 3.15, 0.9, 0.18, "slab")]
    ):
        rocks.append(
            mw.rock(w, h, seed=seed + 70 + i, kind=kind, sink=0.03, budget=140, material=stones[i % 3], name=f"field_stone_{i + 1}")
            .turn(rng.uniform(0, 360), about="up")
            .place("bottom", at=mw.Point(x, G - 0.03, z))
            .cover(PAL.moss, kind="moss", facing="up", within=55.0, amount=0.5, sheltered=False, seed=seed + 80 + i)
        )
    rubble = mw.merge("fallen_blocks", fallen).cover(PAL.moss, kind="moss", facing="up", within=50.0, amount=0.55, sheltered=False, seed=seed + 41)

    # --- The skeleton: a sheep-sized animal lying where it fell, head towards the viewer's right.
    gy = G + 0.01  # ground level under the bones
    bones: list[mw.Part] = []
    spine_pts = [(-0.30, gy + 0.10, 1.95), (-0.05, gy + 0.17, 2.0), (0.25, gy + 0.19, 2.06), (0.55, gy + 0.15, 2.10), (0.78, gy + 0.08, 2.18)]
    spine = mw.path(*spine_pts)
    bones.append(mw.tube(spine, 0.022, sides=6, material=mat_bone))
    for i in range(11):  # the knobs of the backbone
        t = 0.04 + i * 0.092
        p = spine.at(t)
        bones.append(mw.box(0.035, 0.055, 0.05, material=mat_bone, bevel=0.008).place("bottom", at=mw.Point(p.x, p.y - 0.005, p.z)))
    for i in range(7):  # ribs: arcs from the backbone down to the ground on both sides
        t = 0.30 + i * 0.075
        p = spine.at(t)
        reach = 0.19 - 0.012 * abs(i - 2.5)
        for sgn in (1.0, -1.0):
            if sgn < 0 and i in (1, 5):
                continue  # two ribs are missing on the far side
            rib = mw.arc(
                (p.x, p.y, p.z),
                (p.x + 0.02, p.y - 0.03 + 0.02, p.z + sgn * reach),
                (p.x + 0.05, gy - 0.01, p.z + sgn * reach * 0.82),
            )
            bones.append(mw.tube(rib, 0.011, end_radius=0.007, sides=5, material=mat_bone))
    # Hips and shoulder blade.
    hip = spine.at(0.06)
    bones.append(
        mw.box(0.16, 0.035, 0.24, material=mat_bone, bevel=0.012).turn(18.0, about="front").place("center", at=mw.Point(hip.x, hip.y - 0.02, hip.z))
    )
    sh = spine.at(0.80)
    bones.append(
        mw.box(0.15, 0.02, 0.10, material=mat_bone, taper=(0.5, 0.7), bevel=0.006).turn(80.0, about="left").turn(20.0, about="up").place("bottom", at=mw.Point(sh.x, gy, sh.z + 0.17))
    )
    # Leg bones lying flat, each a long bone and a shorter one with a knee between.
    for (ax, az), (bx, bz), (cx, cz) in [
        ((-0.28, 2.10), (-0.42, 2.36), (-0.22, 2.56)),
        ((-0.30, 1.86), (-0.58, 1.74), (-0.66, 1.98)),
        ((0.60, 2.26), (0.52, 2.52), (0.74, 2.66)),
        ((0.66, 1.98), (0.86, 1.82), (1.10, 1.90)),
    ]:
        for (x0, z0), (x1, z1) in (((ax, az), (bx, bz)), ((bx, bz), (cx, cz))):
            bones.append(mw.rod((x0, gy + 0.018, z0), (x1, gy + 0.018, z1), 0.014, sides=6, material=mat_bone))
            for x, z in ((x0, z0), (x1, z1)):
                bones.append(mw.lathe([(0.0, 0.0), (0.024, 0.016), (0.024, 0.034), (0.0, 0.05)], sides=6, material=mat_bone).place("bottom", at=mw.Point(x, gy - 0.004, z)))
    # Skull, lying upright and turned a little: braincase, long muzzle, eye sockets, curled horns.
    hx, hz, hy = 1.00, 2.28, gy
    yaw = math.radians(24.0)
    fx, fz = math.cos(yaw), math.sin(yaw)      # the way the nose points
    sxx, szz = -math.sin(yaw), math.cos(yaw)   # sideways across the skull

    def at(f: float, up: float, s_: float = 0.0) -> mw.Point:
        return mw.Point(hx + f * fx + s_ * sxx, hy + up, hz + f * fz + s_ * szz)

    mat_dark = mw.material("plaster", tint=PAL.socket, grime=0.8, seed=seed + 7)
    bones.append(
        mw.tube(mw.path(at(-0.13, 0.075), at(-0.04, 0.085), at(0.04, 0.075)), 0.066, end_radius=0.058, sides=10, material=mat_bone).smooth(60.0)
    )
    bones.append(
        mw.tube(mw.path(at(0.02, 0.068), at(0.13, 0.052), at(0.24, 0.036)), 0.050, end_radius=0.024, sides=10, material=mat_bone).smooth(60.0)
    )
    for sgn in (1.0, -1.0):
        # Eye socket: a dark dished disc in a raised bone rim.
        bones.append(mw.rod(at(0.035, 0.088, sgn * 0.040), at(0.035, 0.088, sgn * 0.066), 0.027, sides=10, material=mat_bone))
        bones.append(mw.rod(at(0.035, 0.088, sgn * 0.058), at(0.035, 0.088, sgn * 0.0675), 0.019, sides=10, material=mat_dark))
        # Horn: sweeps back, out and down in a curl.
        horn = mw.path(
            at(-0.06, 0.135, sgn * 0.035), at(-0.13, 0.185, sgn * 0.085), at(-0.20, 0.150, sgn * 0.140),
            at(-0.19, 0.070, sgn * 0.165), at(-0.11, 0.045, sgn * 0.175),
        )
        bones.append(mw.tube(horn, 0.026, end_radius=0.006, sides=7, material=mat_bone))
        # Lower jaw: one bar each side, a little apart from the skull, with a row of teeth.
        j0, j1 = at(0.00, 0.012, sgn * 0.045 + 0.10), at(0.23, 0.012, sgn * 0.018 + 0.13)
        bones.append(mw.rod(j0, j1, 0.011, sides=5, material=mat_bone))
        for k in range(5):
            t = 0.25 + 0.12 * k
            tp = mw.Point(j0.x + (j1.x - j0.x) * t, j0.y + 0.008, j0.z + (j1.z - j0.z) * t)
            bones.append(mw.box(0.012, 0.016, 0.010, material=mat_bone).place("bottom", at=tp))
    for k in range(6):  # upper teeth along the muzzle, towards the viewer
        bones.append(mw.box(0.012, 0.014, 0.010, material=mat_bone).turn(-24.0, about="up").place("top", at=at(0.08 + 0.022 * k, 0.022 - 0.002 * k, 0.034 - 0.002 * k)))
    skeleton = mw.merge("skeleton", bones).detail("fine")

    return mw.asset(
        "stone_ruin",
        walls,
        ground,
        floor,
        rubble,
        mw.group("field_stones", *rocks),
        skeleton,
        budget=20000,
        palette=PAL,
        style="realistic",
        textures=2048,
    )
