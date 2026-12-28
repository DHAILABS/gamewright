"""Two skeletons duel on a square of flagstones: a tall one with a rusty sword, and a short, broad
one with a bone club. One looping clip: they circle each other once, the tall one chops and the
broad one parries, then the broad one swings and the tall one sways back out of reach.

Shows (slice 28): two skeletons in one asset (`rigs=`), a second fighter drawn by the same code and
stretched shorter and wider (`part.scale` on each of its parts, its bones placed to match), a move
on a bone that is not the root (the pelvis drops to crouch and sways back), and a glb small enough
for a web page:

    uv run meshwright build examples/skeleton_duel.py --pack web
"""

from __future__ import annotations

import math
import random

import meshwright as mw

PAL = mw.palette({"bone": "#d9cfb4", "socket": "#2a2520", "rust": "#7a4a2c", "grip": "#4a3526", "flag": "#8a8478"})

FLOOR = 0.06      # flagstone thickness: the fighters stand on y = FLOOR
HOME = 0.68       # each fighter starts this far from the middle, facing the other
SINK = 0.003      # feet press 3 mm into the stone so they always touch it
TALL = (1.0, 1.0, 1.0)      # how each fighter is stretched across, up and front to back
BROAD = (1.28, 0.84, 1.2)


class Placed:
    """A bone of the fighter as drawn (head and tail where a 1.76 m fighter at the origin facing +Z
    has them) and as placed in the scene (`bone`, through the fighter's `where`)."""

    def __init__(self, bone: mw.Bone, head: mw.Point, tail: mw.Point) -> None:
        self.bone, self.head, self.tail = bone, head, tail


