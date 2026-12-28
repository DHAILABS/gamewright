"""A cave troll, 2.4 m, on the standard humanoid rig: heavy build, long arms and a big stone-studded
club. The body is one blob bound to the rig with automatic weights (`rig.bind`), the loincloth and
belt a second bound blob, the club and the eyes rigid on their bones; the ten ready-made clips are
fitted to its proportions with the heavy, unhurried dials. Builds painted; try --style toon or
realistic, and `--render "film walk"` (or any clip) to see it move."""

from __future__ import annotations

import meshwright as mw

CLIPS = ("idle", "walk", "run", "jump", "crouch", "attack", "hit", "die", "sit", "wave")


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"skin": "#7d8a63", "belly": "#9aa37a", "dark": "#4c5638", "cloth": "#6b4a2e",
                      "belt": "#3b2a1c", "wood": "#5e4128", "stone": "#8a8780", "eye": "#e0c040", "nail": "#3a352a"})
    # 1. The rig: the size form (2.4 m, heavy), with the elbows and wrists moved out for long arms.
    rig = mw.rig.humanoid(height=2.4, build="heavy", elbow=(0.95, 1.80, -0.03), wrist=(1.5, 1.80, 0.0), name="troll_rig")
    b = {x.name: x for x in rig.bones}

    def limb(n: str, r0: float, r1: float, a: float = 0.0, z: float = 1.0) -> mw.BlobShape:
        """A capsule along bone n from fraction a to z."""
        return mw.capsule(b[n].at(a), b[n].at(z), radius=r0, end_radius=r1)

    # 2. The body: a pot belly, a hunched back and shoulders, a low heavy head with a jutting jaw,
    # long thick arms ending in big hands, short bowed legs and broad feet.
    head = b["Head"].at(0.35)
    shapes = [
        mw.ellipsoid(0.3, 0.24, 0.24).move(up=1.12, back=0.02),               # pelvis
        mw.ellipsoid(0.34, 0.33, 0.33).move(up=1.36, front=0.09),             # belly
        mw.ellipsoid(0.38, 0.3, 0.28).move(up=1.66, back=0.02),               # ribs
        mw.ellipsoid(0.42, 0.2, 0.26).move(up=1.8, back=0.06),                # shoulders and hump
        limb("Neck", 0.16, 0.14),
        mw.ellipsoid(0.2, 0.22, 0.21).move(up=head.y + 0.04, front=head.z - 0.02),   # cranium
        mw.ellipsoid(0.19, 0.11, 0.17).move(up=head.y - 0.12, front=head.z + 0.08),  # jaw
        mw.ellipsoid(0.17, 0.05, 0.08).move(up=head.y + 0.07, front=head.z + 0.16),  # brow
        mw.capsule((0.0, head.y + 0.02, head.z + 0.2), (0.0, head.y - 0.06, head.z + 0.27), radius=0.05, end_radius=0.06),
    ]
    for s in ("Left", "Right"):
        x = 1.0 if s == "Left" else -1.0
        shapes += [
            limb(f"{s}Shoulder", 0.17, 0.15, 0.4),
            limb(f"{s}UpperArm", 0.15, 0.12),
            limb(f"{s}LowerArm", 0.13, 0.1),
            mw.ellipsoid(0.12, 0.08, 0.11).move(left=x * 1.6, up=1.79),       # hand
            limb(f"{s}UpperLeg", 0.19, 0.14, 0.05),
            limb(f"{s}LowerLeg", 0.14, 0.1),
            mw.ellipsoid(0.12, 0.07, 0.19).move(left=x * 0.22, up=0.087, front=0.09),  # foot
            mw.capsule((x * 0.17, head.y + 0.02, head.z - 0.02), (x * 0.3, head.y + 0.1, head.z - 0.08), radius=0.045, end_radius=0.012),  # ear
        ]
    body = mw.blob(*shapes, blend=0.06, detail=0.025, budget=9000, color=pal.skin, name="body")
    body = rig.bind(body)

    # 3. A belt and stiff leather flaps, rigid on the hips (so they never stretch between the
    # thighs as a bound cloth would).
    belt = mw.blob(mw.capsule((0.0, 1.2, 0.0), (0.0, 1.26, 0.0), radius=0.37),
                   detail=0.02, budget=900, color=pal.belt, name="belt").on(rig.bone("Hips"))
    flaps = mw.blob(
        mw.rounded_box(0.36, 0.3, 0.05, radius=0.02).move(up=1.06, front=0.34),
        mw.rounded_box(0.4, 0.3, 0.05, radius=0.02).move(up=1.06, back=0.27),
        detail=0.02, budget=600, color=pal.cloth, name="flaps",
    ).on(rig.bone("Hips"))

    # 4. The club in the right hand and yellow eyes, each rigid on its bone.
    # The club leaves the fist toward the body and forward, so it points ahead and up when the
    # arm hangs, and the stones stud its thick end.
    grip, d, side = (-1.6, 1.79, 0.0), (0.68, 0.0, 0.73), (-0.73, 0.0, 0.68)

    def along(t: float, u: float = 0.0, v: float = 0.0) -> tuple[float, float, float]:
        return (grip[0] + d[0] * t + side[0] * u, grip[1] + v, grip[2] + d[2] * t + side[2] * u)

    def stone(p: tuple[float, float, float]) -> mw.BlobShape:
        return mw.sphere(0.035).move(left=p[0], up=p[1], front=p[2])

    club = mw.blob(
        mw.capsule(along(-0.15), along(0.85), radius=0.045, end_radius=0.11),
        *[stone(along(0.45 + 0.1 * i, 0.08 * du, 0.08 * dv)) for i, (du, dv) in enumerate(((1, 0), (0, 1), (-1, 0), (0, -1)))],
        blend=0.02, detail=0.012, budget=1400, color=pal.wood, name="club",
    ).on(rig.bone("RightHand"))
    eyes = [mw.blob(mw.sphere(0.03), detail=0.008, budget=80, color=pal.eye, name=f"eye_{t}")
            .place("center", at=(0.08 * x, head.y + 0.03, head.z + 0.18)).on(rig.bone("Head"))
            for x, t in ((1.0, "l"), (-1.0, "r"))]

    # 5. All ten clips, heavy and unhurried.
    clips = rig.clips(CLIPS, weight=0.9, energy=0.35, speed=0.85)
    return mw.asset("rig_troll", rig, body, belt, flaps, club, eyes, clips=clips, budget=20000, palette=pal, style="painted")
