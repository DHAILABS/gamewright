"""A wood elf archer, 1.75 m, on the standard humanoid rig: slender build, a fitted tunic, long hair
and a longbow carried by its grip in the left hand. The body and the tunic are bound to the rig with
automatic weights (`rig.bind`); the hair, eyes and bow are rigid on their bones. The ten ready-made
clips use light, lively dials. Builds realistic; try --style painted or toon, and `--render "film
run"` (or any clip) to see it move."""

from __future__ import annotations

import meshwright as mw

CLIPS = ("idle", "walk", "run", "jump", "crouch", "attack", "hit", "die", "sit", "wave")


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"skin": "#e8c4a0", "tunic": "#3f6b3a", "trim": "#c9a64a", "legs": "#5a4a36",
                      "boot": "#3a2a1c", "hair": "#e6d48c", "eye": "#3a6a8a", "bow": "#7a5230", "string": "#e8e2d0"})
    # 1. The rig: the size form, 1.75 m and slender.
    rig = mw.rig.humanoid(height=1.75, build="slender", name="elf_rig")
    b = {x.name: x for x in rig.bones}

    def limb(n: str, r0: float, r1: float, a: float = 0.0, z: float = 1.0) -> mw.BlobShape:
        """A capsule along bone n from fraction a to z."""
        return mw.capsule(b[n].at(a), b[n].at(z), radius=r0, end_radius=r1)

    # 2. The body: narrow hips and waist, a light chest, a long neck, a small head with a pointed
    # chin and long pointed ears, long slim limbs, trousers and soft boots stained on.
    hd = b["Head"].at(0.42)
    shapes = [
        mw.ellipsoid(0.13, 0.11, 0.09).move(up=0.97),
        mw.ellipsoid(0.11, 0.13, 0.08).move(up=1.13),
        mw.ellipsoid(0.15, 0.12, 0.09).move(up=1.32),
        limb("Neck", 0.04, 0.035),
        mw.ellipsoid(0.075, 0.1, 0.09).move(up=hd.y, front=hd.z),
        mw.ellipsoid(0.05, 0.05, 0.05).move(up=hd.y - 0.07, front=hd.z + 0.04),
    ]
    for s in ("Left", "Right"):
        x = 1.0 if s == "Left" else -1.0
        shapes += [
            limb(f"{s}Shoulder", 0.055, 0.05, 0.3),
            limb(f"{s}UpperArm", 0.045, 0.035),
            limb(f"{s}LowerArm", 0.035, 0.026),
            mw.ellipsoid(0.045, 0.018, 0.04).move(left=x * 0.83, up=1.426),
            limb(f"{s}UpperLeg", 0.075, 0.048, 0.06),
            limb(f"{s}LowerLeg", 0.046, 0.032),
            mw.ellipsoid(0.04, 0.035, 0.11).move(left=x * 0.093, up=0.033, front=0.06),
            mw.capsule((x * 0.07, hd.y + 0.01, hd.z - 0.01), (x * 0.16, hd.y + 0.08, hd.z - 0.06), radius=0.018, end_radius=0.003),
        ]
    body = mw.blob(*shapes, blend=0.03, detail=0.009, budget=8000, color=pal.skin, name="body")
    body = body.stain(pal.legs, from_ground=0.92, amount=1.0, seed=seed).stain(pal.boot, from_ground=0.34, amount=1.0, seed=seed)
    body = rig.bind(body)

    # 3. A tunic over the torso with short sleeves, bound like the body.
    tunic = rig.bind(mw.blob(
        mw.ellipsoid(0.145, 0.1, 0.105).move(up=0.99),
        mw.ellipsoid(0.125, 0.14, 0.095).move(up=1.14),
        mw.ellipsoid(0.165, 0.13, 0.105).move(up=1.32),
        limb("LeftShoulder", 0.064, 0.058, 0.3), limb("RightShoulder", 0.064, 0.058, 0.3),
        limb("LeftUpperArm", 0.054, 0.046, 0.0, 0.45), limb("RightUpperArm", 0.054, 0.046, 0.0, 0.45),
        blend=0.03, detail=0.01, budget=3500, color=pal.tunic, name="tunic",
    ))

    # 4. Hair (a cap and a long tail down the back) and eyes, rigid on the head.
    head = rig.bone("Head")
    hair = mw.blob(
        mw.ellipsoid(0.085, 0.085, 0.098).move(up=hd.y + 0.03, back=0.005 - hd.z),
        mw.capsule((0.0, hd.y, hd.z - 0.08), (0.0, hd.y - 0.28, hd.z - 0.11), radius=0.045, end_radius=0.02),
        blend=0.03, detail=0.008, budget=1200, color=pal.hair, name="hair",
    ).on(head)
    eyes = [mw.blob(mw.ellipsoid(0.012, 0.008, 0.006), detail=0.003, budget=60, color=pal.eye, name=f"eye_{t}")
            .place("center", at=(0.032 * x, hd.y + 0.005, hd.z + 0.083)).on(head) for x, t in ((1.0, "l"), (-1.0, "r"))]

    # 5. The longbow, carried by its grip in the left hand with the limbs fore and aft (level when
    # the arm hangs), bowed outward, with its string.
    g = (0.84, 1.426, 0.0)
    arc = [(g[0] + 0.07 * (1.0 - (i / 4) ** 2), g[1], g[2] + 0.58 * i / 4) for i in range(-4, 5)]
    hand = rig.bone("LeftHand")
    bow = mw.tube(mw.path(*arc), 0.016, radii=[0.008, 0.011, 0.014, 0.018, 0.02, 0.018, 0.014, 0.011, 0.008],
                  color=pal.bow, name="bow").on(hand)
    string = mw.tube(mw.path(arc[0], arc[-1], smooth=False), 0.002, color=pal.string, name="bowstring").on(hand)

    # 6. All ten clips, light and lively.
    clips = rig.clips(CLIPS, weight=0.1, energy=0.75)
    return mw.asset("rig_elf", rig, body, tunic, hair, eyes, bow, string, clips=clips, budget=20000, palette=pal, style="realistic")