# ---------------------------------------------------------------- one fighter
def fighter(tag: str, mats: dict[str, mw.Material], weapon: str, size: tuple[float, float, float],
            face: float, at: mw.Point) -> tuple[mw.Skeleton, list[mw.Part]]:
    """A skeleton fighter, drawn 1.76 m tall at the origin facing +Z with its own left at +X, then
    stretched by `size`, turned `face` degrees and stood at `at`. Returns its skeleton and its
    bones' geometry, merged per bone."""
    bone, dark, iron, grip = mats["bone"], mats["dark"], mats["iron"], mats["grip"]
    c, s = math.cos(math.radians(face)), math.sin(math.radians(face))

    def where(p) -> mw.Point:
        """Where a point of the drawn fighter ends up: stretched, turned about up, moved."""
        x, y, z = p[0] * size[0], p[1] * size[1], p[2] * size[2]
        return mw.Point(at.x + c * x + s * z, at.y + y, at.z - s * x + c * z)

    def b(name: str, head, tail, parent: Placed | None) -> Placed:
        return Placed(mw.bone(f"{tag}_{name}", where(head), where(tail), parent=parent and parent.bone),
                      mw.Point(*head), mw.Point(*tail))

    root = b("root", (0, 0, 0), (0, 0.1, 0), None)                     # travel and turn
    pelvis = b("pelvis", (0, 0.95, -0.02), (0, 1.05, -0.04), root)       # crouch and sway (a move)
    spine = b("spine", (0, 1.05, -0.04), (0, 1.25, -0.04), pelvis)
    chest = b("chest", (0, 1.25, -0.04), (0, 1.47, -0.035), spine)
    neck = b("neck", (0, 1.47, -0.035), (0, 1.56, 0.01), chest)
    head = b("head", (0, 1.56, 0.01), (0, 1.76, 0.02), neck)
    jaw = b("jaw", (0, 1.615, 0.0), (0, 1.57, 0.08), head)
    arm, leg = {}, {}
    for side, sx in (("l", 1.0), ("r", -1.0)):
        up = b(f"upper_arm_{side}", (sx * 0.19, 1.43, 0), (sx * 0.215, 1.15, -0.01), chest)
        fo = b(f"forearm_{side}", (sx * 0.215, 1.15, -0.01), (sx * 0.225, 0.90, 0.02), up)
        ha = b(f"hand_{side}", (sx * 0.225, 0.90, 0.02), (sx * 0.23, 0.80, 0.03), fo)
        arm[side] = (up, fo, ha)
        th = b(f"thigh_{side}", (sx * 0.09, 0.93, 0), (sx * 0.085, 0.505, 0.03), pelvis)
        sh = b(f"shin_{side}", (sx * 0.085, 0.505, 0.03), (sx * 0.08, 0.075, 0), th)
        ft = b(f"foot_{side}", (sx * 0.08, 0.075, 0), (sx * 0.085, 0.02, 0.15), sh)
        leg[side] = (th, sh, ft)
    bones = [root, pelvis, spine, chest, neck, head, jaw]
    for side in "lr":
        bones += [*arm[side], *leg[side]]
    rig = mw.skeleton(f"{tag}_rig", *[p.bone for p in bones], root=root.bone)

    pieces: list[mw.Part] = []

    def put(part: mw.Part, on: Placed) -> None:
        pieces.append(part.on(on.bone))

    def knob(at, r: float, on: mw.Bone, sides: int = 6, mat=None) -> None:
        """A rounded lump: joint ends, knuckles, the bumps on a bone."""
        put(mw.lathe([(0, 0), (r * 0.75, r * 0.3), (r, r), (r * 0.75, r * 1.7), (0, r * 2)], sides=sides,
                     material=mat or bone).smooth(60).place("center", at=mw.Point(*at)), on)

    def shaft(points, radii, on: mw.Bone, sides: int = 6) -> None:
        """A long bone through points, its own thickness at each point."""
        put(mw.tube(mw.path(*points), radii[0], radii=radii, sides=sides, material=bone).smooth(50), on)

    def long_bone(a, c, r: float, on: mw.Bone, ends: float = 1.6) -> None:
        """A limb bone: a waisted shaft with a knob at each end."""
        mid = tuple((a[i] + c[i]) / 2 for i in range(3))
        shaft([a, mid, c], [r * 1.25, r * 0.85, r * 1.2], on, sides=7)
        knob(a, r * ends, on, sides=7)
        knob(c, r * ends, on, sides=7)

    # ---- skull and jaw
    put(mw.lathe([(0, 0), (0.06, 0.004), (0.074, 0.035), (0.07, 0.075), (0.052, 0.11), (0.026, 0.13), (0, 0.136)],
                 sides=14, material=bone).smooth(60).scale(1.0, 1.0, 1.25)                                    # a dome, made long
        .place("center", at=mw.Point(0, 1.705, -0.01)), head)
    put(mw.box(0.11, 0.09, 0.07, round=0.028, material=bone).place("center", at=mw.Point(0, 1.655, 0.045)), head)  # face
    for sx in (1.0, -1.0):
        put(mw.rod((sx * 0.033, 1.672, 0.062), (sx * 0.033, 1.672, 0.0905), 0.018, sides=8, material=dark), head)   # eye socket
        knob((sx * 0.053, 1.648, 0.07), 0.011, head)                                                            # cheekbone
    put(mw.extrude([(-0.012, -0.015), (0.012, -0.015), (0.0, 0.015)], 0.012, material=dark)
        .place("center", at=mw.Point(0, 1.638, 0.088)), head)                                                   # nose
    for i in range(10):                                                                                         # upper teeth
        a = math.radians(-60 + i * 13.3)
        put(mw.box(0.008, 0.012, 0.008, material=bone).turn(math.degrees(a), about="up")
            .place("top", at=mw.Point(0.03 * math.sin(a), 1.606, 0.058 + 0.032 * math.cos(a))), head)
    put(mw.sweep(mw.rect(0.011, 0.024, round=0.004),
                 mw.path((0.05, 1.672, -0.01), (0.052, 1.6, 0.022), (0.032, 1.574, 0.07), (0, 1.57, 0.088),
                         (-0.032, 1.574, 0.07), (-0.052, 1.6, 0.022), (-0.05, 1.672, -0.01)), material=bone).smooth(50), jaw)
    for i in range(10):                                                                                         # lower teeth
        a = math.radians(-60 + i * 13.3)
        put(mw.box(0.008, 0.011, 0.008, material=bone).turn(math.degrees(a), about="up")
            .place("bottom", at=mw.Point(0.028 * math.sin(a), 1.581, 0.056 + 0.03 * math.cos(a))), jaw)

    # ---- backbone, ribs, collarbones, hips
    for i, (y0, n, r, on) in enumerate(((1.06, 5, 0.026, spine), (1.26, 6, 0.021, chest), (1.49, 4, 0.015, neck))):
        span = (0.19, 0.2, 0.14)[i]
        step = span / n
        put(mw.rod((0, y0 - 0.022, -0.045), (0, y0 + span + (0.04 if on is neck else 0.014), -0.045), r * 0.5, sides=6,
                   material=bone), on)                                                                          # the cord through them
        for k in range(n):
            y = y0 + k * step
            put(mw.cylinder(r, step * 0.62, sides=8, material=bone).smooth(50).place("center", at=mw.Point(0, y, -0.045)), on)
            put(mw.rod((0, y, -0.045 - r * 0.7), (0, y - 0.012, -0.045 - r - 0.022), 0.005, sides=4, material=bone), on)
    widths = [0.085, 0.11, 0.125, 0.135, 0.138, 0.13, 0.115]
    for i, w in enumerate(widths):
        y = 1.43 - i * 0.032
        for sx in (1.0, -1.0):
            shaft([(sx * 0.02, y, -0.055), (sx * w * 0.8, y + 0.004, -0.06), (sx * w, y - 0.02, 0.01),
                   (sx * w * 0.7, y - 0.045, 0.085), (sx * 0.02, y - 0.05, 0.1)], [0.007, 0.0068, 0.007, 0.0065, 0.006], chest, sides=4)
    put(mw.loft([mw.section((0, 1.44, 0.092), 0.05, 0.014, round=0.4), mw.section((0, 1.33, 0.11), 0.035, 0.012, round=0.4),
                 mw.section((0, 1.22, 0.112), 0.012, 0.008)], sides=6, material=bone), chest)                   # breastbone
    for sx in (1.0, -1.0):
        shaft([(sx * 0.02, 1.44, 0.088), (sx * 0.1, 1.455, 0.085), (sx * 0.19, 1.465, 0.0)], [0.01, 0.008, 0.01], chest, sides=6)
        knob((sx * 0.19, 1.45, -0.005), 0.022, chest, sides=7)                                                  # shoulder
        put(mw.extrude([(-0.05, 0.07), (0.05, 0.075), (0.045, 0.02), (0.0, -0.085), (-0.04, -0.01)], 0.008,
                       material=bone, bevel=0.003).turn(sx * -24, about="up").place("center", at=mw.Point(sx * 0.11, 1.37, -0.068)), chest)
        blade = [(-0.08, 0.0), (-0.1, 0.06), (-0.075, 0.105), (-0.03, 0.13), (0.02, 0.13), (0.07, 0.1), (0.09, 0.045), (0.05, -0.01), (0.0, -0.04)]
        if sx < 0:
            blade = [(-x, y) for x, y in reversed(blade)]
        put(mw.extrude(blade, 0.016, material=bone, bevel=0.006).turn(sx * -46, about="up").turn(sx * -16, about="front")
            .place("center", at=mw.Point(sx * 0.098, 1.0, -0.028)), pelvis)
        knob((sx * 0.085, 0.915, 0.0), 0.03, pelvis, sides=8)                                                   # hip socket
        shaft([(sx * 0.085, 0.9, -0.025), (sx * 0.062, 0.852, 0.0), (sx * 0.032, 0.85, 0.042), (sx * 0.012, 0.872, 0.065)],
              [0.012, 0.012, 0.011, 0.01], pelvis, sides=6)
    put(mw.loft([mw.section((0, 1.045, -0.04), 0.1, 0.044, round=0.5), mw.section((0, 0.99, -0.066), 0.078, 0.032, round=0.5),
                 mw.section((0, 0.93, -0.074), 0.042, 0.022, round=0.6), mw.section((0, 0.875, -0.055), 0.014, 0.01)],
                sides=8, material=bone).smooth(55), pelvis)                                                     # sacrum

    # ---- arms and hands
    for side, sx in (("l", 1.0), ("r", -1.0)):
        up, fo, ha = arm[side]
        long_bone(up.head, up.tail, 0.016, up)
        e, w = fo.head, fo.tail
        shaft([(e.x - sx * 0.008, e.y + 0.02, e.z - 0.02), (e.x - sx * 0.012, (e.y + w.y) / 2, (e.z + w.z) / 2 - 0.008),
               (w.x - sx * 0.012, w.y + 0.01, w.z - 0.01)], [0.012, 0.007, 0.006], fo, sides=6)
        shaft([(e.x + sx * 0.01, e.y - 0.01, e.z + 0.008), (e.x + sx * 0.012, (e.y + w.y) / 2, (e.z + w.z) / 2 + 0.008),
               (w.x + sx * 0.004, w.y + 0.008, w.z + 0.006)], [0.0095, 0.007, 0.013], fo, sides=6)
        put(mw.box(0.022, 0.085, 0.05, material=bone, bevel=0.006).place("top", at=mw.Point(w.x, w.y + 0.01, w.z + 0.005)), ha)
        closed = side == "r"                                     # the weapon hand is a fist
        for f in range(4):
            z = w.z + 0.022 - f * 0.014
            y0 = w.y - 0.075
            if closed:
                shaft([(w.x, y0, z), (w.x - sx * 0.03, y0 - 0.022, z)], [0.0058, 0.005], ha, sides=5)
            else:
                shaft([(w.x, y0, z), (w.x - sx * 0.006, y0 - 0.04, z), (w.x - sx * 0.016, y0 - 0.07, z)], [0.0055, 0.0048, 0.004], ha, sides=5)
        shaft([(w.x - sx * 0.004, w.y - 0.02, w.z + 0.03), (w.x - sx * 0.016, w.y - 0.06, w.z + 0.05)], [0.0065, 0.005], ha, sides=5)

    # ---- legs and feet
    for side, sx in (("l", 1.0), ("r", -1.0)):
        th, sh, ft = leg[side]
        long_bone(th.head, th.tail, 0.02, th, ends=1.4)
        knob((sh.head.x, sh.head.y + 0.01, sh.head.z + 0.035), 0.018, th, sides=8)                            # kneecap
        long_bone(sh.head, sh.tail, 0.017, sh, ends=1.5)
        shaft([(sh.head.x + sx * 0.035, sh.head.y - 0.05, sh.head.z - 0.02), (sh.tail.x + sx * 0.028, sh.tail.y + 0.012, sh.tail.z - 0.008)],
              [0.008, 0.007], sh, sides=5)                                                                      # calf bone
        a = ft.head
        put(mw.box(0.04, 0.05, 0.09, material=bone, bevel=0.014).place("bottom", at=mw.Point(a.x, 0.0, a.z - 0.005)), ft)
        for k in range(5):
            x0 = a.x - sx * (0.02 - k * 0.011)
            shaft([(x0, 0.035, 0.04), (x0 - sx * 0.004 * (k - 2), 0.012, 0.13), (x0 - sx * 0.006 * (k - 2), 0.008, 0.17)],
                  [0.008 if k == 0 else 0.006, 0.0062, 0.0055], ft, sides=5)

    # ---- the weapon, in the closed right hand, pointing forward
    hr = arm["r"][2]
    g = (hr.head.x + 0.015, hr.head.y - 0.1, hr.head.z + 0.01)
    if weapon == "sword":
        put(mw.rod((g[0], g[1], g[2] - 0.06), (g[0], g[1], g[2] + 0.06), 0.012, sides=7, material=grip), hr)
        knob((g[0], g[1], g[2] - 0.078), 0.017, hr, sides=8, mat=iron)
        put(mw.box(0.02, 0.16, 0.02, material=iron, bevel=0.005).place("center", at=mw.Point(g[0], g[1], g[2] + 0.072)), hr)
        put(mw.loft([mw.section((g[0], g[1], g[2] + 0.082), 0.01, 0.05, round=0.0), mw.section((g[0], g[1], g[2] + 0.5), 0.008, 0.044, round=0.0),
                     mw.section((g[0], g[1], g[2] + 0.76), 0.006, 0.032, round=0.0), mw.section((g[0], g[1], g[2] + 0.84), 0.002, 0.004, round=0.0)],
                    sides=4, material=iron), hr)
    else:  # a club made from a thigh bone
        shaft([(g[0], g[1], g[2] - 0.07), (g[0], g[1], g[2] + 0.12), (g[0], g[1] + 0.004, g[2] + 0.34), (g[0], g[1], g[2] + 0.5)],
              [0.022, 0.016, 0.018, 0.028], hr, sides=8)
        knob((g[0], g[1], g[2] - 0.085), 0.026, hr, sides=8)
        for dx in (-0.022, 0.022):
            knob((g[0] + dx, g[1], g[2] + 0.52), 0.028, hr, sides=8)

    # Draw once, then place: each part is stretched about the fighter's feet (`part.scale`), turned
    # and moved, exactly as its bones were.
    placed = [p.scale(*size, around=mw.ORIGIN).turn(face, about="up", around=mw.ORIGIN).move(left=at.x, up=at.y, front=at.z)
              for p in mw.merge_by_bone(*pieces)]
    return rig, placed


