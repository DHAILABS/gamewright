"""Animated human skeleton with a rusty sword: about two hundred separate bones, modelled one by one from the toes up, on a 20-bone rig with eleven clips: walk, idle, rattle, attack, strike, thrust, jump, laugh, cheer, bow and collapse."""

from __future__ import annotations

import math
import os

import meshwright as mw

PAL = mw.palette({"bone": "#d8cfb6", "socket": "#2b2620", "rust": "#7a4a2c", "grip": "#4a3526"})

# For close-up pictures while working: SKEL_ONLY=foot_l,shin_l builds just those bones' pieces.
ONLY = {n for n in os.environ.get("SKEL_ONLY", "").split(",") if n}


def build(seed: int = 0) -> mw.Asset:
    bone_mat = mw.material(mw.image("old_bone", size=0.3, kind="stone", relief=0.3, rotate=90), grime=0.45, seed=seed)
    dark = mw.material("plaster", tint=PAL.socket, grime=0.8, seed=seed + 1)
    iron = mw.material("cast_iron", coating="rust", wear=1.0, grime=0.8, seed=seed + 2)
    grip = mw.material("leather", tint=PAL.grip, wear=0.5, grime=0.5, seed=seed + 3)
    P = mw.Point

    # ================================================================ the rig
    pelvis = mw.bone("pelvis", (0, 0.94, 0), (0, 1.04, 0))
    spine = mw.bone("spine", pelvis.tail, (0, 1.24, 0.01), parent=pelvis)
    chest = mw.bone("chest", spine.tail, (0, 1.48, 0.0), parent=spine)
    neck = mw.bone("neck", chest.tail, (0, 1.57, 0.01), parent=chest)
    head = mw.bone("head", neck.tail, (0, 1.78, 0.02), parent=neck)
    jaw = mw.bone("jaw", (0, 1.648, -0.005), (0, 1.575, 0.085), parent=head)  # hinged in front of the ears
    bones = [pelvis, spine, chest, neck, head, jaw]
    arm: dict[str, tuple[mw.Bone, mw.Bone, mw.Bone]] = {}
    leg: dict[str, tuple[mw.Bone, mw.Bone, mw.Bone]] = {}
    for side, sx in (("l", 1.0), ("r", -1.0)):
        upper = mw.bone(f"upper_arm_{side}", (sx * 0.20, 1.44, 0.0), (sx * 0.225, 1.14, -0.01), parent=chest)
        fore = mw.bone(f"forearm_{side}", upper.tail, (sx * 0.235, 0.88, 0.03), parent=upper)
        hand = mw.bone(f"hand_{side}", fore.tail, (sx * 0.24, 0.78, 0.04), parent=fore)
        thigh = mw.bone(f"thigh_{side}", (sx * 0.095, 0.92, 0.0), (sx * 0.085, 0.50, 0.035), parent=pelvis)
        shin = mw.bone(f"shin_{side}", thigh.tail, (sx * 0.08, 0.075, 0.0), parent=thigh)
        foot = mw.bone(f"foot_{side}", shin.tail, (sx * 0.085, 0.03, 0.16), parent=shin)
        arm[side] = (upper, fore, hand)
        leg[side] = (thigh, shin, foot)
        bones += [upper, fore, hand, thigh, shin, foot]
    rig = mw.skeleton("skeleton_rig", *bones, root=pelvis)

    # ================================================================ helpers
    # Every piece is rigid on one rig bone. Pieces are collected per rig bone and merged at the end.
    pieces: dict[str, list[mw.Part]] = {}

    def add(part: mw.Part, b: mw.Bone) -> None:
        pieces.setdefault(b.name, []).append(part.on(b))

    def knob(at, r: float, b: mw.Bone, sides: int = 6, mat=None) -> None:
        """A rounded lump: joint ends, knuckles, bumps where muscles held on."""
        add(
            mw.lathe([(0.0, 0.0), (r * 0.75, r * 0.3), (r, r), (r * 0.75, r * 1.7), (0.0, r * 2)], sides=sides, material=mat or bone_mat)
            .smooth(60.0).place("center", at=P(*at)),
            b,
        )

    def shaft(points, radii, b: mw.Bone, sides: int = 6, closed: bool = False) -> None:
        """A bone shaft through points, with its own thickness at each point."""
        path = mw.path(*points, closed=closed)
        if isinstance(radii, (int, float)):
            add(mw.tube(path, radii, sides=sides, material=bone_mat).smooth(50.0), b)
        else:
            add(mw.tube(path, radii[0], radii=list(radii), sides=sides, material=bone_mat).smooth(50.0), b)

    def stick(a, c, r: float, b: mw.Bone, sides: int = 5, mat=None) -> None:
        add(mw.rod(P(*a), P(*c), r, sides=sides, material=mat or bone_mat), b)

    def block(w: float, h: float, d: float, at, b: mw.Bone, bevel: float = 0.004, mat=None, yaw: float = 0.0) -> None:
        part = mw.box(w, h, d, material=mat or bone_mat, bevel=bevel)
        if yaw:
            part = part.turn(yaw, about="up")
        add(part.place("center", at=P(*at)), b)

    # ================================================================ feet
    def foot_bones(sx: float, foot: mw.Bone, shin: mw.Bone) -> None:
        ax = shin.tail.x
        m = -sx  # towards the body's middle line
        # Heel bone: the biggest bone of the foot, reaching back and down to the ground.
        add(mw.box(0.036, 0.050, 0.078, material=bone_mat, bevel=0.014).place("bottom", at=P(ax + sx * 0.004, 0.0, -0.022)), foot)
        knob((ax + sx * 0.004, 0.02, -0.056), 0.017, foot)
        # Ankle bone, which the shin sits on.
        knob((ax, 0.057, 0.004), 0.022, foot, sides=8)
        # The arch: one bone on the inner side, one on the outer, then a row of three small ones.
        block(0.028, 0.022, 0.024, (ax + m * 0.010, 0.050, 0.036), foot, bevel=0.007)
        block(0.024, 0.024, 0.034, (ax + sx * 0.017, 0.034, 0.040), foot, bevel=0.007)
        for k in range(3):
            block(0.0125, 0.020 - k * 0.002, 0.020, (ax + m * (0.019 - k * 0.0135), 0.047 - k * 0.004, 0.062), foot, bevel=0.004)
        # Five long bones fan out and slope down to the ball of the foot; toes carry on from them.
        for k in range(5):  # 0 is the big toe
            big = k == 0
            x0 = ax + m * (0.021 - k * 0.0115)
            x1 = ax + m * (0.033 - k * 0.0170)
            z1 = 0.148 - (0.0 if k < 2 else (k - 1) * 0.011)
            start, end = (x0, 0.045 - k * 0.006, 0.072), (x1, 0.014, z1)
            r = 0.0085 if big else 0.0058
            shaft([start, ((x0 + x1) / 2, 0.034 - k * 0.004, (0.072 + z1) / 2), end], [r * 1.25, r * 0.85, r * 1.2], foot, sides=5)
            knob(end, r * 1.55, foot, sides=6)
            lens = (0.030, 0.023) if big else tuple(v * (1.0 - 0.07 * (k - 1)) for v in (0.024, 0.014, 0.011))
            x, y, z = x1, 0.014, z1
            splay = (k - 1.2) * 0.09 * -m
            for j, ln in enumerate(lens):
                rj = (0.0075 if big else 0.0048) * (1.0 - 0.14 * j)
                nx, ny, nz = x + splay * ln, max(rj, y - 0.0035), z + ln
                last = j == len(lens) - 1
                shaft([(x, y, z), ((x + nx) / 2, (y + ny) / 2, (z + nz) / 2), (nx, ny, nz)], [rj * 1.2, rj * 0.8, rj * (0.75 if last else 1.15)], foot, sides=5)
                x, y, z = nx, ny, nz

    # ================================================================ shins and knees
    def shin_bones(sx: float, thigh: mw.Bone, shin: mw.Bone) -> None:
        k, a = shin.head, shin.tail
        m = -sx
        # Shin bone: a wide flat top for the knee, a three-sided shaft, a flare and an inner ankle bump.
        add(
            mw.loft(
                [
                    mw.section((k.x, k.y - 0.004, k.z - 0.004), 0.066, 0.046),
                    mw.section((k.x, k.y - 0.012, k.z - 0.004), 0.078, 0.054),
                    mw.section((k.x, k.y - 0.034, k.z - 0.002), 0.054, 0.042, round=0.8),
                    mw.section((k.x + m * 0.002, k.y - 0.075, k.z + 0.004), 0.032, 0.036, round=0.5),
                    mw.section(((k.x + a.x) / 2 + m * 0.002, (k.y + a.y) / 2, (k.z + a.z) / 2 + 0.004), 0.026, 0.030, round=0.4),
                    mw.section((a.x, a.y + 0.075, a.z + 0.002), 0.025, 0.026, round=0.7),
                    mw.section((a.x, a.y + 0.030, a.z), 0.036, 0.032, round=0.9),
                    mw.section((a.x + m * 0.003, a.y + 0.006, a.z), 0.050, 0.038, round=0.9),
                    mw.section((a.x + m * 0.004, a.y - 0.002, a.z), 0.040, 0.030, round=1.0),
                ],
                sides=8, material=bone_mat,
            ).smooth(55.0),
            shin,
        )
        knob((k.x, k.y - 0.045, k.z + 0.02), 0.012, shin)                 # the bump under the kneecap
        knob((a.x + m * 0.024, a.y - 0.006, a.z + 0.002), 0.0125, shin)     # inner ankle
        # Calf bone: thin, on the outside, ending in the outer ankle bump.
        shaft(
            [(k.x + sx * 0.036, k.y - 0.058, k.z - 0.020), ((k.x + a.x) / 2 + sx * 0.031, (k.y + a.y) / 2, -0.006), (a.x + sx * 0.028, a.y + 0.012, a.z - 0.008)],
            [0.0090, 0.0056, 0.0080], shin, sides=5,
        )
        knob((k.x + sx * 0.036, k.y - 0.052, k.z - 0.020), 0.0125, shin)   # the calf bone's head, below the knee
        knob((a.x + sx * 0.028, a.y - 0.008, a.z - 0.008), 0.0115, shin)
        # Kneecap, riding on the thigh bone.
        add(
            mw.lathe([(0.0, 0.0), (0.016, 0.003), (0.021, 0.008), (0.014, 0.014), (0.0, 0.016)], sides=8, material=bone_mat)
            .smooth(60.0).turn(90.0, about="left").place("center", at=P(k.x, k.y + 0.012, k.z + 0.036)),
            thigh,
        )

    # ================================================================ thigh bones
    def thigh_bones(sx: float, thigh: mw.Bone) -> None:
        h, k = thigh.head, thigh.tail
        # Ball head in the hip socket, a neck out to the side, the big bump below it, then the shaft
        # slanting back in to the knee, where it ends in two rounded runners.
        knob((h.x, h.y, h.z), 0.025, thigh, sides=8)
        stick((h.x, h.y, h.z), (h.x + sx * 0.045, h.y - 0.026, h.z - 0.006), 0.015, thigh, sides=6)
        knob((h.x + sx * 0.055, h.y - 0.012, h.z - 0.010), 0.021, thigh, sides=7)
        knob((h.x + sx * 0.022, h.y - 0.055, h.z - 0.012), 0.011, thigh)
        shaft(
            [(h.x + sx * 0.047, h.y - 0.030, h.z - 0.006), (h.x + sx * 0.034, h.y - 0.17, h.z + 0.022), (k.x + sx * 0.008, k.y + 0.11, k.z + 0.006), (k.x, k.y + 0.040, k.z - 0.002)],
            [0.021, 0.0165, 0.018, 0.027], thigh, sides=8,
        )
        for off in (0.021, -0.021):
            knob((k.x + off, k.y + 0.014, k.z - 0.008), 0.024, thigh, sides=8)

    # ================================================================ hips
    def hip_bones() -> None:
        for sx in (1.0, -1.0):
            # Hip blade: a curved plate that flares up and out from the socket.
            blade = [(-0.082, -0.004), (-0.104, 0.058), (-0.082, 0.108), (-0.040, 0.134), (0.012, 0.138), (0.060, 0.112), (0.090, 0.052), (0.060, -0.006), (0.004, -0.040)]
            if sx < 0:
                blade = [(-x, y) for x, y in reversed(blade)]
            add(
                mw.extrude(blade, 0.016, material=bone_mat, bevel=0.006)
                .turn(sx * -46.0, about="up").turn(sx * -16.0, about="front")
                .place("center", at=P(sx * 0.098, 1.004, -0.028)),
                pelvis,
            )
            # Socket for the thigh bone.
            add(
                mw.lathe([(0.018, 0.0), (0.031, 0.004), (0.033, 0.014), (0.022, 0.020)], sides=8, material=bone_mat)
                .smooth(60.0).turn(sx * -90.0, about="front").place("center", at=P(sx * 0.082, 0.922, -0.002)),
                pelvis,
            )
            # The ring below: back down to the sitting bone, forward to the front joint, up again.
            shaft(
                [(sx * 0.080, 0.905, -0.022), (sx * 0.066, 0.842, -0.034), (sx * 0.036, 0.832, 0.022), (sx * 0.013, 0.872, 0.064), (sx * 0.052, 0.910, 0.040)],
                [0.013, 0.015, 0.011, 0.011, 0.010], pelvis, sides=6, closed=True,
            )
        block(0.022, 0.034, 0.018, (0, 0.872, 0.066), pelvis, bevel=0.005)
        # Sacrum and tailbone: a wedge between the blades at the back.
        add(
            mw.loft(
                [mw.section((0, 1.045, -0.040), 0.100, 0.044, round=0.5), mw.section((0, 0.990, -0.066), 0.078, 0.032, round=0.5),
                 mw.section((0, 0.930, -0.074), 0.042, 0.022, round=0.6), mw.section((0, 0.885, -0.060), 0.020, 0.014), mw.section((0, 0.862, -0.044), 0.008, 0.008)],
                sides=8, material=bone_mat,
            ).smooth(55.0),
            pelvis,
        )
        for i in range(4):
            block(0.012, 0.010, 0.010, (0, 1.020 - i * 0.030, -0.085 + i * 0.002), pelvis, bevel=0.003)

    # ================================================================ backbone
    def spine_z(y: float) -> float:
        """The backbone's S-curve, seen from the side: hollow at the waist, rounded at the chest."""
        if y <= 1.48:
            return -0.048 + 0.018 * math.cos(2 * math.pi * (y - 1.04) / 0.44)
        return -0.030 + (y - 1.48) * 0.08

    def vertebra(y: float, r: float, h: float, b: mw.Bone, wings: float, tail: float) -> None:
        z = spine_z(y)
        add(mw.cylinder(r, h, sides=8, material=bone_mat).smooth(50.0).place("center", at=P(0, y, z)), b)
        # The spike at the back, and a short wing to each side.
        stick((0, y, z - r * 0.8), (0, y - tail * 0.45, z - r - tail), 0.0055, b, sides=4)
        if wings:
            stick((-r - wings, y, z - r * 0.9), (r + wings, y, z - r * 0.9), 0.005, b, sides=4)

    def backbone() -> None:
        for i in range(5):       # waist: five big ones
            y = 1.060 + i * 0.038
            vertebra(y, 0.027 - i * 0.0008, 0.029, spine, wings=0.022, tail=0.026)
        for i in range(12):      # chest: twelve, each carrying a pair of ribs
            y = 1.250 + i * 0.0198
            vertebra(y, 0.022 - i * 0.0006, 0.015, chest, wings=0.012, tail=0.024)
        for i in range(7):       # neck: seven small ones
            y = 1.492 + i * 0.0205
            vertebra(y, 0.0155 - i * 0.0004, 0.015, neck, wings=0.010 if i < 6 else 0.020, tail=0.012 if i else 0.022)

    # ================================================================ ribs, breastbone, shoulders
    def breast_z(y: float) -> float:
        return 0.084 + (1.435 - y) * 0.15

    def ribcage() -> None:
        add(
            mw.loft(
                [mw.section((0, 1.438, 0.083), 0.062, 0.016, round=0.4), mw.section((0, 1.392, 0.091), 0.044, 0.014, round=0.4),
                 mw.section((0, 1.380, 0.093), 0.034, 0.013, round=0.4), mw.section((0, 1.290, 0.107), 0.036, 0.012, round=0.4),
                 mw.section((0, 1.250, 0.112), 0.022, 0.010, round=0.5), mw.section((0, 1.215, 0.113), 0.008, 0.006)],
                sides=6, material=bone_mat,
            ),
            chest,
        )
        widths = [0.062, 0.088, 0.107, 0.120, 0.129, 0.135, 0.139, 0.140, 0.137, 0.130, 0.108, 0.086]
        for i in range(12):   # 0 is the top pair
            y = 1.250 + (11 - i) * 0.0198
            zs = spine_z(y)
            w = widths[i]
            for sx in (1.0, -1.0):
                back = [(sx * 0.024, y, zs - 0.012), (sx * w * 0.60, y + 0.004, zs - 0.040), (sx * w * 0.96, y - 0.010 - i * 0.002, zs - 0.012)]
                if i < 7:      # true ribs: round to the breastbone
                    ye = 1.412 - i * 0.027
                    drop = y - ye
                    pts = back + [(sx * w, y - drop * 0.55, 0.030), (sx * w * 0.74, y - drop * 0.98, breast_z(ye) - 0.012), (sx * 0.020, ye, breast_z(ye))]
                    if i > 3:  # the lower ones dip and climb back up to it
                        pts[-2] = (sx * w * 0.70, ye - 0.020 - (i - 4) * 0.008, breast_z(ye) - 0.004)
                    radii = [0.0085, 0.0075, 0.0078, 0.0078, 0.0070, 0.0062]
                elif i < 10:   # false ribs: join the rib above, short of the breastbone
                    ex, ey = sx * (0.050 + (i - 7) * 0.026), 1.222 - (i - 7) * 0.010
                    pts = back + [(sx * w, y - 0.050, 0.022), (sx * w * 0.80, ey - 0.012, 0.086 - (i - 7) * 0.010), (ex, ey, 0.108 - (i - 7) * 0.012)]
                    radii = [0.0085, 0.0075, 0.0078, 0.0075, 0.0065, 0.0055]
                else:          # floating ribs: stop at the side
                    pts = back + [(sx * w * 1.02, y - 0.040, 0.012)]
                    radii = [0.0080, 0.0070, 0.0068, 0.0040]
                shaft(pts, radii, chest, sides=4)
        for sx in (1.0, -1.0):
            # Collarbone: a shallow S from the breastbone out to the shoulder.
            shaft([(sx * 0.022, 1.436, 0.086), (sx * 0.078, 1.452, 0.096), (sx * 0.150, 1.458, 0.050), (sx * 0.198, 1.468, 0.004)], [0.011, 0.008, 0.008, 0.010], chest, sides=6)
            # Shoulder blade: a flat triangle on the back, with a ridge running out to the shoulder tip.
            tri = [(-0.052, 0.070), (0.050, 0.078), (0.046, 0.018), (0.004, -0.088), (-0.040, -0.012)]
            if sx > 0:
                tri = [(-x, y) for x, y in reversed(tri)]
            add(
                mw.extrude(tri, 0.008, material=bone_mat, bevel=0.003)
                .turn(sx * -26.0, about="up")
                .place("center", at=P(sx * 0.112, 1.372, -0.098)),
                chest,
            )
            shaft([(sx * 0.066, 1.418, -0.104), (sx * 0.150, 1.448, -0.080), (sx * 0.206, 1.470, -0.022)], [0.006, 0.008, 0.010], chest, sides=5)
            knob((sx * 0.208, 1.470, -0.010), 0.014, chest)
            knob((sx * 0.178, 1.440, -0.024), 0.020, chest, sides=7)   # the shallow socket for the arm

    # ================================================================ arms and hands
    def arm_bones(sx: float, upper: mw.Bone, fore: mw.Bone, hand: mw.Bone, curl: tuple[float, float, float]) -> None:
        s, e, w = upper.head, upper.tail, fore.tail
        m = -sx
        knob((s.x + m * 0.004, s.y, s.z), 0.026, upper, sides=8)
        knob((s.x + sx * 0.014, s.y - 0.012, s.z + 0.004), 0.015, upper)
        shaft(
            [(s.x, s.y - 0.018, s.z), ((s.x + e.x) / 2 + sx * 0.004, (s.y + e.y) / 2, (s.z + e.z) / 2 - 0.004), (e.x, e.y + 0.050, e.z), (e.x, e.y + 0.010, e.z)],
            [0.020, 0.0135, 0.0150, 0.0210], upper, sides=7,
        )
        knob((e.x + m * 0.024, e.y + 0.006, e.z), 0.013, upper)   # the inner elbow bump
        knob((e.x + sx * 0.016, e.y + 0.002, e.z + 0.004), 0.014, upper)
        # Forearm: the elbow bone with its hook at the back, and the bone that carries the wrist.
        shaft(
            [(e.x + m * 0.006, e.y + 0.026, e.z - 0.022), (e.x + m * 0.006, e.y - 0.012, e.z - 0.012), ((e.x + w.x) / 2 + m * 0.010, (e.y + w.y) / 2, (e.z + w.z) / 2 - 0.010), (w.x + m * 0.012, w.y + 0.012, w.z - 0.012)],
            [0.012, 0.0125, 0.0078, 0.0058], fore, sides=6,
        )
        knob((w.x + m * 0.013, w.y + 0.004, w.z - 0.013), 0.0085, fore)
        shaft(
            [(e.x + sx * 0.012, e.y - 0.010, e.z + 0.008), ((e.x + w.x) / 2 + sx * 0.012, (e.y + w.y) / 2, (e.z + w.z) / 2 + 0.008), (w.x + sx * 0.004, w.y + 0.030, w.z + 0.008), (w.x + sx * 0.004, w.y + 0.006, w.z + 0.006)],
            [0.0105, 0.0075, 0.0090, 0.0140], fore, sides=6,
        )
        # Wrist: two rows of small bones. The hand hangs with the palm towards the leg, thumb forward.
        for row in range(2):
            for c in range(4 - row):
                block(0.013, 0.012, 0.0115, (w.x, w.y - 0.008 - row * 0.014, w.z - 0.018 + (c + row * 0.5) * 0.0125), hand, bevel=0.004)
        # Four fingers: a long bone in the palm, then three finger bones that curl towards the palm.
        scale = (0.94, 1.0, 0.93, 0.76)   # index, middle, ring, little
        for f in range(4):
            z0 = w.z + 0.019 - f * 0.0125
            z1 = w.z + 0.026 - f * 0.0172
            ky = w.y - 0.100 + (0.0, 0.0, 0.004, 0.012)[f]
            shaft([(w.x, w.y - 0.034, z0), (w.x + sx * 0.003, (w.y - 0.034 + ky) / 2, (z0 + z1) / 2), (w.x, ky, z1)], [0.0058, 0.0042, 0.0058], hand, sides=5)
            knob((w.x, ky, z1), 0.0068, hand)
            x, y, ang = w.x, ky, 0.0
            for j, ln in enumerate((0.040, 0.025, 0.018)):
                ang += math.radians(curl[j])
                ln *= scale[f]
                nx, ny = x + m * math.sin(ang) * ln, y - math.cos(ang) * ln
                rj = 0.0050 - j * 0.0006
                shaft([(x, y, z1), ((x + nx) / 2, (y + ny) / 2, z1), (nx, ny, z1)], [rj * 1.2, rj * 0.8, rj * (0.7 if j == 2 else 1.15)], hand, sides=5)
                x, y = nx, ny
        # Thumb: set forward of the palm, two bones.
        t0, t1 = (w.x + m * 0.004, w.y - 0.022, w.z + 0.026), (w.x + m * 0.014, w.y - 0.058, w.z + 0.050)
        shaft([t0, ((t0[0] + t1[0]) / 2, (t0[1] + t1[1]) / 2, (t0[2] + t1[2]) / 2), t1], [0.0068, 0.0050, 0.0066], hand, sides=5)
        t2 = (t1[0] + m * 0.012, t1[1] - 0.030, t1[2] + 0.006)
        t3 = (t2[0] + m * 0.012, t2[1] - 0.020, t2[2] - 0.004)
        stick(t1, t2, 0.0052, hand)
        stick(t2, t3, 0.0044, hand)

    # ================================================================ skull and jaw
    def skull() -> None:
        # Braincase: longer front to back than it is wide, flattened underneath.
        add(
            mw.loft(
                [mw.section((0, 1.690, -0.100), 0.030, 0.030), mw.section((0, 1.694, -0.088), 0.092, 0.086), mw.section((0, 1.702, -0.052), 0.136, 0.124),
                 mw.section((0, 1.706, -0.004), 0.150, 0.136), mw.section((0, 1.710, 0.042), 0.138, 0.120), mw.section((0, 1.714, 0.074), 0.116, 0.100),
                 mw.section((0, 1.716, 0.092), 0.080, 0.060)],
                sides=16, material=bone_mat,
            ).smooth(60.0),
            head,
        )
        # The face: one solid mass from the brow down to the upper jaw. The sockets are set into it.
        add(
            mw.loft(
                [mw.section((0, 1.704, 0.046), 0.112, 0.076, round=0.7), mw.section((0, 1.668, 0.050), 0.122, 0.074, round=0.7),
                 mw.section((0, 1.640, 0.050), 0.106, 0.074, round=0.7), mw.section((0, 1.614, 0.050), 0.078, 0.066, round=0.8)],
                sides=10, material=bone_mat,
            ).smooth(55.0),
            head,
        )
        # Brow, the rims of the eye sockets and the dark hollows inside them.
        shaft([(-0.060, 1.692, 0.070), (-0.032, 1.699, 0.090), (0.0, 1.696, 0.094), (0.032, 1.699, 0.090), (0.060, 1.692, 0.070)], 0.0085, head, sides=5)
        for sx in (1.0, -1.0):
            c = P(sx * 0.033, 1.672, 0.084)
            stick((c.x, c.y, 0.060), (c.x, c.y, 0.0885), 0.0175, head, sides=7, mat=dark)
            # Cheekbone, and the thin arch running back from it to the ear.
            knob((sx * 0.052, 1.650, 0.072), 0.0105, head, sides=7)
            shaft([(sx * 0.056, 1.652, 0.064), (sx * 0.068, 1.655, 0.026), (sx * 0.066, 1.652, -0.012)], [0.0065, 0.0048, 0.0060], head, sides=5)
            knob((sx * 0.062, 1.640, -0.030), 0.011, head)           # the bump behind the ear
            stick((sx * 0.050, 1.660, 0.074), (sx * 0.026, 1.640, 0.082), 0.007, head, sides=4)   # under the socket
        # Bridge of the nose, and the pear-shaped opening below it.
        block(0.016, 0.026, 0.012, (0, 1.668, 0.092), head, bevel=0.004)
        add(mw.box(0.026, 0.032, 0.012, material=dark, taper=(0.35, 1.0)).place("center", at=P(0, 1.640, 0.0885)), head)
        stick((-0.016, 1.627, 0.088), (-0.006, 1.652, 0.094), 0.0045, head, sides=4)
        stick((0.016, 1.627, 0.088), (0.006, 1.652, 0.094), 0.0045, head, sides=4)
        # Upper jaw, fixed to the skull, with a horseshoe of teeth.
        add(
            mw.loft(
                [mw.section((0, 1.634, 0.020), 0.090, 0.040, round=0.6), mw.section((0, 1.628, 0.060), 0.074, 0.040, round=0.7), mw.section((0, 1.622, 0.086), 0.046, 0.032, round=0.8),
                 mw.section((0, 1.620, 0.094), 0.024, 0.022)],
                sides=8, material=bone_mat,
            ).smooth(55.0),
            head,
        )
        teeth(1.6025, 0.031, 0.034, 0.058, head, up=False)
        # A plate under the braincase closes the gap round the top of the backbone.
        add(mw.cylinder(0.034, 0.012, sides=8, material=bone_mat).place("center", at=P(0, 1.640, -0.022)), head)

    def teeth(y: float, rx: float, rz: float, cz: float, b: mw.Bone, up: bool) -> None:
        """Fourteen teeth round a horseshoe: narrow at the front, broad at the back."""
        for i in range(14):
            a = math.radians(-78.0 + i * 12.0)
            front = abs(i - 6.5) < 3
            w, h = (0.0068, 0.0125) if front else (0.0085, 0.0095)
            tooth = mw.box(w, h, 0.0075 if front else 0.0095, material=bone_mat, taper=(0.8, 0.8)).turn(math.degrees(a), about="up")
            if not up:
                tooth = tooth.turn(180.0, about="front")
            add(tooth.place("bottom" if up else "top", at=P(rx * math.sin(a), y, cz + rz * math.cos(a))), b)

    def jaw_bones() -> None:
        for sx in (1.0, -1.0):
            # The upright part, from the hinge down to the jaw's corner.
            add(mw.box(0.009, 0.082, 0.028, material=bone_mat, bevel=0.003).turn(sx * 4.0, about="front").place("center", at=P(sx * 0.057, 1.612, 0.0)), jaw)
            knob((sx * 0.060, 1.652, -0.004), 0.009, jaw)
        # The body of the jaw: a deep bar round to the chin.
        pts = [(0.053, 1.580, 0.004), (0.046, 1.575, 0.040), (0.030, 1.572, 0.074), (0.0, 1.570, 0.090), (-0.030, 1.572, 0.074), (-0.046, 1.575, 0.040), (-0.053, 1.580, 0.004)]
        add(mw.sweep(mw.rect(0.011, 0.022, round=0.004), mw.path(*pts), material=bone_mat).smooth(50.0), jaw)
        block(0.030, 0.016, 0.014, (0, 1.561, 0.091), jaw, bevel=0.005)
        teeth(1.5805, 0.029, 0.032, 0.056, jaw, up=True)

    # ================================================================ put it together
    foot_bones(1.0, leg["l"][2], leg["l"][1])
    foot_bones(-1.0, leg["r"][2], leg["r"][1])
    shin_bones(1.0, leg["l"][0], leg["l"][1])
    shin_bones(-1.0, leg["r"][0], leg["r"][1])
    thigh_bones(1.0, leg["l"][0])
    thigh_bones(-1.0, leg["r"][0])
    hip_bones()
    backbone()
    ribcage()
    arm_bones(1.0, *arm["l"], curl=(14.0, 22.0, 18.0))    # the free hand hangs loose
    arm_bones(-1.0, *arm["r"], curl=(58.0, 80.0, 62.0))   # the sword hand is closed round the grip
    skull()
    jaw_bones()

    # The sword lies in the closed right hand, blade forward.
    hr = arm["r"][2]
    g = P(hr.head.x + 0.021, hr.head.y - 0.124, hr.head.z + 0.004)
    sword = [
        mw.rod(P(g.x, g.y, g.z - 0.060), P(g.x, g.y, g.z + 0.064), 0.0125, sides=7, material=grip),
        mw.lathe([(0.0, 0.0), (0.019, 0.006), (0.022, 0.018), (0.014, 0.030), (0.0, 0.034)], sides=8, material=iron).turn(90.0, about="left").place("center", at=P(g.x, g.y, g.z - 0.076)),
        mw.box(0.022, 0.170, 0.022, material=iron, bevel=0.006).place("center", at=P(g.x, g.y, g.z + 0.075)),
        mw.loft(
            [mw.section((g.x, g.y, g.z + 0.086), 0.010, 0.054, round=0.0), mw.section((g.x, g.y, g.z + 0.50), 0.008, 0.046, round=0.0),
             mw.section((g.x, g.y, g.z + 0.78), 0.006, 0.034, round=0.0), mw.section((g.x, g.y, g.z + 0.86), 0.002, 0.004, round=0.0)],
            sides=4, material=iron,
        ),
    ]

    # ================================================================ clips
    walk = mw.walk(
        rig,
        legs=[mw.leg(*leg["l"]), mw.leg(*leg["r"])],
        seconds=1.1, stride=0.52, lift=0.09,
        lands={"thigh_l": 0.0, "thigh_r": 0.5},
        down=0.62, body_bob=0.018, body_roll=2.0, name="walk",
    )
    keys = {}
    for t, pose in walk.keys.items():   # arms swing against the legs; the head lolls; the jaw hangs
        ph = 2 * math.pi * t / walk.seconds
        s = math.sin(ph)
        keys[t] = pose.merge(mw.pose(
            upper_arm_l=("right", -22.0 * s), forearm_l=("right", 14.0 + 10.0 * -s),
            upper_arm_r=("right", 14.0 * s + 8.0), forearm_r=("right", 30.0),
            chest=("up", 5.0 * s), head=[("up", -4.0 * s), ("front", 3.0 * math.sin(2 * ph))],
            jaw=("right", -4.0 - 3.0 * math.sin(2 * ph)),
        ))
    walk = walk.with_keys(keys)

    idle = mw.clip("idle", 3.0, {
        0.0: mw.pose(forearm_r=("right", 25.0), forearm_l=("right", 10.0)),
        0.8: mw.pose(spine=("front", 2.5), chest=("up", 4.0), head=("up", 14.0), forearm_r=("right", 30.0), forearm_l=("right", 12.0), jaw=("right", -3.0)),
        1.6: mw.pose(spine=("front", -2.0), chest=("up", -3.0), head=[("up", -16.0), ("front", 5.0)], forearm_r=("right", 22.0), forearm_l=("right", 10.0), jaw=("right", -8.0)),
        2.3: mw.pose(spine=("front", 1.0), head=("up", -4.0), forearm_r=("right", 26.0), forearm_l=("right", 12.0)),
    }, loop=True)

    rk = {}
    for i in range(16):   # the jaw chatters and the shoulders shake
        o = i % 2
        rk[i * 0.05] = mw.pose(jaw=("right", -16.0 if o else -1.0), head=("front", 3.0 if o else -3.0),
                               chest=("front", 2.0 if o else -2.0), upper_arm_l=("front", -6.0 if o else 0.0),
                               upper_arm_r=("front", 6.0 if o else 0.0), forearm_r=("right", 30.0), forearm_l=("right", 15.0))
    rattle = mw.clip("rattle", 0.8, rk, loop=True)

    attack = mw.clip("attack", 1.3, {   # up over the shoulder, down across the body, recover
        0.0: mw.pose(forearm_r=("right", 25.0)),
        0.35: mw.pose(spine=("up", -14.0), chest=("up", -14.0), upper_arm_r=("right", 150.0), forearm_r=("right", 70.0), upper_arm_l=("right", 20.0), jaw=("right", -14.0)),
        0.55: mw.pose(spine=[("up", 16.0), ("right", 10.0)], chest=("up", 16.0), upper_arm_r=("right", 55.0), forearm_r=("right", 12.0), upper_arm_l=("right", -25.0), jaw=("right", -18.0)),
        0.75: mw.pose(spine=[("up", 18.0), ("right", 14.0)], chest=("up", 18.0), upper_arm_r=("right", 20.0), forearm_r=("right", 5.0), upper_arm_l=("right", -30.0), jaw=("right", -8.0)),
        1.3: mw.pose(forearm_r=("right", 25.0)),
    }, loop=False)

    # ---- more clips. Turn signs: ("right", +) swings a hanging limb forward and tips an upright bone back.
    LEGS = 0.845   # thigh plus shin, metres

    def R(deg: float):
        return ("right", deg)

    def crouch(a: float, lean: float = 0.0, dz: float = 0.0, dy: float = 0.0) -> dict:
        """Both knees bent by `a` at the hip, feet flat, hips lowered to keep the feet on the ground."""
        d = {"root": mw.Point(0.0, dy - LEGS * (1 - math.cos(math.radians(a))), dz)}
        for sd in "lr":
            d[f"thigh_{sd}"], d[f"shin_{sd}"], d[f"foot_{sd}"] = R(a), R(-2 * a), R(a)
        if lean:
            d["spine"] = R(-lean)
        return d

    def lunge(front: float = 50.0, back: float = 34.0, dz: float = 0.28) -> dict:
        """Left foot forward with the knee over it, right leg straight out behind."""
        return {
            "root": mw.Point(0.0, -0.42 * (1 - math.cos(math.radians(front))), dz),
            "thigh_l": R(front), "shin_l": R(-front), "foot_l": R(0.0),
            "thigh_r": R(-back), "shin_r": R(0.0), "foot_r": R(back),
        }

    def P_(*dicts: dict, **more) -> mw.Pose:
        d: dict = {}
        for x in dicts:
            d.update(x)
        d.update(more)
        return mw.pose(**d)

    REST = {"forearm_r": R(25.0), "forearm_l": R(10.0)}

    jump = mw.clip("jump", 1.5, {   # sink, spring, tuck in the air, land deep, stand
        0.00: P_(REST),
        0.30: P_(crouch(48.0, lean=22.0), upper_arm_l=R(-45.0), upper_arm_r=R(-35.0), forearm_l=R(30.0), forearm_r=R(40.0), head=R(10.0), jaw=R(-4.0)),
        0.45: P_(crouch(4.0, dy=0.16), upper_arm_l=R(120.0), upper_arm_r=R(110.0), forearm_l=R(20.0), forearm_r=R(25.0), foot_l=R(-40.0), foot_r=R(-40.0), jaw=R(-10.0)),
        0.70: P_({"root": mw.Point(0, 0.52, 0)}, thigh_l=R(70.0), shin_l=R(-110.0), thigh_r=R(40.0), shin_r=R(-95.0), foot_l=R(-20.0), foot_r=R(-25.0),
                 upper_arm_l=R(165.0), upper_arm_r=R(160.0), forearm_r=R(20.0), hand_r=R(-60.0), head=R(12.0), jaw=R(-20.0)),
        0.95: P_({"root": mw.Point(0, 0.14, 0)}, thigh_l=R(18.0), shin_l=R(-20.0), thigh_r=R(12.0), shin_r=R(-16.0), foot_l=R(-30.0), foot_r=R(-30.0),
                 upper_arm_l=R(70.0), upper_arm_r=R(60.0), forearm_l=R(30.0), forearm_r=R(40.0), jaw=R(-8.0)),
        1.10: P_(crouch(56.0, lean=30.0), upper_arm_l=[("front", 35.0), R(10.0)], upper_arm_r=[("front", -35.0), R(10.0)], forearm_l=R(45.0), forearm_r=R(50.0), head=R(18.0), jaw=R(-2.0)),
        1.50: P_(REST),
    }, loop=False)

    strike = mw.clip("strike", 1.6, {   # step in, heave the sword up behind the head, chop down into a lunge
        0.00: P_(REST),
        0.40: P_(crouch(14.0, dz=-0.06), spine=[("up", -18.0), R(12.0)], chest=[("up", -16.0), R(8.0)], head=("up", 26.0),
                 upper_arm_r=R(172.0), forearm_r=R(95.0), hand_r=R(20.0), upper_arm_l=R(55.0), forearm_l=R(50.0), jaw=R(-22.0)),
        0.55: P_(crouch(10.0, dz=0.02), spine=[("up", -10.0), R(6.0)], chest=("up", -8.0), head=("up", 14.0), thigh_l=R(40.0), shin_l=R(-55.0),
                 upper_arm_r=R(165.0), forearm_r=R(60.0), upper_arm_l=R(30.0), forearm_l=R(40.0), jaw=R(-24.0)),
        0.68: P_(lunge(52.0, 36.0, 0.30), spine=[("up", 20.0), R(-26.0)], chest=[("up", 16.0), R(-14.0)], head=[("up", -24.0), R(22.0)],
                 upper_arm_r=R(62.0), forearm_r=R(6.0), hand_r=R(-28.0), upper_arm_l=R(-50.0), forearm_l=R(35.0), jaw=R(-26.0)),
        0.78: P_(lunge(56.0, 38.0, 0.32), spine=[("up", 24.0), R(-34.0)], chest=[("up", 18.0), R(-16.0)], head=[("up", -26.0), R(30.0)],
                 upper_arm_r=R(52.0), forearm_r=R(2.0), hand_r=R(-10.0), upper_arm_l=R(-60.0), forearm_l=R(30.0), jaw=R(-10.0)),
        1.05: P_(lunge(54.0, 37.0, 0.31), spine=[("up", 20.0), R(-30.0)], chest=[("up", 14.0), R(-14.0)], head=[("up", -20.0), R(26.0)],
                 upper_arm_r=R(54.0), forearm_r=R(8.0), hand_r=R(-10.0), upper_arm_l=R(-50.0), forearm_l=R(30.0), jaw=R(-4.0)),
        1.60: P_(REST),
    }, loop=False)

    thrust = mw.clip("thrust", 1.1, {   # draw the elbow back, then a straight stab with a lunge
        0.00: P_(REST),
        0.28: P_(crouch(16.0, dz=-0.05), spine=("up", -22.0), chest=("up", -18.0), head=("up", 36.0),
                 upper_arm_r=R(-50.0), forearm_r=R(115.0), hand_r=R(-20.0), upper_arm_l=R(70.0), forearm_l=R(20.0), jaw=R(-6.0)),
        0.42: P_(lunge(50.0, 36.0, 0.34), spine=[("up", 24.0), R(-12.0)], chest=("up", 20.0), head=[("up", -40.0), R(8.0)],
                 upper_arm_r=R(88.0), forearm_r=R(4.0), hand_r=R(-84.0), upper_arm_l=R(-55.0), forearm_l=R(25.0), jaw=R(-20.0)),
        0.62: P_(lunge(52.0, 37.0, 0.35), spine=[("up", 26.0), R(-14.0)], chest=("up", 20.0), head=[("up", -42.0), R(10.0)],
                 upper_arm_r=R(90.0), forearm_r=R(2.0), hand_r=R(-86.0), upper_arm_l=R(-60.0), forearm_l=R(25.0), jaw=R(-12.0)),
        1.10: P_(REST),
    }, loop=False)

    lk = {}
    for i in range(13):   # head thrown back, jaw clacking, ribs and shoulders heaving, free hand on the belly
        t = i * 0.15
        o = i % 2
        swell = math.sin(math.pi * i / 12)   # builds up and dies away so the loop closes
        lk[t] = P_(
            crouch(4.0 + 3.0 * o * swell),
            spine=R(6.0 + 10.0 * swell - 5.0 * o * swell), chest=R(4.0 + 8.0 * swell - 6.0 * o * swell),
            neck=R(10.0 * swell), head=[R(8.0 + 22.0 * swell - 6.0 * o), ("front", (4.0 if o else -4.0) * swell)],
            jaw=R(-3.0 - (24.0 if o else 4.0) * (0.3 + 0.7 * swell)),
            upper_arm_l=[R(18.0 + 6.0 * o * swell), ("front", 10.0)], forearm_l=[R(95.0), ("front", -40.0)],
            upper_arm_r=[R(-8.0 * swell), ("front", -(8.0 + 10.0 * o * swell))], forearm_r=R(22.0 + 10.0 * o * swell),
        )
    laugh = mw.clip("laugh", 1.8, lk, loop=True)

    ck = {}
    for i in range(9):   # sword thrust at the sky, pumping, with a hop on every beat
        t = i * 0.2
        o = i % 2
        ck[t] = P_(
            crouch(22.0, lean=6.0) if not o else crouch(2.0, dy=0.07),
            upper_arm_r=R(150.0 + 22.0 * o), forearm_r=R(28.0 - 22.0 * o), hand_r=R(-70.0),
            upper_arm_l=[R(140.0 * o + 20.0), ("front", 25.0)], forearm_l=R(70.0 - 50.0 * o),
            head=R(16.0 + 8.0 * o), jaw=R(-22.0 * o - 2.0), chest=R(4.0 + 6.0 * o),
            **({"foot_l": R(-30.0), "foot_r": R(-30.0)} if o else {}),
        )
    cheer = mw.clip("cheer", 1.6, ck, loop=True)

    bow = mw.clip("bow", 2.6, {   # a deep, mocking bow: free arm swept wide, sword held out behind
        0.0: P_(REST),
        0.5: P_(spine=R(8.0), chest=R(6.0), head=R(8.0), upper_arm_l=[("front", 70.0), R(20.0)], forearm_l=R(20.0),
                upper_arm_r=[("front", -30.0), R(-10.0)], forearm_r=R(20.0), thigh_r=R(-14.0), shin_r=R(-10.0), foot_r=R(24.0)),
        1.1: P_(crouch(10.0), spine=R(-48.0), chest=R(-30.0), neck=R(-8.0), head=R(14.0),
                upper_arm_l=[("front", 30.0), R(95.0)], forearm_l=[R(70.0), ("front", -30.0)],
                upper_arm_r=[("front", -50.0), R(-40.0)], forearm_r=R(10.0), hand_r=R(30.0), jaw=R(-4.0)),
        1.7: P_(crouch(12.0), spine=R(-52.0), chest=R(-32.0), neck=R(-4.0), head=[R(24.0), ("up", 14.0)],
                upper_arm_l=[("front", 30.0), R(100.0)], forearm_l=[R(75.0), ("front", -30.0)],
                upper_arm_r=[("front", -52.0), R(-44.0)], forearm_r=R(10.0), hand_r=R(30.0), jaw=R(-14.0)),
        2.6: P_(REST),
    }, loop=False)

    collapse = mw.clip("collapse", 1.8, {   # a shudder, the knees go, and it folds into a heap
        0.00: P_(REST),
        0.15: P_(REST, chest=("front", 4.0), head=("front", -6.0), jaw=R(-14.0)),
        0.30: P_(REST, chest=("front", -4.0), head=("front", 6.0), jaw=R(-2.0), upper_arm_l=("front", 8.0)),
        0.45: P_(crouch(12.0), chest=("front", 4.0), head=[("front", -8.0), R(-10.0)], jaw=R(-18.0), forearm_r=R(10.0), forearm_l=R(5.0)),
        0.80: P_(crouch(62.0, dz=-0.04), spine=R(-20.0), chest=R(-16.0), neck=R(-20.0), head=[R(-30.0), ("front", 14.0)], jaw=R(-26.0),
                 upper_arm_l=[R(20.0), ("front", 14.0)], upper_arm_r=[R(30.0), ("front", -30.0)], forearm_r=R(40.0), hand_r=R(20.0)),
        1.10: P_({"root": mw.Point(0.0, -0.64, -0.14), "thigh_l": R(108.0), "shin_l": R(-146.0), "foot_l": R(36.0),
                  "thigh_r": [R(92.0), ("front", -24.0)], "shin_r": R(-138.0), "foot_r": R(40.0)},
                 spine=R(-22.0), chest=[R(-16.0), ("front", 8.0)], neck=R(-24.0), head=[R(-34.0), ("front", 22.0)], jaw=R(-30.0),
                 upper_arm_l=[R(30.0), ("front", 26.0)], forearm_l=R(70.0), upper_arm_r=[R(40.0), ("front", -50.0)], forearm_r=R(60.0), hand_r=R(20.0)),
        1.30: P_({"root": mw.Point(0.0, -0.67, -0.16), "thigh_l": R(114.0), "shin_l": R(-150.0), "foot_l": R(36.0),
                  "thigh_r": [R(96.0), ("front", -28.0)], "shin_r": R(-142.0), "foot_r": R(42.0)},
                 spine=R(-30.0), chest=[R(-22.0), ("front", 12.0)], neck=R(-30.0), head=[R(-40.0), ("front", 30.0)], jaw=R(-34.0),
                 upper_arm_l=[R(36.0), ("front", 30.0)], forearm_l=R(84.0), upper_arm_r=[R(46.0), ("front", -56.0)], forearm_r=R(72.0), hand_r=R(30.0)),
    }, loop=False)
    collapse = collapse.with_keys({**collapse.keys, 1.8: collapse.keys[1.30]})


    merged = [mw.merge(f"{name}_bones", ps) for name, ps in pieces.items() if not ONLY or name in ONLY]
    extra = [] if ONLY else [mw.merge("sword", [p.on(hr) for p in sword])]
    return mw.asset(
        "skeleton_warrior",
        rig,
        *merged,
        *extra,
        budget=40000,
        palette=PAL,
        detail="low",
        style="realistic",
        textures=2048,
        clips=[] if ONLY else [walk, idle, rattle, attack, strike, thrust, jump, laugh, cheer, bow, collapse],
    )
