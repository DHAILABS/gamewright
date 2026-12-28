# Frozen copy of web/frontend/scripts/assets/watermill.py at 86e9830 (the web session's carousel asset on v2026.12.06.10). Slice 34 tests build this copy; never update it to follow web/.
"""An old watermill beside a stone-lined mill race. The ground floor is stone, the upper storey is half-timbered and the roof is shingle. A wooden trough brings water to a big wheel that turns."""

from __future__ import annotations

import math

import meshwright as mw

PAL = mw.palette(
    {
        "stone": "#8d8a84",
        "stone_warm": "#a39880",
        "stone_dark": "#6a6862",
        "mortar": "#4d4a44",
        "plaster": "#d3c8ad",
        "timber": "#4f3a28",
        "timber_light": "#7a5c3c",
        "wheel_wood": "#8a6b48",
        "new_wood": "#b89868",
        "wet_wood": "#5c4631",
        "shingle": "#6f6558",
        "shingle_dark": "#575048",
        "shingle_grey": "#857c6e",
        "iron": "#3a3d42",
        "glass": "#5d7479",
        "interior": "#2c2823",
        "water": "#41665f",
        "foam": "#c9d6d2",
        "moss": "#4c6332",
        "moss_dark": "#3b4d2a",
        "lichen": "#a8ad93",
        "earth": "#5a4f3c",
        "grass": "#5d6b38",
        "sack": "#b59f73",
        "clay": "#a2583c",
        "shutter": "#3f5a4c",
    }
)