# ---------------------------------------------------------------- poses
# Poses are written for a fighter facing +Z. A fighter built facing +Z and turned to face -Z sees
# the world's left/right and front/back the other way round, so its turns and moves are flipped.
FLIP = {"right": "left", "left": "right", "front": "back", "back": "front", "up": "up", "down": "down"}


def R(deg: float) -> tuple[str, float]:
    return ("right", deg)


def stance(crouch: float = 14.0, lean: float = 6.0, sway: float = 0.0, step: float = 0.0, **more) -> dict:
    """Knees bent by `crouch` degrees, feet flat; the pelvis drops (a move) so the feet stay down,
    and sways back by `sway` metres. `step` lifts the left foot (+) or the right foot (-)."""
    d: dict = {"_crouch": (crouch, sway), "spine": R(-lean - crouch * 0.3)}
    for sd in "lr":
        lift = step if sd == "l" else -step
        a = crouch + max(0.0, lift)
        d[f"thigh_{sd}"], d[f"shin_{sd}"], d[f"foot_{sd}"] = R(a), R(-2 * a), R(a)
    d.update(more)
    return d


def pelvis_move(crouch: float, sway: float, size: tuple[float, float, float]) -> mw.Point:
    """How far the pelvis drops so that feet stay flat on the floor with the knees bent by `crouch`:
    the thigh (0.425 m down, 0.03 m forward) and shin (0.43 m down, 0.03 m back), stretched by the
    fighter's `size`, each tilt by `crouch` degrees."""
    a = math.radians(crouch)
    drop = size[1] * 0.855 * (1.0 - math.cos(a)) + size[2] * 0.06 * math.sin(a) + SINK
    return mw.Point(0.0, -drop, -sway)


