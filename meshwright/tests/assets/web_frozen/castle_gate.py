# Frozen copy of web/video/assets/castle_gate.py at f51f84c (the web session's film set piece on v2026.12.06.11, film findings 1). Slice 35 tests build this copy; never update it to follow web/.
"""The front of a medieval stone castle: a gatehouse with an open arched gateway and a raised portcullis, between two square towers, with a stretch of curtain wall on each side. A drawbridge crosses a moat in front, and a paved road runs through the gate."""

from __future__ import annotations

import math

import meshwright as mw

PAL = mw.palette(
    {
        "stone": "#85827c",
        "stone_warm": "#8f887c",
        "stone_dark": "#74716b",
        "stone_pale": "#96928b",
        "core": "#4f4c47",
        "vault": "#6b6862",
        "slate": "#4c5560",
        "slate_dark": "#3f4852",
        "timber": "#5a4330",
        "timber_light": "#7d6144",
        "plank": "#6e5a44",
        "iron": "#3c3f44",
        "banner": "#8e2323",
        "banner_gold": "#c9a23f",
        "shield_blue": "#2f4f7c",
        "flame": "#ffb347",
        "moss": "#46552f",
        "moss_dark": "#3c4f2b",
        "lichen": "#a9ad94",
        "earth": "#5b503d",
        "grass": "#4f5c33",
        "water": "#22403d",
        "road": "#8a857b",
    }
)

# Sizes in metres. The ground's top is y = 0. The gateway runs along z through x = 0.
D = 0.5                      # depth of the block facing on every wall
CH = 0.5                     # course height
GX = 4.0                     # gatehouse half width
GZ = 3.0                     # gatehouse half depth: front face at z = +3, back face at z = -3
HG = 10.0                    # gatehouse wall height
TX0, TX1 = 3.8, 9.2          # left tower, across
TZ0, TZ1 = -1.6, 3.8         # left tower, back to front
HT = 12.5                    # tower wall height
CX1 = 14.6                   # outer end of the curtain wall
CZ = 1.0                     # curtain wall half thickness
HC = 8.0                     # curtain wall height
ARCH_W = 4.5                 # clear width of the gateway
SPRING = 4.5                 # height where the arch starts to curve
ARCH_R = ARCH_W / 2
ARCH_TOP = SPRING + ARCH_R   # 6.75
VOUSS = 0.6                  # depth of the arch stones, measured along the radius
PORT_Y = 5.2                 # lowest point of the raised portcullis (the spike tips)
TUN_R = ARCH_R + 0.25        # radius of the passage vault; ribs and the wall lining bring it in to the arch
LINING = 0.25                # thickness of the passage's block lining
PORT_Z = 2.3                 # where the portcullis hangs, just behind the front arch
MOAT_Z0, MOAT_Z1 = 4.6, 10.2
MOAT_Y = -1.5                # the moat's bed
BRIDGE_Z0, BRIDGE_Z1 = 4.2, 10.7
BRIDGE_W = 4.4
ROAD_W = 4.4
SLAB_X = 16.0
SLAB_Z0, SLAB_Z1 = -9.0, 12.5
JOINT = 0.024                # width of the open joint between blocks
V = 0.18                     # thickness of the blocks themselves: a facing over a plain core