G = 0.45            # height of the ground's top
SLAB_X = 3.7        # half the slab's width
SLAB_Z = 2.7        # half the slab's depth
BX0, BX1 = -3.05, 0.95   # the building's right and left faces (stone storey)
BZ0, BZ1 = -1.85, 1.25   # its back and front faces
WALL_T = 0.24
H1 = 2.24           # stone storey height (7 courses of 0.32)
H_BEAM = 0.20       # the timber ring between the storeys
H2 = 1.40           # upper storey height
JET = 0.10          # how far the upper storey stands out past the stone
RACE_X0, RACE_X1 = 1.20, 2.80    # outer faces of the race's stone lining
LINE_T = 0.25
BED = 0.10          # height of the race's bed
WATER = 0.37        # height of the water's surface in the race
WHEEL_X = 2.0
WHEEL_Z = -0.30
WHEEL_R = 1.50
WHEEL_Y = G + 1.43
WHEEL_W = 0.80
TURN_SECONDS = 10.0


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)

    grey = mw.image("old_grey_stone", size=1.0, kind="stone", relief=0.4)
    warm = mw.image("old_warm_stone", size=1.0, kind="stone", relief=0.4)
    m_stone = mw.material(grey, tint=PAL.stone, wear=0.15, grime=0.40, seed=seed)
    m_stone_warm = mw.material(warm, tint=PAL.stone_warm, wear=0.15, grime=0.40, seed=seed + 1)
    m_stone_dark = mw.material(grey, tint=PAL.stone_dark, wear=0.10, grime=0.50, seed=seed + 2)
    m_timber = mw.material("oak", tint=PAL.timber, wear=0.35, grime=0.35, seed=seed + 3)
    m_timber_light = mw.material("weathered_wood", tint=PAL.timber_light, wear=0.3, grime=0.3, seed=seed + 4)
    m_wheel = mw.material("weathered_wood", tint=PAL.wheel_wood, wear=0.4, grime=0.45, seed=seed + 5)
    m_new_wood = mw.material("pine", tint=PAL.new_wood, wear=0.15, grime=0.15, seed=seed + 15)
    m_wet = mw.material("oak", tint=PAL.wet_wood, wear=0.3, grime=0.5, seed=seed + 6)
    m_plaster = mw.material("plaster", tint=PAL.plaster, wear=0.2, grime=0.35, seed=seed + 7)
    m_iron = mw.material("cast_iron", coating="rust", wear=0.45, grime=0.3, seed=seed + 8)
    m_glass = mw.material("glass", tint=PAL.glass, clarity=0.35)
    m_water = mw.material("liquid", tint=PAL.water, clarity=0.6)
    m_earth = mw.material("soil", tint=PAL.earth, grime=0.3, seed=seed + 9)
    m_dark = mw.material("plaster", tint=PAL.interior, grime=0.6, seed=seed + 10)
    m_sack = mw.material("burlap", tint=PAL.sack, wear=0.2, grime=0.3, seed=seed + 11)
    m_clay = mw.material("terracotta", tint=PAL.clay, wear=0.2, grime=0.4, seed=seed + 12)
    m_shutter = mw.material("pine", coating="paint", coating_tint=PAL.shutter, wear=0.55, grime=0.3, seed=seed + 13)
    m_shingle = mw.material("weathered_wood", tint=PAL.shingle, wear=0.3, grime=0.35, seed=seed + 14)

    # ------------------------------------------------------------------ ground and mill race
    # One piece of ground with the race cut through it from back to front.
    profile = [
        (-SLAB_X, 0.0), (SLAB_X, 0.0), (SLAB_X, G), (RACE_X1 - 0.05, G), (RACE_X1 - 0.05, BED),
        (RACE_X0 + 0.05, BED), (RACE_X0 + 0.05, G), (-SLAB_X, G),
    ]
    ground = (
        mw.extrude(profile, 2 * SLAB_Z, material=m_earth, name="ground")
        .place("bottom", at=mw.Point(0.0, 0.0, 0.0))
        .cover(PAL.grass, kind="moss", facing="up", within=30.0, amount=0.7, sheltered=False, seed=seed + 20)
    )

    def lining(x_face: float, inward: int, name: str) -> mw.Group:
        # A coursed stone face on one side of the race; `inward` is +1 when it faces left (+X).
        xc = x_face + inward * LINE_T / 2
        z_a, z_b = (SLAB_Z - 0.004, -SLAB_Z + 0.004) if inward > 0 else (-SLAB_Z + 0.004, SLAB_Z - 0.004)
        return mw.blocks(
            (xc, BED - 0.02, z_a), (xc, BED - 0.02, z_b), G - BED + 0.02,
            courses=1, depth=LINE_T, material=m_stone, shades=[PAL.stone, PAL.stone_dark, PAL.stone_warm],
            block_length=(0.6, 1.0), joint=0.014, chip=0.012, seed=seed + (21 if inward > 0 else 22), name=name,
        )

    race_near = lining(RACE_X0, +1, "race_wall_near")
    race_far = lining(RACE_X1, -1, "race_wall_far")

    # Kerb stones on top of both linings, standing a little above the ground.
    kerbs: list[mw.Part] = []
    for xc, sd in ((RACE_X0 + LINE_T / 2 - 0.02, 31), (RACE_X1 - LINE_T / 2 + 0.02, 32)):
        krng = mw.Random(seed + sd)
        z = -SLAB_Z
        i = 0
        while z < SLAB_Z - 0.01:
            length = krng.uniform(0.55, 0.9)
            if SLAB_Z - (z + length) < 0.35:
                length = SLAB_Z - z
            kerbs.append(
                mw.box(LINE_T + 0.10 + krng.uniform(-0.02, 0.02), 0.13, length - 0.016,
                       material=(m_stone, m_stone_warm, m_stone_dark)[i % 3], bevel=0.018)
                .place("bottom", at=mw.Point(xc, G - 0.03, z + length / 2))
            )
            z += length
            i += 1
    kerb = mw.merge("race_kerb", kerbs)

    race_bed = mw.box(RACE_X1 - RACE_X0 - 2 * LINE_T + 0.04, 0.06, 2 * SLAB_Z - 0.02, material=m_stone_dark, name="race_bed").place(
        "bottom", at=mw.Point(WHEEL_X, BED - 0.02, 0.0)
    )
    water = mw.box(RACE_X1 - RACE_X0 - 2 * LINE_T + 0.03, WATER - BED - 0.03, 2 * SLAB_Z - 0.03, material=m_water, name="race_water").place(
        "top", at=mw.Point(WHEEL_X, WATER, 0.0)
    )

    race_stone = (
        mw.group("race_stone", race_near, race_far, kerb)
        .cover(PAL.moss, kind="moss", facing="up", within=60.0, amount=0.6, sheltered=False, seed=seed + 33)
        .cover(PAL.moss_dark, kind="moss", facing="left", within=70.0, amount=0.5, sheltered=False, seed=seed + 34)
        .cover(PAL.moss_dark, kind="moss", facing="right", within=70.0, amount=0.5, sheltered=False, seed=seed + 35)
    )

    # ------------------------------------------------------------------ stone storey
    shades = [PAL.stone, PAL.stone_warm, PAL.stone_dark, PAL.stone]
    courses = [mw.course(0.32, stand_out=0.03)] + [0.32] * 6
    zc_f, zc_b = BZ1 - WALL_T / 2, BZ0 + WALL_T / 2
    xc_l, xc_r = BX1 - WALL_T / 2, BX0 + WALL_T / 2
    door_x = -2.10
    win_x = -0.25
    door_op = mw.opening(door_x - BX0 - 0.005, 0.96, 1.92, name="door")
    win_f = mw.opening(win_x - BX0 - 0.005, 0.80, 0.96, sill=0.96, name="win_front")
    win_b = mw.opening(BX1 - 0.005 - (-1.0), 0.80, 0.96, sill=0.96, name="win_back")
    kw = dict(courses=courses, depth=WALL_T, material=m_stone, shades=shades, block_length=(0.5, 0.9),
              joint=0.016, chip=0.016)
    wall_front = mw.blocks((BX0 + 0.005, G, zc_f), (BX1 - 0.005, G, zc_f), H1, openings=[door_op, win_f], seed=seed + 41, name="stone_front", **kw)
    wall_back = mw.blocks((BX1 - 0.005, G, zc_b), (BX0 + 0.005, G, zc_b), H1, openings=[win_b], seed=seed + 42, name="stone_back", **kw)
    wall_left = mw.blocks((xc_l, G, BZ1 - 0.004), (xc_l, G, BZ0 + 0.004), H1, seed=seed + 43, name="stone_left", **kw)
    wall_right = mw.blocks((xc_r, G, BZ0 + 0.004), (xc_r, G, BZ1 - 0.004), H1, seed=seed + 44, name="stone_right", **kw)
    stone_walls = (
        mw.group("stone_walls", wall_front, wall_back, wall_left, wall_right)
        .cover(PAL.moss, kind="moss", facing="left", within=75.0, amount=0.35, seed=seed + 45)
        .cover(PAL.lichen, kind="lichen", facing="front", within=80.0, amount=0.2, seed=seed + 46)
        .stain(PAL.earth, from_ground=G + 0.5, amount=0.55, seed=seed + 47)
    )

    y_top1 = G + H1

    # ------------------------------------------------------------------ upper storey
    ux0, ux1 = BX0 - JET, BX1 + JET
    uz0, uz1 = BZ0 - JET, BZ1 + JET
    y_u = y_top1 + H_BEAM
    ut = 0.22
    rb_w = 0.26
    ring_beam = mw.merge(
        "ring_beam",
        *[mw.box(ux1 - ux0 + 0.06, H_BEAM, rb_w, material=m_timber, bevel=0.012).place(
            "bottom", at=mw.Point((ux0 + ux1) / 2, y_top1, z)) for z in (uz1 + 0.03 - rb_w / 2, uz0 - 0.03 + rb_w / 2)],
        *[mw.box(rb_w, H_BEAM - 0.006, uz1 - uz0 + 0.05, material=m_timber, bevel=0.012).place(
            "bottom", at=mw.Point(x, y_top1, (uz0 + uz1) / 2)) for x in (ux1 + 0.027 - rb_w / 2, ux0 - 0.027 + rb_w / 2)],
    )
    uw_f = [mw.opening(1.15, 0.62, 0.74, sill=0.36, name="uf1"), mw.opening(3.05, 0.62, 0.74, sill=0.36, name="uf2")]
    uw_b = [mw.opening(2.1, 0.62, 0.74, sill=0.36, name="ub1")]
    up_front = mw.wall((ux0, y_u, uz1 - ut / 2), (ux1, y_u, uz1 - ut / 2), height=H2, thickness=ut, material=m_plaster, openings=uw_f, name="plaster_front")
    up_back = mw.wall((ux1, y_u, uz0 + ut / 2), (ux0, y_u, uz0 + ut / 2), height=H2, thickness=ut, material=m_plaster, openings=uw_b, name="plaster_back")
    up_left = mw.wall((ux1 - ut / 2, y_u, uz1 - ut), (ux1 - ut / 2, y_u, uz0 + ut), height=H2, thickness=ut, material=m_plaster, name="plaster_left")
    up_right = mw.wall((ux0 + ut / 2, y_u, uz0 + ut), (ux0 + ut / 2, y_u, uz1 - ut), height=H2, thickness=ut, material=m_plaster, name="plaster_right")
    upper = mw.group("upper_walls", up_front, up_back, up_left, up_right)

    roof = mw.roof(
        upper, pitch=44.0, thickness=0.07, material=m_shingle, overhang=0.34, eaves=0.36, ridge="left",
        courses=11, colors=[PAL.shingle, PAL.shingle_dark, PAL.shingle_grey], jitter=0.012,
        gables=PAL.plaster, seed=seed + 51, name="roof",
    )
    ridge_c = roof.ridge_point("center")
    # A board under each eave, at the tip of the lowest course.
    eave_f = roof.part("roof_front_1").at("bottom_front")
    eave_b = roof.part("roof_back_1").at("bottom_back")
    eaves: list[mw.Part] = [
        mw.box(ux1 - ux0 + 0.60, 0.13, 0.035, material=m_timber, bevel=0.006).place("top_front", at=eave_f.move(up=0.05, back=0.01)),
        mw.box(ux1 - ux0 + 0.60, 0.13, 0.035, material=m_timber, bevel=0.006).place("top_back", at=eave_b.move(up=0.05, front=0.01)),
    ]
    # Rafter tails under the eaves, from the wall plate out to the eave board.
    for k in range(8):
        x = ux0 + 0.12 + k * (ux1 - ux0 - 0.24) / 7
        for zf, sg in ((uz1, 1), (uz0, -1)):
            eaves.append(
                mw.box(0.08, 0.11, 0.56, material=m_timber, bevel=0.006)
                .turn(sg * 44.0, about="left")
                .place("center", at=mw.Point(x, y_u + H2 - 0.215, zf + sg * 0.15))
            )
    fascia = mw.merge("eave_boards", eaves)
    ridge_cap = mw.box(ux1 - ux0 + 0.72, 0.07, 0.20, material=m_timber, bevel=0.01, name="ridge_cap").place(
        "center", at=mw.Point(ridge_c.x, ridge_c.y + 0.0, ridge_c.z)
    )

    # Timber frame laid over the plaster.
    P = 0.035  # how far the timbers stand proud of the plaster
    frame: list[mw.Part] = []

    def beam_x(x_a: float, x_b: float, y: float, z_face: float, h: float = 0.16) -> mw.Part:
        s = 1 if z_face > 0 else -1
        return mw.box(abs(x_b - x_a), h, 0.10, material=m_timber, bevel=0.008).place(
            "center", at=mw.Point((x_a + x_b) / 2, y, z_face + s * (P - 0.05)))

    def post_fb(x: float, z_face: float, y0: float, y1: float, w: float = 0.15) -> mw.Part:
        s = 1 if z_face > 0 else -1
        return mw.box(w, y1 - y0, 0.10, material=m_timber, bevel=0.008).place(
            "bottom", at=mw.Point(x, y0, z_face + s * (P - 0.05)))

    def post_side(z: float, x_face: float, y0: float, y1: float, w: float = 0.15) -> mw.Part:
        s = 1 if x_face > 0 else -1
        return mw.box(0.10, y1 - y0, w, material=m_timber, bevel=0.008).place(
            "bottom", at=mw.Point(x_face + s * (P - 0.05), y0, z))

    def brace_fb(x_low: float, x_high: float, z_face: float) -> mw.Part:
        s = 1 if z_face > 0 else -1
        y0, y1 = y_u + 0.10, y_u + H2 - 0.10
        length = math.hypot(x_high - x_low, y1 - y0)
        ang = math.degrees(math.atan2(x_high - x_low, y1 - y0))
        return (
            mw.box(0.12, length, 0.08, material=m_timber, bevel=0.006)
            .turn(-ang, about="front")
            .place("center", at=mw.Point((x_low + x_high) / 2, (y0 + y1) / 2, z_face + s * (P - 0.045)))
        )

    def brace_side(z_low: float, z_high: float, x_face: float) -> mw.Part:
        s = 1 if x_face > 0 else -1
        y0, y1 = y_u + 0.10, y_u + H2 - 0.10
        length = math.hypot(z_high - z_low, y1 - y0)
        ang = math.degrees(math.atan2(z_high - z_low, y1 - y0))
        return (
            mw.box(0.08, length, 0.12, material=m_timber, bevel=0.006)
            .turn(ang, about="left")
            .place("center", at=mw.Point(x_face + s * (P - 0.045), (y0 + y1) / 2, (z_low + z_high) / 2))
        )

    y_plate = y_u + H2 - 0.08
    y_sill = y_u + 0.08
    for zf, ops in ((uz1, uw_f), (uz0, uw_b)):
        frame.append(beam_x(ux0, ux1, y_plate, zf))
        frame.append(beam_x(ux0, ux1, y_sill, zf))
        for x in (ux0 + 0.09 - P - 0.004, ux1 - 0.09 + P + 0.004):
            frame.append(post_fb(x, zf, y_u, y_u + H2, 0.18))
        xs = [ux0 + o.at if zf > 0 else ux1 - o.at for o in ops]
        for x in xs:
            for dx in (-0.39, 0.39):
                frame.append(post_fb(x + dx, zf, y_u + 0.16, y_u + H2 - 0.16, 0.13))
            frame.append(beam_x(x - 0.39, x + 0.39, y_u + 0.36 - 0.06, zf, 0.11))
            frame.append(beam_x(x - 0.39, x + 0.39, y_u + 0.36 + 0.74 + 0.06, zf, 0.11))
        frame.append(brace_fb(ux0 + 0.62, ux0 + 0.20, zf))
        frame.append(brace_fb(ux1 - 0.62, ux1 - 0.20, zf))
        if len(xs) == 2:
            frame.append(post_fb((xs[0] + xs[1]) / 2, zf, y_u + 0.16, y_u + H2 - 0.16, 0.14))
        else:
            frame.append(post_fb(xs[0] - 1.05, zf, y_u + 0.16, y_u + H2 - 0.16, 0.14))
            frame.append(post_fb(xs[0] + 1.05, zf, y_u + 0.16, y_u + H2 - 0.16, 0.14))
    zmid = (uz0 + uz1) / 2
    for xf in (ux1, ux0):
        s = 1 if xf > 0 else -1
        for y in (y_plate, y_sill):
            frame.append(mw.box(0.10, 0.16, uz1 - uz0, material=m_timber, bevel=0.008).place(
                "center", at=mw.Point(xf + s * (P - 0.05), y, zmid)))
        for z in (uz0 + 0.09 - P + 0.004, uz1 - 0.09 + P - 0.004):
            frame.append(post_side(z, xf, y_u, y_u + H2, 0.18))
        for z in (zmid - 0.62, zmid + 0.62):
            frame.append(post_side(z, xf, y_u + 0.16, y_u + H2 - 0.16, 0.14))
        frame.append(brace_side(uz0 + 0.20 + 0.42, uz0 + 0.20, xf))
        frame.append(brace_side(uz1 - 0.20 - 0.42, uz1 - 0.20, xf))
        # The gable: a king post, a collar beam and two struts.
        gy0 = y_u + H2
        rise = ridge_c.y - 0.07 - gy0
        frame.append(post_side(zmid, xf, gy0, gy0 + rise - 0.12, 0.16))
        cy = gy0 + rise * 0.50
        half = (uz1 - uz0) / 2 * (1 - 0.50) - 0.04
        frame.append(mw.box(0.10, 0.13, 2 * half, material=m_timber, bevel=0.008).place(
            "center", at=mw.Point(xf + s * (P - 0.05), cy, zmid)))
        for sg in (-1, 1):
            frame.append(post_side(zmid + sg * 0.70, xf, gy0, cy, 0.12))
    timber_frame = mw.merge("timber_frame", frame)

    # ------------------------------------------------------------------ door, windows, shutters
    def plank_door() -> mw.Group:
        zd = BZ1 - 0.13
        planks = []
        n = 5
        w = 0.96 / n
        for i in range(n):
            planks.append(
                mw.box(w - 0.008, 1.90, 0.05, material=m_timber_light, bevel=0.006)
                .place("bottom", at=mw.Point(door_x - 0.48 + w * (i + 0.5), G - 0.01, zd + rng.uniform(-0.003, 0.003)))
            )
        leaf = mw.merge("door_leaf", planks)
        iron = []
        for y in (G + 0.38, G + 1.56):
            iron.append(mw.box(0.80, 0.07, 0.014, material=m_iron, bevel=0.003).place("back", at=mw.Point(door_x - 0.06, y, zd + 0.024)))
            for k in range(4):
                iron.append(mw.cylinder(0.013, 0.012, sides=6, material=m_iron).turn(90, about="left").place(
                    "back", at=mw.Point(door_x - 0.40 + 0.2 * k, y, zd + 0.037)))
        ring_p = mw.ring(mw.Point(door_x + 0.34, G + 0.98, zd + 0.045), 0.055, about="front")
        iron.append(mw.tube(ring_p, 0.009, sides=6, material=m_iron))
        iron.append(mw.box(0.05, 0.05, 0.03, material=m_iron, bevel=0.004).place("back", at=mw.Point(door_x + 0.34, G + 1.035, zd + 0.024)))
        return mw.group("door", leaf, mw.merge("door_iron", iron))

    door = plank_door()
    trim: list[mw.Part] = []
    for sg in (-1, 1):
        trim.append(mw.box(0.09, 1.93, 0.16, material=m_timber, bevel=0.008).place(
            "bottom", at=mw.Point(door_x + sg * 0.47, G - 0.01, BZ1 - 0.13)))
    # Door lintel and step.
    trim.append(mw.box(1.36, 0.20, WALL_T + 0.06, material=m_timber, bevel=0.012).place(
        "bottom", at=mw.Point(door_x, G + 1.92, zc_f + 0.02)))
    step = mw.box(1.30, 0.14, 0.50, material=m_stone_warm, bevel=0.02, name="door_step").place(
        "bottom_back", at=mw.Point(door_x, G - 0.02, BZ1 - 0.02))

    glass_parts: list[mw.Part] = []
    dark: list[mw.Part] = []  # a dark panel behind each window, so the glass shows a dim room
    shutters: list[mw.Part] = []

    def window(cx: float, y0: float, w: float, h: float, z_face: float, depth: float, *, stone: bool, shut: bool) -> None:
        # A window in a wall that faces front (z_face > 0) or back: frame, glazing bars, glass, sill.
        s = 1 if z_face > 0 else -1
        zf = z_face - s * depth * 0.45
        fw = 0.06
        for dx in (-(w - fw) / 2, (w - fw) / 2):
            trim.append(mw.box(fw, h, 0.08, material=m_timber_light, bevel=0.006).place("bottom", at=mw.Point(cx + dx, y0, zf)))
        for yy in (y0 + fw / 2, y0 + h - fw / 2):
            trim.append(mw.box(w - 2 * fw, fw, 0.08, material=m_timber_light, bevel=0.006).place("center", at=mw.Point(cx, yy, zf)))
        trim.append(mw.box(0.03, h - 2 * fw, 0.04, material=m_timber_light).place("bottom", at=mw.Point(cx, y0 + fw, zf)))
        trim.append(mw.box(w - 2 * fw, 0.03, 0.04, material=m_timber_light).place("center", at=mw.Point(cx, y0 + h * 0.55, zf)))
        glass_parts.append(mw.box(w - 2 * fw + 0.01, h - 2 * fw + 0.01, 0.008, material=m_glass).place(
            "bottom", at=mw.Point(cx, y0 + fw - 0.005, zf - s * 0.01)))
        dark.append(mw.box(w + 0.16, h + 0.16, 0.02, material=m_dark).place(
            "center", at=mw.Point(cx, y0 + h / 2, z_face - s * (depth + 0.009))))
        if stone:
            trim.append(mw.box(w + 0.30, 0.10, depth + 0.10, material=m_stone_warm, bevel=0.016).place(
                "top", at=mw.Point(cx, y0 + 0.005, z_face - s * depth / 2 + s * 0.03)))
            trim.append(mw.box(w + 0.36, 0.18, depth + 0.05, material=m_timber, bevel=0.012).place(
                "bottom", at=mw.Point(cx, y0 + h + 0.004, z_face - s * depth / 2 + s * 0.015)))
        else:
            trim.append(mw.box(w + 0.10, 0.045, 0.14, material=m_timber_light, bevel=0.006).place(
                "top", at=mw.Point(cx, y0 + 0.01, z_face + s * 0.03)))
        if shut:
            for sg in (-1, 1):
                sw = w / 2 + 0.02
                x_c = cx + sg * (w / 2 + sw / 2 + 0.07)
                zz = z_face + s * (P + 0.013)
                for k in range(3):
                    shutters.append(mw.box(sw / 3 - 0.006, h + 0.04, 0.028, material=m_shutter, bevel=0.004).place(
                        "bottom", at=mw.Point(x_c + (k - 1) * sw / 3, y0 - 0.02, zz)))
                for yy in (y0 + 0.12, y0 + h - 0.12):
                    shutters.append(mw.box(sw - 0.03, 0.05, 0.016, material=m_shutter, bevel=0.003).place(
                        "center", at=mw.Point(x_c, yy, zz + s * 0.02)))

    window(win_x, G + 0.96, 0.80, 0.96, BZ1, WALL_T, stone=True, shut=False)
    window(-1.0, G + 0.96, 0.80, 0.96, BZ0, WALL_T, stone=True, shut=False)
    for o in uw_f:
        window(ux0 + o.at, y_u + 0.36, 0.62, 0.74, uz1, ut, stone=False, shut=True)
    window(ux1 - uw_b[0].at, y_u + 0.36, 0.62, 0.74, uz0, ut, stone=False, shut=True)
    dark.append(mw.box(1.10, 2.0, 0.02, material=m_dark).place("bottom", at=mw.Point(door_x, G - 0.01, BZ1 - WALL_T - 0.009)))
    window_trim = mw.merge("window_trim", trim)
    glass = mw.merge("window_glass", glass_parts)
    interior = mw.merge("window_dark", dark)
    shutter_part = mw.merge("shutters", shutters)

    # ------------------------------------------------------------------ chimney (outside, on the right gable wall)
    ch_x = BX0 - 0.26
    ch: list[mw.Part] = []
    stack_top = ridge_c.y + 0.62
    crng = mw.Random(seed + 60)
    y = G - 0.02
    k = 0
    while y < stack_top - 0.05:
        hgt = min(0.32, stack_top - y)
        # Wide breast below, a sloped shoulder, then the narrow stack.
        if y < G + 2.8:
            wz, wx = 1.30, 0.62
        elif y < G + 3.4:
            f = (y - (G + 2.8)) / 0.6
            wz, wx = 1.30 - 0.56 * f, 0.62 - 0.06 * f
        else:
            wz, wx = 0.72, 0.56
        ch.append(
            mw.box(wx + crng.uniform(-0.012, 0.012), hgt - 0.012, wz + crng.uniform(-0.015, 0.015),
                   material=(m_stone, m_stone_warm, m_stone_dark, m_stone)[k % 4], bevel=0.018)
            .place("bottom", at=mw.Point(ch_x, y, zmid))
        )
        # A mortar core behind the joints.
        y += hgt
        k += 1
    ch.append(mw.box(0.50, stack_top - G, 0.66, material=m_dark).place("bottom", at=mw.Point(ch_x, G - 0.02, zmid)))
    ch.append(mw.box(0.70, 0.11, 0.86, material=m_stone_dark, bevel=0.02).place("bottom", at=mw.Point(ch_x, stack_top - 0.01, zmid)))
    chimney = (
        mw.merge("chimney", ch)
        .cover(PAL.lichen, kind="lichen", facing="right", within=80.0, amount=0.25, seed=seed + 61)
        .stain(PAL.earth, from_ground=G + 0.45, amount=0.5, seed=seed + 62)
    )
    pots = []
    for dz in (-0.18, 0.18):
        pots.append(mw.lathe([(0.10, 0.0), (0.085, 0.22), (0.10, 0.25), (0.10, 0.28)], sides=10, wall=0.015, material=m_clay).place(
            "bottom", at=mw.Point(ch_x, stack_top + 0.09, zmid + dz)))
    chimney_pots = mw.merge("chimney_pots", pots)

    # ------------------------------------------------------------------ the water wheel (on a bone, turned by the clip)
    hub = mw.Point(WHEEL_X, WHEEL_Y, WHEEL_Z)
    wheel_bone = mw.bone("wheel", hub, (WHEEL_X + 0.5, WHEEL_Y, WHEEL_Z))
    rig = mw.skeleton("mill_rig", wheel_bone, root=wheel_bone)

    wp: list[mw.Part] = []
    wg: list[mw.Group] = []
    rim_x = WHEEL_W / 2 - 0.045
    for sg in (-1, 1):
        ring = mw.ring(mw.Point(WHEEL_X + sg * rim_x, WHEEL_Y, WHEEL_Z), WHEEL_R - 0.17, about="left")
        wp.append(mw.sweep(mw.rect(0.34, 0.075), ring, material=m_wheel))
    n_spoke = 8
    for sg in (-1, 1):
        spoke = mw.box(0.07, WHEEL_R - 0.28, 0.11, material=m_wheel, bevel=0.008, name=f"spoke_{"ab"[(sg + 1) // 2]}").place(
            "bottom", at=mw.Point(WHEEL_X + sg * (rim_x - 0.0), WHEEL_Y + 0.10, WHEEL_Z))
        wg.append(spoke.around(n_spoke, about="left", at=hub, start=22.5, name=f"spokes_{"ab"[(sg + 1) // 2]}"))
    n_pad = 24
    # Bucket boards: each leans back from the radius, so the bucket holds water on the way down.
    pad = (
        mw.box(WHEEL_W - 0.10, 0.36, 0.035, material=m_wet, bevel=0.005, name="bucket")
        .turn(-28.0, about="left")
        .place("center", at=mw.Point(WHEEL_X, WHEEL_Y + WHEEL_R - 0.17, WHEEL_Z))
    )
    wg.append(pad.around(n_pad, about="left", at=hub, name="buckets").without("bucket_4").without("bucket_5"))
    # The sole: boards closing the buckets on the inside.
    sole_r = WHEEL_R - 0.335
    sole = mw.box(WHEEL_W - 0.10, 0.03, 2 * sole_r * math.tan(math.pi / n_pad) + 0.004, material=m_wet, name="sole_board").place(
        "center", at=mw.Point(WHEEL_X, WHEEL_Y + sole_r, WHEEL_Z))
    wg.append(sole.around(n_pad, about="left", at=hub, start=7.5, name="sole"))
    # Two newer, paler bucket boards and an iron splint on one spoke: repairs, and they show the wheel turning.
    for k in (3, 4):
        wp.append(
            mw.box(WHEEL_W - 0.09, 0.368, 0.041, material=m_new_wood, bevel=0.005)
            .turn(-28.0, about="left")
            .place("center", at=mw.Point(WHEEL_X, WHEEL_Y + WHEEL_R - 0.17, WHEEL_Z))
            .turn(15.0 * k, about="left", around=hub)
        )
    wheel_wood = mw.group("water_wheel", mw.merge("wheel_rims", wp), *wg).on(wheel_bone)

    wi: list[mw.Part] = []
    hub_drum = mw.cylinder(0.21, WHEEL_W + 0.10, sides=16, material=m_wheel, name="wheel_hub").turn(90, about="front").place("center", at=hub).on(wheel_bone)
    for dx in (-0.36, 0.36, 0.0):
        wi.append(mw.cylinder(0.222, 0.05, sides=16, material=m_iron).turn(90, about="front").place(
            "center", at=mw.Point(WHEEL_X + dx, WHEEL_Y, WHEEL_Z)))
    # Square-headed bolts on one spoke in two: they show that the wheel turns.
    for sg in (-1, 1):
        bolt = mw.box(0.03, 0.045, 0.045, material=m_iron, bevel=0.005).place(
            "center", at=mw.Point(WHEEL_X + sg * (rim_x + 0.045), WHEEL_Y + WHEEL_R - 0.17, WHEEL_Z))
        wi.extend(bolt.around(n_spoke, about="left", at=hub, start=22.5).parts)
    for sg in (-1, 1):
        for dy in (0.55, 0.80):
            wi.append(
                mw.box(0.084, 0.05, 0.124, material=m_iron, bevel=0.004)
                .place("center", at=mw.Point(WHEEL_X + sg * rim_x, WHEEL_Y + dy, WHEEL_Z))
                .turn(22.5 + 45.0 * 6, about="left", around=hub)
            )
    wheel_iron = mw.merge("wheel_iron", wi).on(wheel_bone)
    axle_x0, axle_x1 = BX1 - 0.20, RACE_X1 + 0.44
    axle = mw.rod((axle_x0, WHEEL_Y, WHEEL_Z), (axle_x1, WHEEL_Y, WHEEL_Z), 0.085, sides=8, material=m_timber, name="axle").on(wheel_bone)

    # Fixed bearings: a stone-and-timber block on the far bank and a timber plate on the wall.
    bx = RACE_X1 + 0.22
    footing = mw.box(0.50, 0.30, 1.40, material=m_stone_warm, bevel=0.025, name="bearing_footing").place(
        "bottom", at=mw.Point(bx, G - 0.03, WHEEL_Z))
    footing = footing.cover(PAL.moss, kind="moss", facing="up", within=70.0, amount=0.45, sheltered=False, seed=seed + 72).stain(
        PAL.earth, from_ground=G + 0.2, amount=0.5, seed=seed + 73)
    bearing: list[mw.Part] = []
    block_y = WHEEL_Y - 0.03
    for sg in (-1, 1):
        bearing.append(mw.rod((bx, G + 0.22, WHEEL_Z + sg * 0.55), (bx, block_y - 0.02, WHEEL_Z + sg * 0.14), 0.075, sides=4, material=m_timber))
    bearing.append(mw.box(0.20, 0.10, 0.78, material=m_timber, bevel=0.01).place("center", at=mw.Point(bx, G + 0.72, WHEEL_Z)))
    bearing.append(mw.box(0.30, 0.26, 0.50, material=m_timber, bevel=0.014).place("center", at=mw.Point(bx, block_y, WHEEL_Z)))
    bearing.append(mw.box(0.08, 0.03, 0.54, material=m_iron, bevel=0.004).place("bottom", at=mw.Point(bx, block_y + 0.128, WHEEL_Z)))
    for sg in (-1, 1):
        bearing.append(mw.box(0.08, 0.20, 0.025, material=m_iron, bevel=0.004).place(
            "top", at=mw.Point(bx, block_y + 0.15, WHEEL_Z + sg * 0.262)))
    bearing.append(mw.box(0.09, 0.56, 0.56, material=m_timber, bevel=0.012).place(
        "center", at=mw.Point(BX1 + 0.035, WHEEL_Y, WHEEL_Z)))
    bearings = mw.merge("bearings", bearing)

    # ------------------------------------------------------------------ launder (the trough that feeds the wheel)
    l_y = WHEEL_Y + WHEEL_R + 0.10       # underside of the trough
    l_z0, l_z1 = -SLAB_Z + 0.02, WHEEL_Z - 0.18
    l_len = l_z1 - l_z0
    l_zc = (l_z0 + l_z1) / 2
    lw = 0.56
    la: list[mw.Part] = []
    la.append(mw.box(lw, 0.04, l_len, material=m_wet).place("bottom", at=mw.Point(WHEEL_X, l_y, l_zc)))
    for sg in (-1, 1):
        la.append(mw.box(0.04, 0.26, l_len, material=m_timber_light, bevel=0.006).place(
            "bottom", at=mw.Point(WHEEL_X + sg * (lw / 2 + 0.02), l_y - 0.03, l_zc)))
    la.append(mw.box(lw, 0.22, 0.035, material=m_timber_light).place("bottom", at=mw.Point(WHEEL_X, l_y, l_z0 + 0.018)))
    # Cross ties over the trough.
    for z in (l_z0 + 0.25, l_zc, l_z1 - 0.12):
        la.append(mw.box(lw + 0.20, 0.05, 0.07, material=m_timber, bevel=0.006).place("bottom", at=mw.Point(WHEEL_X, l_y + 0.225, z)))
    # Two trestles standing on the kerbs, legs splayed, with a cross beam and braces.
    for z in (l_z0 + 0.30, l_z1 - 0.75):
        la.append(mw.box(1.75, 0.13, 0.13, material=m_timber, bevel=0.01).place("top", at=mw.Point(WHEEL_X, l_y - 0.03, z)))
        for sg in (-1, 1):
            foot = (RACE_X0 + 0.13) if sg < 0 else (RACE_X1 - 0.13)
            top_x = WHEEL_X + sg * 0.52
            la.append(mw.rod((foot, G + 0.08, z), (top_x, l_y - 0.10, z), 0.065, sides=6, material=m_timber))
            la.append(mw.rod((WHEEL_X - sg * 0.55, l_y - 0.12, z), (foot + (top_x - foot) * 0.45, G + 0.08 + (l_y - 0.18 - G) * 0.45, z), 0.04, sides=5, material=m_timber))
    launder = mw.merge("launder", la)
    lwater: list[mw.Part] = []
    lwater.append(mw.box(lw - 0.004, 0.12, l_len - 0.06, material=m_water).place("bottom", at=mw.Point(WHEEL_X, l_y + 0.04, l_zc + 0.02)))
    # The fall from the trough's lip onto the wheel.
    fall = mw.path(
        (WHEEL_X, l_y + 0.12, l_z1 - 0.06), (WHEEL_X, l_y + 0.10, l_z1 + 0.10),
        (WHEEL_X, l_y - 0.02, l_z1 + 0.24), (WHEEL_X, l_y - 0.22, l_z1 + 0.33),
    )
    lwater.append(mw.sweep(mw.rect(lw - 0.08, 0.05), fall, material=m_water))
    launder_water = mw.merge("launder_water", lwater)

    # ------------------------------------------------------------------ props by the door
    # Barrel.
    br, bh = 0.27, 0.78
    prof = [(br * 0.80, 0.0), (br * 0.93, bh * 0.2), (br, bh * 0.5), (br * 0.93, bh * 0.8), (br * 0.80, bh)]
    b_at = mw.Point(-0.95, G, BZ1 + 0.42)
    barrel_body = mw.lathe(prof, sides=16, smooth=True, material=m_timber_light, name="barrel").place("bottom", at=b_at)
    hoops = []
    for f in (0.12, 0.32, 0.68, 0.88):
        r = br * (0.80 + 0.20 * math.sin(math.pi * f)) + 0.004
        hoops.append(mw.cylinder(r, 0.04, sides=16, material=m_iron).place("center", at=mw.Point(b_at.x, G + bh * f, b_at.z)))
    barrel_hoops = mw.merge("barrel_hoops", hoops)

    # Millstone leaning on the front wall, left of the window.
    ms_r = 0.52
    lean = 16.0
    stone_disc = mw.lathe(
        [(0.10, 0.0), (ms_r - 0.02, 0.0), (ms_r, 0.02), (ms_r, 0.14), (ms_r - 0.02, 0.16), (0.10, 0.16)],
        sides=24, material=m_stone_warm, name="millstone_disc").place("bottom", at=mw.ORIGIN)
    # The dressing: dark furrows across the grinding face, and an iron band round the rim.
    furrow = mw.box(0.022, 0.012, ms_r - 0.17, material=m_stone_dark, name="furrow").place(
        "bottom", at=mw.Point(0.035, 0.156, (ms_r + 0.13) / 2)).turn(12.0, about="up", around=mw.ORIGIN)
    furrows = furrow.around(10, about="up", at=mw.ORIGIN, name="furrows")
    band = mw.cylinder(ms_r + 0.006, 0.05, sides=24, material=m_iron, name="millstone_band").place("center", at=mw.Point(0.0, 0.08, 0.0))
    millstone = mw.group("millstone", stone_disc, furrows, band).turn(90.0 - lean, about="left")
    millstone = millstone.place("bottom_back", at=mw.Point(0.45, G - 0.015, BZ1 + 0.035))

    # Flagstones from the door to the front edge, and field stones by the race.
    flags: list[mw.Part] = []
    frng = mw.Random(seed + 101)
    z = BZ1 + 0.52
    k = 0
    while z < SLAB_Z - 0.62:
        d = frng.uniform(0.36, 0.5)
        for dx in ((-0.3, 0.32) if k % 2 == 0 else (0.02,)):
            flags.append(
                mw.box(frng.uniform(0.5, 0.66), 0.07, d - 0.04, material=(m_stone, m_stone_warm, m_stone_dark)[len(flags) % 3], bevel=0.018)
                .turn(frng.uniform(-9, 9), about="up")
                .place("top", at=mw.Point(door_x + dx + frng.uniform(-0.04, 0.04), G + 0.022, z + d / 2))
            )
        z += d
        k += 1
    path_stones = mw.merge("path_stones", flags).cover(
        PAL.moss, kind="moss", facing="up", within=40.0, amount=0.3, sheltered=False, seed=seed + 102)
    rocks = []
    for i, (x, zz, w, h, kind) in enumerate([
        (RACE_X1 + 0.40, 1.70, 0.55, 0.32, "boulder"), (RACE_X1 + 0.58, 2.2, 0.32, 0.18, "cobble"),
        (RACE_X0 - 0.22, 2.15, 0.42, 0.22, "cobble"), (RACE_X1 + 0.5, -2.1, 0.46, 0.26, "boulder"),
        (0.2, 2.2, 0.38, 0.18, "cobble"),
    ]):
        rocks.append(
            mw.rock(w, h, seed=seed + 110 + i, kind=kind, sink=0.03, budget=120, material=(m_stone, m_stone_dark)[i % 2], name=f"field_stone_{i + 1}")
            .turn(frng.uniform(0, 360), about="up")
            .place("bottom", at=mw.Point(x, G - 0.03, zz))
            .cover(PAL.moss, kind="moss", facing="up", within=55.0, amount=0.5, sheltered=False, seed=seed + 120 + i)
        )
    field_stones = mw.group("field_stones", *rocks)

    # Firewood stacked against the back wall, between two stakes.
    logs: list[mw.Part] = []
    lr = 0.075
    lz = BZ0 - 0.34
    for row, count in enumerate((7, 6, 5)):
        for jx in range(count):
            lx = -2.75 + (jx + 0.5 * row) * (2 * lr + 0.006) + frng.uniform(-0.004, 0.004)
            logs.append(
                mw.cylinder(lr - frng.uniform(0.0, 0.005), 0.56, sides=8, material=m_timber_light)
                .turn(90.0, about="left")
                .place("center", at=mw.Point(lx, G + lr - 0.012 + row * lr * 1.45, lz + frng.uniform(-0.03, 0.03)))
            )
    for sx in (-2.75 - lr - 0.035, -2.75 + 7 * (2 * lr + 0.006) - lr + 0.03):
        logs.append(mw.box(0.05, 0.62, 0.05, material=m_timber).place("bottom", at=mw.Point(sx, G - 0.02, lz)))
    firewood = mw.merge("firewood", logs)

    # Sacks: turned shapes with a tied neck, made lumpy. (mw.stuffed with tie="top" slumps to half its height.)
    def sack(r: float, h: float, sd: int, name: str) -> mw.Part:
        prof = [(r * 0.72, 0.0), (r * 0.95, h * 0.07), (r, h * 0.28), (r * 0.94, h * 0.52), (r * 0.74, h * 0.70),
                (r * 0.34, h * 0.815), (r * 0.26, h * 0.85), (r * 0.42, h * 0.93), (r * 0.5, h)]
        return (
            mw.lathe(prof, sides=12, smooth=True, material=m_sack, name=name)
            .displace(0.022, scale=0.22, seed=seed + sd)
        )

    def tie(r: float, h: float) -> mw.Part:
        return mw.tube(mw.ring(mw.Point(0.0, h * 0.85, 0.0), r * 0.27, about="up"), 0.012, sides=5, material=m_timber_light)

    def tied(r: float, h: float, sd: int, name: str) -> mw.Group:
        body = sack(r, h, sd, name).place("bottom", at=mw.ORIGIN)
        return mw.group(name + "_tied", body, tie(r, h).named(name + "_cord"))

    sack_a = tied(0.23, 0.80, 91, "sack_a").turn(-7.0, about="left").turn(20.0, about="up").move(
        up=G - 0.02, right=3.22, front=BZ1 + 0.33)
    sack_b = tied(0.21, 0.72, 92, "sack_b").turn(8.0, about="front").turn(70.0, about="up").move(
        up=G - 0.02, right=3.30, front=BZ1 + 0.84)
    sack_c = tied(0.20, 0.74, 93, "sack_c").turn(84.0, about="front").turn(-25.0, about="up")
    sack_c = sack_c.place("bottom", at=mw.Point(-2.85, G - 0.035, BZ1 + 1.02))

    return mw.asset(
        "watermill",
        rig,
        ground, race_stone, race_bed, water,
        stone_walls, interior, ring_beam, upper, roof, fascia, ridge_cap, timber_frame,
        door, step, window_trim, glass, shutter_part,
        chimney, chimney_pots,
        wheel_wood, hub_drum, wheel_iron, axle, bearings, footing,
        launder, launder_water,
        barrel_body, barrel_hoops, millstone, sack_a, sack_b, sack_c, path_stones, field_stones, firewood,
        budget=40000,
        palette=PAL,
        style="realistic",
        textures=1024,
        clips=[
            mw.clip(
                "turn", TURN_SECONDS,
                {
                    0.0: mw.pose(wheel=("left", 0.0)),
                    TURN_SECONDS * 0.25: mw.pose(wheel=("left", 90.0)),
                    TURN_SECONDS * 0.5: mw.pose(wheel=("left", 180.0)),
                    TURN_SECONDS * 0.75: mw.pose(wheel=("left", 270.0)),
                },
                loop=True,
            )
        ],
    )