def guard(step: float = 0.0, **more) -> dict:
    d = stance(step=step, upper_arm_r=R(40), forearm_r=R(70), hand_r=R(-25), upper_arm_l=[R(20), ("front", 12)],
               forearm_l=R(55), head=R(4))
    d.update(more)
    return d


def place(tag: str, side: float, phi: float, d: dict, size: tuple[float, float, float]) -> dict:
    """Name a fighter's pose for `mw.pose`: orbit `phi` degrees round the middle (root turn and
    move), flipping the pose for the fighter that faces -Z (side = -1)."""
    out: dict = {}
    d = dict(d)
    d["pelvis"] = [pelvis_move(*d.pop("_crouch"), size)]
    home = mw.Point(0.0, 0.0, -side * HOME)
    a = math.radians(phi)
    there = mw.Point(home.z * math.sin(a), 0.0, home.z * math.cos(a))
    out[f"{tag}_root"] = [("up", phi), mw.Point(there.x - home.x, 0.0, there.z - home.z)]
    for name, value in d.items():
        items = value if isinstance(value, list) else [value]
        conv = []
        for it in items:
            if isinstance(it, mw.Point):
                conv.append(it if side > 0 else mw.Point(-it.x, it.y, -it.z))
            else:
                conv.append(it if side > 0 else (FLIP[it[0]], it[1]))
        out[f"{tag}_{name}"] = conv if len(conv) > 1 or isinstance(value, list) else conv[0]
    return out