def _ext(points, depth, zc, **kw) -> mw.Part:
    """Extrude a (left, up) outline and put it where its own coordinates say, centred on z = zc."""
    xs = [p[0] for p in points]
    ys = [p[1] for p in points]
    return mw.extrude(points, depth, **kw).place(
        "center", at=mw.Point((min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2, zc))


def _sector(r0: float, r1: float, a0: float, a1: float, steps: int = 2) -> list[tuple[float, float]]:
    """Outline of a piece of a ring round the arch's centre, angles in degrees from the asset's left."""
    inner = [(r0 * math.cos(math.radians(a0 + (a1 - a0) * i / steps)), SPRING + r0 * math.sin(math.radians(a0 + (a1 - a0) * i / steps)))
             for i in range(steps + 1)]
    outer = [(r1 * math.cos(math.radians(a1 + (a0 - a1) * i / steps)), SPRING + r1 * math.sin(math.radians(a1 + (a0 - a1) * i / steps)))
             for i in range(steps + 1)]
    return inner + outer


def build(seed: int = 0) -> mw.Asset:
    return mw.asset("castle_gate", *_items(seed), budget=90000, palette=PAL, style="realistic", textures=2048)


def _items(seed: int) -> list:
    """Everything in the asset, as a list of parts and groups."""
    rng = mw.Random(seed)

    # The whole castle bakes into one texture, so its sharpness depends on how much different
    # surface there is. Walls are therefore laid from a small set of block rows that are used many
    # times (copies share their place in the texture), and the right half mirrors the left.
    # Picture textures cannot be shared between copies (the engine bakes each copy on its own), so
    # the stone here is a built-in base, tinted.
    def stone(tint, sd: int, grime: float = 0.3):
        return mw.material("concrete", tint=tint, wear=0.2, grime=grime, seed=seed + sd)

    m_stone, m_warm, m_dark, m_pale = stone(PAL.stone, 0), stone(PAL.stone_warm, 1), stone(PAL.stone_dark, 2, 0.35), stone(PAL.stone_pale, 3)
    m_core = stone(PAL.core, 4, 0.5)
    m_vault = stone(PAL.vault, 5, 0.5)
    m_earth = mw.material("soil", tint=PAL.earth, seed=seed + 18)
    m_moss = mw.material("felt", tint=PAL.moss, seed=seed + 19)

    def damp(mat, level: int):
        """Stone near the ground: soil stains and moss, stronger on the lowest course (level 1)."""
        k = 1.0 if level == 1 else 0.55
        return mw.layers(mat, [
            mw.layer(m_earth, mask=mw.mask.noise(0.7, kind="cloud").remap(0.25, 0.75), opacity=0.6 * k),
            mw.layer(m_moss, mask=mw.mask.noise(0.3, kind="spots").remap(0.35, 0.7), opacity=0.85 * k),
        ])

    m_slate = mw.material("terracotta", tint=PAL.slate, wear=0.2, grime=0.35, seed=seed + 6)  # a built-in stone base would not share
    m_slate2 = mw.material("terracotta", tint=PAL.slate_dark, wear=0.2, grime=0.35, seed=seed + 20)
    m_ground = mw.layers(mw.material("soil", tint=PAL.earth, seed=seed + 7), [
        mw.layer(mw.material("felt", tint=PAL.grass), mask=mw.mask.noise(1.3, kind="cloud").remap(0.3, 0.6) * mw.mask.facing("up"), opacity=0.9),
        mw.layer(mw.material("felt", tint=PAL.moss_dark), mask=mw.mask.noise(0.5, kind="spots") * mw.mask.facing("up"), opacity=0.5),
    ])
    m_water = mw.material("glazed_ceramic", tint=PAL.water)  # opaque and glossy, so it needs no see-through pass in the film
    m_road = mw.material("concrete", tint=PAL.road, wear=0.3, grime=0.4, seed=seed + 8)
    m_timber = mw.material("oak", tint=PAL.timber, wear=0.35, grime=0.4, seed=seed + 9)
    m_plank = mw.material("weathered_wood", tint=PAL.plank, wear=0.4, grime=0.4, seed=seed + 10)
    m_light = mw.material("weathered_wood", tint=PAL.timber_light, wear=0.3, grime=0.3, seed=seed + 11)
    m_iron = mw.material("cast_iron", coating="rust", wear=0.4, grime=0.3, seed=seed + 12)
    m_banner = mw.material("canvas", tint=PAL.banner, wear=0.15, grime=0.2, seed=seed + 13)
    m_trim = mw.material("canvas", tint=PAL.banner_gold, wear=0.15, grime=0.2, seed=seed + 16)
    m_gold = mw.material("brass", wear=0.3, grime=0.2, seed=seed + 14)
    m_blue = mw.material("oak", coating="paint", coating_tint=PAL.shield_blue, wear=0.3, grime=0.25, seed=seed + 15)
    block_mats = {0: [m_stone, m_warm, m_dark, m_stone, m_pale]}
    for lvl in (1, 2):
        block_mats[lvl] = [damp(m, lvl) for m in (m_stone, m_warm, m_dark, m_pale)]

    def copy_of(part: mw.Part, name: str) -> mw.Part:
        """A named copy that the engine knows is a copy, so equal copies share texture space."""
        return part.repeat(1, toward="up", spacing=1.0).parts[0].named(name)

    rows: dict = {}

    def block_row(segs, variant, depth: float, stand: float, bevel: float, lengths, level: int = 0) -> mw.Part:
        """One course of blocks along x from 0, facing front. `segs` are the solid stretches."""
        mats = block_mats[level]
        key = (tuple((round(a, 3), round(b, 3)) for a, b in segs), variant, depth, stand, bevel, lengths, level)
        if key not in rows:
            prng = mw.Random(seed * 1000 + 17 * len(rows) + 3)
            thick = depth if depth <= 0.3 else V
            boxes = []
            last = -1
            for x0, x1 in segs:
                x = x0
                while x < x1 - 1e-6:
                    w = prng.uniform(*lengths)
                    if x1 - (x + w) < lengths[0] * 0.75:
                        w = x1 - x
                    k = prng.randrange(len(mats))
                    if k == last:
                        k = (k + 1) % len(mats)
                    last = k
                    out = stand + prng.uniform(0.0, 0.022)
                    # Thin blocks: their hidden sides would otherwise take most of the texture.
                    boxes.append(
                        mw.box(w - JOINT, CH - JOINT, thick + out, material=mats[k], bevel=bevel)
                        .place("bottom_back", at=mw.Point(x + w / 2, JOINT / 2, depth / 2 - thick)))
                    x += w
            # A dark strip behind the blocks shows in the joints and at the back of arrow slits.
            # The walls are hollow behind it.
            runs: list[list[float]] = []
            for x0, x1 in segs:
                if runs and x0 - runs[-1][1] < 0.3:
                    runs[-1][1] = x1
                else:
                    runs.append([x0, x1])
            for x0, x1 in runs:
                boxes.append(mw.box(x1 - x0, CH, 0.03, material=m_core).place(
                    "bottom_front", at=mw.Point((x0 + x1) / 2, 0.0, depth / 2 - thick + 0.005)))
            rows[key] = mw.merge(f"block_row_{len(rows)}", boxes)
        return rows[key]

    def face(a, b, height, name, *, y0=0.0, gaps=(), plinth=2, bevel=0.0, depth=D, lengths=(0.8, 1.5), weathered=True) -> mw.Group:
        """A coursed block face from a to b, both (x, z). It faces the right of a -> b.
        gaps: (centre along the face, width, first course, course after the last)."""
        length = math.hypot(b[0] - a[0], b[1] - a[1])
        dx, dz = (b[0] - a[0]) / length, (b[1] - a[1]) / length
        theta = {(1, 0): 0.0, (0, -1): 90.0, (-1, 0): 180.0, (0, 1): -90.0}[(round(dx), round(dz))]
        parts = []
        for j in range(round(height / CH)):
            segs = [(0.0, length)]
            for c, w, lo, hi in sorted(gaps):
                if lo <= j < hi:
                    x0, x1 = segs.pop()
                    if c - w / 2 > x0 + 1e-6:
                        segs.append((x0, c - w / 2))
                    if x1 > c + w / 2 + 1e-6:
                        segs.append((c + w / 2, x1))
            gapped = len(segs) != 1 or segs[0] != (0.0, length)
            # The two lowest courses are damp and mossy. Rows with a gap are all alike, so the
            # stones beside a slit or a door line up.
            level = (1 if j == 0 else 2) if weathered and j < 2 else 0
            variant = 0 if gapped or level else j % (5 if length > 2.0 else 2)
            row = block_row(segs, variant, depth, 0.07 if j < plinth else 0.0, bevel, lengths, level)
            parts.append(copy_of(row, f"{name}_c{j + 1}").move(up=y0 + j * CH).turn(theta, about="up", around=mw.ORIGIN).move(left=a[0], front=a[1]))
        return mw.group(name, *parts)

    def face_z(x0: float, x1: float, z: float, facing: int, height: float, name: str, **kw) -> mw.Group:
        """A face along x at z. facing +1 looks front, -1 looks back."""
        lo, hi = min(x0, x1), max(x0, x1)
        return face((lo, z), (hi, z), height, name, **kw) if facing > 0 else face((hi, z), (lo, z), height, name, **kw)

    def face_x(x: float, z0: float, z1: float, facing: int, height: float, name: str, **kw) -> mw.Group:
        """A face along z at x. facing +1 looks left (+X), -1 looks right."""
        lo, hi = min(z0, z1), max(z0, z1)
        return face((x, hi), (x, lo), height, name, **kw) if facing > 0 else face((x, lo), (x, hi), height, name, **kw)

    def torch(x: float, y: float, z: float, facing: float, name: str) -> list:
        """A wall torch, turned by `facing` degrees about up from facing front."""
        if "torch" not in rows:
            reach = 0.14
            iron = [
                mw.box(0.10, 0.36, 0.02, material=m_iron).place("back", at=mw.Point(0.0, 0.0, 0.0)),
                mw.rod((0.0, -0.10, 0.01), (0.0, 0.06, reach - 0.02), 0.014, sides=4, material=m_iron),
                mw.cylinder(0.045, 0.05, sides=8, material=m_iron).place("center", at=mw.Point(0.0, 0.07, reach - 0.02)),
                mw.cylinder(0.062, 0.12, sides=8, material=m_iron).place("bottom", at=mw.Point(0.0, 0.36, reach)),
            ]
            shaft = mw.rod((0.0, -0.22, reach - 0.07), (0.0, 0.37, reach), 0.026, sides=6, material=m_timber)
            rows["torch"] = mw.merge("torch", *iron, shaft)
            rows["flame"] = mw.lathe(
                [(0.0, 0.0), (0.05, 0.04), (0.066, 0.13), (0.04, 0.27), (0.0, 0.42)], sides=8, smooth=True, color=PAL.flame,
            ).place("bottom", at=mw.Point(0.0, 0.46, reach)).glow(PAL.flame, strength=3.0)
        return [
            copy_of(rows[k], name + suffix).turn(facing, about="up", around=mw.ORIGIN).move(left=x, up=y, front=z)
            for k, suffix in (("torch", ""), ("flame", "_flame"))
        ]

    # ------------------------------------------------------------------ ground, moat
    # The ground is cut into equal strips across, and the strips share one piece of texture.
    # Each strip is a thin top layer over a mass with the moat cut into it, plus the moat's water.
    # The top is 5 mm above y = 0, so the engine counts everything under it as buried and spends
    # little texture there.
    strip = 4.0
    top_y = 0.005
    under = -0.008
    prof = [
        (SLAB_Z0, -2.0), (SLAB_Z1, -2.0), (SLAB_Z1, under), (MOAT_Z1, under), (MOAT_Z1 - 1.0, MOAT_Y),
        (MOAT_Z0, MOAT_Y), (MOAT_Z0, under), (SLAB_Z0, under),
    ]
    nstrip = round(2 * SLAB_X / strip)
    x_first = -SLAB_X + strip / 2
    mass = mw.extrude(prof, strip, material=m_earth).turn(-90.0, about="up").place("top_back", at=mw.Point(x_first, under, SLAB_Z0))
    turf_back = mw.box(strip, 0.015, MOAT_Z0 - SLAB_Z0, material=m_ground).place("top_back", at=mw.Point(x_first, top_y, SLAB_Z0))
    turf_front = mw.box(strip, 0.015, SLAB_Z1 - MOAT_Z1, material=m_ground).place("top_front", at=mw.Point(x_first, top_y, SLAB_Z1))
    wet = mw.box(strip, 0.75, MOAT_Z1 - MOAT_Z0 - 0.25, material=m_water).place("top_back", at=mw.Point(x_first, -0.7, MOAT_Z0 + 0.01))
    ground = mw.merge("ground", mass, turf_back, turf_front, wet).repeat(nstrip, toward="left", spacing=strip, name="ground")
    # The castle's side of the moat is a stone-faced bank, in four equal lengths.
    bank_len = SLAB_X / 2
    bank_a = face((-SLAB_X + 0.01, MOAT_Z0 - 0.04), (-SLAB_X + 0.01 + bank_len, MOAT_Z0 - 0.04), 1.0, "moat_bank_1", y0=-1.0, plinth=0, depth=0.4,
                  lengths=(0.9, 1.6), weathered=False)
    banks = [bank_a] + [
        mw.group(f"moat_bank_{k + 1}", [copy_of(part, f"moat_bank_{k + 1}_c{i + 1}").move(left=k * (bank_len - 0.005)) for i, part in enumerate(bank_a.parts)])
        for k in (1, 2, 3)]
    for part in (*ground.parts, *[q for g in banks for q in g.parts]):
        mw.allow("sunk_too_deep", part, reason="the moat lies below the ground's top at y = 0: its ground, water and stone bank")

    # Paved road: through the gate and out the back, and from the far bank to the front edge.
    road_rows = []
    rd = 0.6
    for k in range(6):
        prng = mw.Random(seed + 40 + k)
        stones = []
        x = -ROAD_W / 2
        while x < ROAD_W / 2 - 0.01:
            w = prng.uniform(0.6, 1.15)
            if ROAD_W / 2 - (x + w) < 0.45:
                w = ROAD_W / 2 - x
            stones.append(
                mw.box(w - 0.03, 0.08 + prng.uniform(0.0, 0.02), rd - 0.03, material=(m_road, m_stone, m_dark, m_warm)[len(stones) % 4])
                .place("bottom", at=mw.Point(x + w / 2, -0.025, 0.0)))
            x += w
        road_rows.append(mw.merge(f"road_row_{k}", stones))
    road_parts = []
    zs = [SLAB_Z0 + 0.03 + rd * (i + 0.5) for i in range(round((BRIDGE_Z0 - SLAB_Z0 - 0.03) / rd))]
    zs += [BRIDGE_Z1 + 0.02 + rd * (i + 0.5) for i in range(int((SLAB_Z1 - BRIDGE_Z1 - 0.03) / rd))]
    for i, z in enumerate(zs):
        road_parts.append(copy_of(road_rows[(i * 5 + i // 6) % 6], f"road_{i + 1}").move(front=z))
    road = mw.group("road", *road_parts)

    # ------------------------------------------------------------------ gatehouse
    arch_out_w = ARCH_W + 2 * VOUSS
    arch_out_h = 7.5              # the recess round the arch is square-topped, as for a raised bridge
    rec = round(arch_out_h / CH)
    gate_front = face((-TX0, GZ - D / 2), (TX0, GZ - D / 2), HG, "gate_front", lengths=(0.5, 0.95), gaps=[
        (TX0, arch_out_w, 0, rec), (0.5, 0.16, 16, 18), (2 * TX0 - 0.5, 0.16, 16, 18)])
    gate_back = face((TX0, -GZ + D / 2), (-TX0, -GZ + D / 2), HG, "gate_back", lengths=(0.5, 0.95), gaps=[
        (TX0, arch_out_w, 0, rec), (TX0 - 2.3, 0.28, 16, 19), (TX0 + 2.3, 0.28, 16, 19)])
    # The passage: a stone shell under the hollow gatehouse, wider than the gateway by the
    # thickness of its block lining. It is made of flat slabs in four equal lengths (one curved
    # piece would waste texture on its end faces). A slab roof closes the gatehouse's top.
    seg = (2 * (GZ - V) + 0.02) / 4
    nslab = 12
    slab_w = 2 * (TUN_R + 0.3) * math.tan(math.radians(90.0 / nslab)) + 0.01
    shell = [mw.box(slab_w, 0.3, seg, material=m_vault).place("bottom", at=mw.Point(0.0, TUN_R, 0.0)).turn(
        -90.0 + (i + 0.5) * 180.0 / nslab, about="front", around=mw.ORIGIN).move(up=SPRING) for i in range(nslab)]
    shell += [mw.box(0.3, SPRING + 0.05, seg, material=m_vault).place("bottom", at=mw.Point(sx * (TUN_R + 0.15), 0.0, 0.0)) for sx in (-1, 1)]
    gate_body = mw.merge("passage_vault", shell).move(back=1.5 * seg).repeat(4, toward="front", spacing=seg, name="passage_vault")
    gate_roof = mw.box(2.0 - 0.005, 0.3, 2 * GZ - 0.02, material=m_dark, name="gate_roof").place(
        "top", at=mw.Point(-GX + 1.0, HG - 0.005, 0.0)).repeat(4, toward="left", spacing=2.0, name="gate_roof")
    lining_l = face_x(ARCH_R + LINING / 2, -(GZ - D), PORT_Z - 0.22, -1, SPRING, "passage_wall_left", depth=LINING, plinth=0)
    lining_r = face_x(-ARCH_R - LINING / 2, -(GZ - D), PORT_Z - 0.22, +1, SPRING, "passage_wall_right", depth=LINING, plinth=0)

    # Arch stones, jambs and spandrels. The back arch is the front one turned half round.
    zc = GZ - 0.105
    depth = 0.35
    av: list[mw.Part] = []
    n = 13
    step = 180.0 / n
    for i in range(n):
        key = i == n // 2
        r1 = ARCH_R + VOUSS - 0.015 if not key else arch_out_h - SPRING - 0.01
        pts = _sector(ARCH_R - (0.06 if key else 0.0), r1, i * step + 0.35, (i + 1) * step - 0.35)
        av.append(_ext(pts, depth + (0.12 if key else 0.0), zc + (0.06 if key else 0.0),
                       material=(m_pale, m_warm, m_stone)[i % 3] if not key else m_pale, bevel=0.022))
    for sx in (-1, 1):
        for k in range(6):
            av.append(
                mw.box(VOUSS - 0.02, SPRING / 6 - 0.02, depth, material=(m_warm, m_stone, m_pale)[(k + (sx > 0)) % 3], bevel=0.022)
                .place("bottom", at=mw.Point(sx * (ARCH_R + VOUSS / 2 + 0.005), k * SPRING / 6 + 0.005, zc)))
    # The spandrels: set-back slabs that fill the square recess above the arch ring.
    sp_z = GZ - 0.14
    av.append(mw.box(arch_out_w - 0.02, arch_out_h - 6.2 - 0.01, 0.06, material=m_dark).place("bottom_front", at=mw.Point(0.0, 6.2, sp_z)))
    for sx in (-1, 1):
        av.append(mw.box(0.75, 6.2 - SPRING + 0.02, 0.06, material=m_dark).place("bottom_front", at=mw.Point(sx * (arch_out_w / 2 - 0.385), SPRING - 0.01, sp_z)))
    arch_proto = mw.merge("arch", av)
    arch_front = copy_of(arch_proto, "arch_front")
    arch_back = copy_of(arch_proto, "arch_back").turn(180.0, about="up", around=mw.ORIGIN)

    # Ribs under the vault.
    rib_w = 2 * (TUN_R + 0.05) * math.tan(math.radians(90.0 / nslab)) + 0.005
    rib = mw.merge("vault_rib", [
        mw.box(rib_w, TUN_R + 0.05 - ARCH_R, 0.42, material=(m_pale, m_warm)[i % 2]).place("bottom", at=mw.Point(0.0, ARCH_R, 0.0)).turn(
            -90.0 + (i + 0.5) * 180.0 / nslab, about="front", around=mw.ORIGIN).move(up=SPRING) for i in range(nslab)])
    ribs = rib.move(back=seg).repeat(3, toward="front", spacing=seg, name="vault_ribs")

    # The portcullis, raised: only its lower edge shows under the arch.
    pc: list[mw.Part] = []
    pc_iron: list[mw.Part] = []
    nb = 11
    for i in range(nb):
        x = -2.2 + i * 4.4 / (nb - 1)
        top = SPRING + math.sqrt(TUN_R ** 2 - x ** 2) + 0.03
        pc.append(mw.box(0.11, top - (PORT_Y + 0.28), 0.11, material=m_timber).place("bottom", at=mw.Point(x, PORT_Y + 0.28, PORT_Z)))
        pc_iron.append(
            mw.lathe([(0.0, 0.0), (0.062, 0.26), (0.062, 0.36)], sides=4, material=m_iron).place("bottom", at=mw.Point(x, PORT_Y, PORT_Z)))
    y = PORT_Y + 0.5
    while y < SPRING + TUN_R - 0.3:
        half = math.sqrt(TUN_R ** 2 - (y + 0.06 - SPRING) ** 2) if y + 0.06 > SPRING else TUN_R
        pc.append(mw.box(2 * half + 0.04, 0.12, 0.07, material=m_timber).place("center", at=mw.Point(0.0, y, PORT_Z + 0.06)))
        pc_iron.append(mw.box(min(2 * half, 4.6), 0.05, 0.012, material=m_iron).place("back", at=mw.Point(0.0, y, PORT_Z + 0.095)))
        y += 0.5
    portcullis = mw.merge("portcullis", pc, pc_iron)

    # The gatehouse top: a parapet carried forward on corbels at the front, a plain one at the back.
    gw = 2 * TX0 - 0.04
    corbels_g = mw.box(0.30, 0.50, 0.40, material=m_warm, name="gate_corbel").place(
        "back", at=mw.Point(-3.45, HG - 0.45, GZ - 0.02)).repeat(11, toward="left", spacing=0.69, name="gate_corbels")
    gate_top = mw.box(gw, 0.2, 0.50, material=m_dark, name="gate_ledge").place("bottom_back", at=mw.Point(0.0, HG - 0.2, GZ - 0.04))
    # The front and back parapets and their merlons are the same pieces.
    parapet = mw.box(gw, 1.0, 0.42, material=m_stone).place("bottom", at=mw.Point(0.0, HG, 0.0))
    mwf = (gw - 4 * 0.65) / 5
    mrow = mw.merge("gate_merlons", [
        mw.box(mwf, 0.9, 0.42, material=m_pale).place("bottom", at=mw.Point((mwf + 0.65) * (k - 2), HG + 1.0, 0.0)) for k in range(5)])
    merlons_f = [copy_of(parapet, "gate_parapet_front").move(front=GZ + 0.23), copy_of(mrow, "gate_merlons_front").move(front=GZ + 0.23)]
    merlons_b = [copy_of(parapet, "gate_parapet_back").move(back=GZ - 0.18), copy_of(mrow, "gate_merlons_back").move(back=GZ - 0.18)]

    # A painted shield over the arch.
    sy = 8.5
    shield = _ext([(-0.58, sy + 0.72), (0.58, sy + 0.72), (0.58, sy + 0.1), (0.42, sy - 0.38), (0.0, sy - 0.75), (-0.42, sy - 0.38), (-0.58, sy + 0.1)],
                  0.10, GZ + 0.045, material=m_blue, name="shield")
    chevron = _ext([(-0.46, sy - 0.05), (0.0, sy + 0.38), (0.46, sy - 0.05), (0.46, sy - 0.27), (0.0, sy + 0.16), (-0.46, sy - 0.27)],
                   0.03, GZ + 0.105, material=m_gold, name="shield_chevron")

    # ------------------------------------------------------------------ drawbridge
    nmod, per = 4, 5
    pd = (BRIDGE_Z1 - BRIDGE_Z0) / (nmod * per)
    planks = [
        mw.box(BRIDGE_W + rng.uniform(-0.05, 0.05), 0.09, pd - 0.015, material=(m_plank, m_light, m_plank, m_timber, m_light)[i])
        .place("bottom", at=mw.Point(rng.uniform(-0.02, 0.02), 0.10 + rng.uniform(-0.006, 0.006), BRIDGE_Z0 + pd * (i + 0.5)))
        for i in range(per)
    ]
    deck = mw.merge("bridge_planks", planks).repeat(nmod, toward="front", spacing=per * pd, name="bridge_deck")
    db: list[mw.Part] = []
    for x in (-1.75, 0.0, 1.75):
        db.append(mw.box(0.24, 0.24, BRIDGE_Z1 - BRIDGE_Z0 - 0.1, material=m_timber).place(
            "top", at=mw.Point(x, 0.102, (BRIDGE_Z0 + BRIDGE_Z1) / 2)))
    for sx in (-1, 1):
        db.append(mw.box(0.16, 0.15, BRIDGE_Z1 - BRIDGE_Z0 - 0.3, material=m_timber).place(
            "bottom", at=mw.Point(sx * (BRIDGE_W / 2 - 0.12), 0.18, (BRIDGE_Z0 + BRIDGE_Z1) / 2)))
    bridge = mw.merge("bridge_beams", db)
    chains: list[mw.Part] = []
    chain_groups: list[mw.Group] = []
    # One piece of chain is two links at right angles; copies of it follow the chain's line.
    link = mw.merge("chain_link", [
        mw.box(0.085, 0.028, 0.185, material=m_iron).place("center", at=mw.Point(0.0, 0.0, -0.075)),
        mw.box(0.028, 0.085, 0.185, material=m_iron).place("center", at=mw.Point(0.0, 0.0, 0.075)),
    ])
    for sx in (-1, 1):
        a = mw.Point(sx * (BRIDGE_W / 2 - 0.12), 0.36, BRIDGE_Z1 - 0.9)
        b = mw.Point(sx * 3.3, 6.4, GZ + 0.03)
        side_name = "rl"[(sx + 1) // 2]
        chain_groups.append(link.named(f"chain_{side_name}").along(mw.hang(a, b, sag=0.3), spacing=0.3, align=True, name=f"bridge_chain_{side_name}"))
        chains.append(mw.box(0.12, 0.10, 0.22, material=m_iron).place("bottom", at=mw.Point(a.x, 0.32, a.z)))
        chains.append(mw.box(0.34, 0.44, 0.06, material=m_iron).place("back", at=mw.Point(b.x, b.y, GZ - 0.01)))
    bridge_chains = mw.merge("bridge_chains", chains)

    # ------------------------------------------------------------------ towers and curtain walls
    # Both sides are laid from the same rows and the same one-off pieces, moved or turned into
    # place. (To the engine a mirrored copy of an uneven piece is a new shape with its own
    # texture space; a moved or turned copy is not.)
    sides: list = []
    tcz = (TZ0 + TZ1) / 2
    tw = TX1 - TX0
    cl = CX1 - TX1

    # Corner stones, in stacks of five courses.
    qp = 0.11
    qs = []
    for j in range(5):
        lx, lz = (0.85, 0.45) if j % 2 == 0 else (0.45, 0.85)
        qs.append(mw.box(lx + qp, CH - JOINT, lz + qp, material=(m_pale, m_warm)[j % 2]).place(
            "bottom_front_left", at=mw.Point(qp, j * CH + JOINT / 2, qp)))
    quoins = mw.merge("quoins", qs)

    def corner(x: float, z: float, ang: float, height: float, name: str, y0: float = 0.0) -> mw.Group:
        """Corner stones at (x, z). At 0 degrees the wall lies toward the right and the back."""
        return mw.group(name, [
            copy_of(quoins, f"{name}_{i + 1}").move(up=y0 + i * 5 * CH).turn(ang, about="up", around=mw.ORIGIN).move(left=x, front=z)
            for i in range(round(height / (5 * CH)))])

    # Tower top, built round the tower's centre line: corbels, a parapet that stands out, merlons
    # and a pointed roof with a pennant.
    po = 0.25                      # how far the parapet stands out
    half = tw / 2 + po
    yb = HT + 0.9
    mlen = (2 * half - 3 * 0.7) / 4
    merlon = mw.box(mlen, 0.9, 0.45, material=m_pale)
    ret = mw.box(0.45, 0.9, mlen - 0.45, material=m_pale).place("bottom_front_left", at=mw.Point(half, yb, half - 0.45))
    corbel_row = mw.merge("corbel_row", [
        mw.box(0.28, 0.45, 0.46, material=(m_stone, m_warm)[k % 2]).place("top_front", at=mw.Point(-2.45 + k * 0.7, HT - 0.29, half - 0.02))
        for k in range(8)])
    par_a = mw.box(2 * half, 1.2, 0.45, material=m_stone).place("bottom_front", at=mw.Point(0.0, HT - 0.3, half))
    par_b = mw.box(2 * half - 0.9, 1.2, 0.45, material=m_stone).place("bottom_front", at=mw.Point(0.0, HT - 0.3, half)).turn(90.0, about="up", around=mw.ORIGIN)
    row4 = mw.merge("merlon_row_4", [merlon.place("bottom_front", at=mw.Point((mlen + 0.7) * (k - 1.5), yb, half)) for k in range(4)])
    row2 = mw.merge("merlon_row_2", [merlon.place("bottom_front", at=mw.Point((mlen + 0.7) * (k - 0.5), yb, half)) for k in range(2)])
    top_pieces = [(corbel_row, "corbels", a) for a in (0.0, 90.0, 180.0, 270.0)]
    top_pieces += [(par_a, "parapet_a", 0.0), (par_a, "parapet_a", 180.0), (par_b, "parapet_b", 0.0), (par_b, "parapet_b", 180.0)]
    top_pieces += [(row4, "merlons_4", 0.0), (row4, "merlons_4", 180.0), (row2, "merlons_2", 90.0), (row2, "merlons_2", 270.0)]
    top_pieces += [(ret, "merlon_return", a) for a in (0.0, 180.0)]
    top_pieces += [(ret.mirrored(across="left"), "merlon_return_m", a) for a in (0.0, 180.0)]
    # The roof: four slopes of stepped slate courses. One slope is built and used four times.
    r_half, r_rise, ncourse = 2.52, 3.7, 6
    slant = math.hypot(r_half, r_rise)
    lean_in = math.degrees(math.atan2(r_half, r_rise))
    r_y0 = HT + 0.15
    courses = []
    for k in range(ncourse):
        t0, t1 = k / ncourse, min(1.0, (k + 1) / ncourse + 0.02)
        w0, w1 = 2 * r_half * (1 - t0) + 0.06, max(0.03, 2 * r_half * (1 - t1))
        h = slant * (t1 - t0)
        tm = (t0 + t1) / 2
        courses.append(
            mw.extrude([(-w0 / 2, 0.0), (w0 / 2, 0.0), (w1 / 2, h), (-w1 / 2, h)], 0.07, material=(m_slate, m_slate2)[k % 2])
            .turn(-lean_in, about="left")
            .place("center", at=mw.Point(0.0, r_y0 + r_rise * tm + 0.03, r_half * (1 - tm) + 0.02)))
    slope_part = mw.merge("roof_slope", courses)
    apex = mw.Point(0.0, r_y0 + r_rise, 0.0)
    pole_top = apex.move(up=1.9)
    pole = mw.rod(apex.move(down=0.4), pole_top, 0.03, sides=6, material=m_iron)
    knob = mw.lathe([(0.0, 0.0), (0.07, 0.05), (0.07, 0.12), (0.0, 0.17)], sides=8, material=m_gold).place("bottom", at=pole_top.move(down=0.02))
    py = pole_top.y - 0.12
    pennant = _ext([(0.0, py), (1.5, py - 0.22), (1.1, py - 0.35), (1.5, py - 0.48), (0.0, py - 0.7)], 0.02, 0.0, material=m_banner).move(left=0.03)
    top_pieces += [(slope_part, "roof", a) for a in (0.0, 90.0, 180.0, 270.0)]
    top_pieces += [(pole, "roof_pole", 0.0), (knob, "roof_knob", 0.0), (pennant, "pennant", 0.0)]

    # A long banner for the tower's front, hung from a bar. Built at x = 0.
    bar_y = 11.2
    bz_ = TZ1 + 0.2
    bar = mw.rod((-0.85, bar_y, bz_), (0.85, bar_y, bz_), 0.035, sides=8, material=m_timber)
    brackets = mw.merge("banner_brackets", [
        mw.rod((sx * 0.78, bar_y, TZ1 - 0.02), (sx * 0.78, bar_y, bz_ + 0.06), 0.025, sides=4, material=m_iron) for sx in (-1, 1)])
    bw, bl = 0.7, 4.6
    cloth = [_ext([(-bw, bar_y + 0.02), (bw, bar_y + 0.02), (bw, bar_y - bl), (0.0, bar_y - bl + 0.65), (-bw, bar_y - bl)], 0.02, bz_, material=m_banner)]
    for y0_, y1_ in ((-0.35, -0.5), (-3.3, -3.45)):
        cloth.append(_ext([(-bw, bar_y + y0_), (bw, bar_y + y0_), (bw, bar_y + y1_), (-bw, bar_y + y1_)], 0.03, bz_, material=m_trim))
    for cy in (-1.5, -2.2):
        yy = bar_y + cy
        cloth.append(_ext([(-0.46, yy - 0.05), (0.0, yy + 0.38), (0.46, yy - 0.05), (0.46, yy - 0.27), (0.0, yy + 0.16), (-0.46, yy - 0.27)], 0.03, bz_, material=m_trim))
    banner = mw.merge("banner", cloth)

    # Tower door for the back, under a timber lintel. Built at x = 0.
    door = [mw.box(1.7, 2.1, 0.08, material=m_plank).place("bottom", at=mw.Point(0.0, 0.0, TZ0 + 0.34))]
    for yy in (0.5, 1.5):
        door.append(mw.box(1.0, 0.09, 0.02, material=m_iron).place("front", at=mw.Point(0.0, yy, TZ0 + 0.305)))
    door.append(mw.box(1.4, 0.12, 0.7, material=m_dark).place("top_front", at=mw.Point(0.0, 0.08, TZ0 + 0.3)))
    door.append(mw.box(1.5, 0.22, 0.3, material=m_timber).place("top_back", at=mw.Point(0.0, 2.0 - 0.012, TZ0 - 0.05)))
    door = mw.merge("tower_door", door)

    # The curtain wall's top (a slab, a parapet with merlons, a low wall behind) and a buttress
    # for its outer end. Built at x = 0.
    cap = mw.merge("curtain_cap", [
        mw.box(cl + 0.04, 0.14, 2 * CZ + 0.16, material=m_dark).place("bottom", at=mw.Point(0.0, HC - 0.02, 0.0)),
        mw.box(cl, 0.9, 0.45, material=m_stone).place("bottom", at=mw.Point(0.0, HC + 0.11, CZ - 0.2)),
        mw.box(cl, 0.7, 0.35, material=m_stone).place("bottom", at=mw.Point(0.0, HC + 0.11, -CZ + 0.16)),
    ])
    clen = (cl - 3 * 0.7) / 4
    cmer = mw.merge("curtain_merlons", [
        mw.box(clen, 0.9, 0.45, material=m_pale).place("bottom", at=mw.Point((clen + 0.7) * (k - 1.5), HC + 1.0, CZ - 0.2)) for k in range(4)])
    buttress = _ext([(0.0, 0.0), (1.0, 0.0), (1.0, 4.6), (0.0, 6.2)], 1.1, 0.0, material=m_stone).turn(-90.0, about="up").place(
        "bottom_back", at=mw.Point(0.0, 0.0, CZ - 0.02))

    # A post with a fire basket for the bridge's outer end. Built at x = 0.
    post = mw.box(0.24, 2.1, 0.24, material=m_timber).place("bottom", at=mw.Point(0.0, -0.1, BRIDGE_Z1 + 0.45))
    basket = mw.lathe([(0.10, 0.0), (0.2, 0.08), (0.27, 0.34)], sides=8, wall=0.02, material=m_iron).place("bottom", at=post.at("top"))
    coals = mw.cylinder(0.17, 0.2, sides=8, material=m_core).place("bottom", at=post.at("top"))
    fire = mw.lathe([(0.0, 0.0), (0.16, 0.06), (0.2, 0.22), (0.1, 0.5), (0.0, 0.78)], sides=8, smooth=True, color=PAL.flame).place(
        "bottom", at=coals.at("top").move(down=0.02)).glow(PAL.flame, strength=3.0)

    slit_lo, slit_hi = [(tw / 2, 0.16, 6, 9)], [(tw / 2, 0.16, 18, 21)]
    for sx, sn in ((1, "left"), (-1, "right")):
        tcx = sx * (TX0 + TX1) / 2
        xin, xout = sx * TX0, sx * TX1
        g: list = []
        # All four tower faces and both curtain faces are the same length, so they are laid from
        # the same rows. Faces cross at the corners, under the corner stones.
        g.append(face_z(xin, xout, TZ1 - D / 2, +1, HT, f"tower_{sn}_front", gaps=slit_lo))
        g.append(face_z(xin, xout, TZ0 + D / 2, -1, HT, f"tower_{sn}_back", gaps=[(tw / 2, 1.1, 0, 4)] + slit_hi))
        g.append(face_x(xout - sx * D / 2, TZ0, TZ1, sx, HT, f"tower_{sn}_outer", gaps=slit_lo + slit_hi))
        g.append(face_x(xin + sx * D / 2, TZ0, TZ1, -sx, HT - HG, f"tower_{sn}_inner_up", y0=HG, plinth=0, weathered=False))
        g.append(face_x(xin + sx * D / 2, GZ - 0.02, TZ1 - V, -sx, HG, f"tower_{sn}_inner_low"))
        # The gatehouse's own side wall, behind the tower.
        g.append(face_x(sx * (GX - D / 2), -GZ + V, TZ0, sx, HG, f"gate_side_{sn}", lengths=(0.5, 0.95)))
        ang = {1: (0.0, -90.0, 90.0, 90.0), -1: (-90.0, 0.0, 180.0, 180.0)}[sx]
        g.append(corner(xout, TZ1, ang[0], HT, f"tower_{sn}_quoins_front"))
        g.append(corner(xin, TZ1, ang[1], HT - HG, f"tower_{sn}_quoins_inner", y0=HG))
        g.append(corner(xout, TZ0, ang[2], HT, f"tower_{sn}_quoins_back"))
        g.append(corner(sx * GX, -GZ, ang[3], HG, f"gate_quoins_{sn}"))
        for i, (piece, pname, a) in enumerate(top_pieces):
            g.append(copy_of(piece, f"tower_{sn}_{pname}_{i + 1}").turn(a, about="up", around=mw.ORIGIN).move(left=tcx, front=tcz))
        for piece, pname in ((bar, "banner_bar"), (brackets, "banner_brackets"), (banner, "banner"), (door, "tower_door")):
            g.append(copy_of(piece, f"{pname}_{sn}").move(left=tcx))
        # Curtain wall.
        g.append(face_z(xout, sx * CX1, CZ - D / 2, +1, HC, f"curtain_{sn}_front", gaps=[(1.6, 0.16, 5, 8), (3.8, 0.16, 5, 8)]))
        g.append(face_z(xout, sx * CX1, -CZ + D / 2, -1, HC, f"curtain_{sn}_back"))
        g.append(face_x(sx * (CX1 - D / 2), -CZ + D, CZ - D, sx, HC, f"curtain_{sn}_end", lengths=(0.45, 0.6)))
        g.append(copy_of(cap, f"curtain_cap_{sn}").move(left=sx * (TX1 + cl / 2)))
        g.append(copy_of(cmer, f"curtain_merlons_{sn}").move(left=sx * (TX1 + cl / 2)))
        g.append(copy_of(buttress, f"buttress_{sn}").move(left=sx * (CX1 - 0.55)))
        # Torches: by the gate, in the passage and at the back.
        g += torch(sx * 3.33, 2.5, GZ - 0.012, 0.0, f"torch_front_{sn}")
        g += torch(sx * ARCH_R, 2.5, 0.7, -90.0 * sx, f"torch_passage_{sn}_1")
        g += torch(sx * ARCH_R, 2.5, -0.7, -90.0 * sx, f"torch_passage_{sn}_2")
        g += torch(sx * 3.45, 2.5, -GZ + 0.004, 180.0, f"torch_back_{sn}")
        for piece, pname in ((post, "fire_post"), (basket, "fire_basket"), (coals, "fire_coals"), (fire, "fire")):
            g.append(copy_of(piece, f"{pname}_{sn}").move(left=sx * 2.95))
        sides.append(mw.group(f"side_{sn}", *g))

    # ------------------------------------------------------------------ the yard behind, and loose stones
    def barrel(x: float, z: float, name: str) -> list:
        if "barrel" not in rows:
            br, bh = 0.33, 0.95
            prof = [(br * 0.8, 0.0), (br * 0.93, bh * 0.2), (br, bh * 0.5), (br * 0.93, bh * 0.8), (br * 0.8, bh)]
            rows["barrel"] = mw.lathe(prof, sides=14, smooth=True, material=m_light).place("bottom", at=mw.ORIGIN)
            rows["hoops"] = mw.merge("hoops", [
                mw.cylinder(br * (0.8 + 0.2 * math.sin(math.pi * f)) + 0.005, 0.05, sides=14, material=m_iron).place("center", at=mw.Point(0.0, bh * f, 0.0))
                for f in (0.12, 0.32, 0.68, 0.88)])
        return [copy_of(rows["barrel"], name).move(left=x, front=z), copy_of(rows["hoops"], name + "_hoops").move(left=x, front=z)]

    yard: list = []
    zw = -CZ                      # the curtain wall's back face
    lean: list[mw.Part] = []
    for x in (10.3, 13.7):
        lean.append(mw.box(0.18, 2.45, 0.18, material=m_timber).place("bottom", at=mw.Point(x, 0.0, zw - 2.6)))
    lean.append(mw.box(4.0, 0.18, 0.18, material=m_timber).place("bottom", at=mw.Point(12.0, 2.44, zw - 2.6)))
    lean.append(mw.box(4.0, 0.18, 0.14, material=m_timber).place("bottom_front", at=mw.Point(12.0, 3.1, zw - 0.02)))
    slope = math.degrees(math.atan2(3.28 - 2.62, 2.6))
    yard.append(mw.merge("lean_to", lean))
    rafter = mw.box(0.1, 0.12, 3.0, material=m_timber).turn(-slope, about="left")
    for k in range(5):
        yard.append(copy_of(rafter, f"lean_to_rafter_{k + 1}").place("center", at=mw.Point(10.2 + 0.9 * k, 2.92, zw - 1.45)))
    boards = [mw.box(4.3, 0.035, 0.36, material=m).turn(-slope, about="left") for m in (m_plank, m_light)]
    for k in range(9):
        yard.append(copy_of(boards[k % 2], f"lean_to_board_{k + 1}").place(
            "center", at=mw.Point(12.0 + (0.03 if k % 2 else -0.03), 3.318 - 0.0845 * k, zw - 0.2 - 0.33 * k)))
    yard += barrel(11.0, zw - 1.0, "barrel_1") + barrel(11.75, zw - 0.9, "barrel_2") + barrel(13.0, zw - 1.2, "barrel_3")
    yard += barrel(-10.2, zw - 0.8, "barrel_4") + barrel(-13.3, zw - 1.1, "barrel_5")
    crate = mw.box(0.8, 0.7, 0.8, material=m_light)
    slats = [crate]
    for sx in (-1, 1):
        for dy in (-0.25, 0.25):
            slats.append(mw.box(0.02, 0.1, 0.82, material=m_timber).place("center", at=mw.Point(sx * 0.405, dy, 0.0)))
            slats.append(mw.box(0.82, 0.1, 0.02, material=m_timber).place("center", at=mw.Point(0.0, dy, sx * 0.405)))
    crate = mw.merge("crate", slats).place("bottom", at=mw.ORIGIN)
    yard.append(copy_of(crate, "crate_1").move(right=11.3, back=CZ + 0.9))
    yard.append(copy_of(crate, "crate_2").turn(8.0, about="up").move(right=12.25, back=CZ + 1.0))
    yard.append(copy_of(crate, "crate_3").turn(-20.0, about="up").move(right=11.8, back=CZ + 0.95, up=0.7))
    rrng = mw.Random(seed + 70)
    for i, (x, z, w, h) in enumerate([(-7.6, 11.3, 1.1, 0.6), (9.4, 11.6, 0.8, 0.45), (-12.6, 10.9, 0.7, 0.4), (12.9, 2.2, 1.0, 0.55),
                                      (-11.2, 1.9, 0.75, 0.4), (6.2, 11.0, 0.5, 0.3)]):
        yard.append(
            mw.rock(w, h, seed=seed + 80 + i, kind="boulder", sink=0.05, budget=140, name=f"field_stone_{i + 1}")
            .turn(rrng.uniform(0, 360), about="up").place("bottom", at=mw.Point(x, -0.05, z))
            .cover(PAL.moss, kind="moss", facing="up", within=55.0, amount=0.5, sheltered=False, seed=seed + 90 + i))

    return [
        ground, banks, road,
        gate_front, gate_back, gate_body, gate_roof, lining_l, lining_r, arch_front, arch_back, ribs, portcullis,
        corbels_g, gate_top, merlons_f, merlons_b,
        shield, chevron, deck, bridge, bridge_chains, chain_groups,
        sides, yard,
    ]