# ---------------------------------------------------------------- the scene
def build(seed: int = 0) -> mw.Asset:
    rnd = random.Random(seed)
    mats = {
        "bone": mw.material("limestone", tint=PAL.bone, grime=0.5, seed=seed),
        "dark": mw.material("plaster", tint=PAL.socket, grime=0.8, seed=seed + 1),
        "iron": mw.material("cast_iron", coating="rust", wear=0.9, grime=0.6, seed=seed + 2),
        "grip": mw.material("leather", tint=PAL.grip, wear=0.5, grime=0.5, seed=seed + 3),
    }
    # The tall one stands at -Z facing +Z; the broad one is the same skeleton drawn shorter and
    # wider, turned to face it. Each has its own skeleton, listed in `rigs=`.
    tall_rig, tall = fighter("tall", mats, "sword", TALL, 0.0, mw.Point(0.0, FLOOR, -HOME))
    broad_rig, broad = fighter("broad", mats, "club", BROAD, 180.0, mw.Point(0.0, FLOOR, HOME))

    # Flagstones: a 3 x 3 square, each slab a little uneven in size and turn.
    stone = mw.material("granite", tint=PAL.flag, grime=0.6, seed=seed + 4)
    flags = []
    for i in range(3):
        for j in range(3):
            w = 0.86 + rnd.uniform(-0.03, 0.03)
            dd = 0.86 + rnd.uniform(-0.03, 0.03)
            flags.append(mw.box(w, FLOOR - 0.02, dd, material=stone, bevel=0.012).turn(rnd.uniform(-2.0, 2.0), about="up")
                         .place("bottom", at=mw.Point((i - 1) * 0.88, 0.02, (j - 1) * 0.88)).named(f"flagstone_{i}{j}"))
    bed = mw.box(2.62, 0.02, 2.62, material=mw.material("plaster", tint=PAL.socket, grime=0.9, seed=seed + 5),
                 bevel=0.004).place("bottom", at=mw.ORIGIN).named("mortar_bed")     # the flags all rest on it
    floor = mw.group("flagstones", bed, *flags)

    # One looping clip, 6 s: a full circle round the middle with two exchanges.
    T, B = "tall", "broad"
    rows = [
        # time, orbit angle, tall, broad
        (0.0, 0, guard(), guard()),
        (0.5, 30, guard(step=24), guard(step=-24)),
        (1.0, 60, guard(), guard()),
        # the tall one raises the sword and chops; the broad one crouches and holds the club up
        (1.4, 75, stance(10, lean=-6, upper_arm_r=R(165), forearm_r=R(60), hand_r=R(10), upper_arm_l=R(40), head=("up", 0), jaw=R(-20)),
         stance(26, lean=14, upper_arm_r=[R(95), ("up", -40)], forearm_r=R(40), hand_r=("up", 70), head=R(10))),
        (1.7, 82, stance(20, lean=22, upper_arm_r=R(70), forearm_r=R(20), hand_r=R(-10), upper_arm_l=R(-30), jaw=R(-24), step=18),
         stance(44, lean=18, upper_arm_r=[R(120), ("up", -40)], forearm_r=R(30), hand_r=("up", 70), head=R(16), jaw=R(-10))),
        (2.1, 100, guard(jaw=R(-6)), stance(30, lean=10, upper_arm_r=R(60), forearm_r=R(60), jaw=R(-16))),
        (2.6, 150, guard(step=24), guard(step=-24)),
        (3.0, 180, guard(), guard()),
        # the broad one swings low from its right; the tall one sways back out of reach
        (3.4, 195, guard(upper_arm_l=R(60), forearm_l=R(40)),
         stance(18, lean=4, upper_arm_r=[R(50), ("up", 60)], forearm_r=R(20), head=R(8), jaw=R(-22))),
        (3.75, 200, stance(8, lean=-18, sway=0.11, upper_arm_r=R(90), forearm_r=R(30), upper_arm_l=R(70), forearm_l=R(30), head=R(10), jaw=R(-14)),
         stance(30, lean=24, upper_arm_r=[R(70), ("up", -70)], forearm_r=R(10), head=R(14), jaw=R(-26), step=-16)),
        (4.2, 220, guard(), stance(24, lean=10, upper_arm_r=R(30), forearm_r=R(70))),
        (4.8, 270, guard(step=24), guard(step=-24)),
        (5.4, 320, guard(), guard()),
    ]
    rows.append((6.0, 360, guard(), guard()))
    keys = {t: mw.pose(**place(T, 1.0, phi, pt, TALL), **place(B, -1.0, phi, pb, BROAD)) for t, phi, pt, pb in rows}
    fight = mw.clip("fight", 6.0, keys, loop=True)

    return mw.asset(
        "skeleton_duel",
        floor,
        mw.group("tall", *tall),
        mw.group("broad", *broad),
        rigs=[tall_rig, broad_rig],
        palette=PAL,
        budget=30000,
        detail="low",
        style="realistic",
        textures=1024,
        clips=[fight],
    )
