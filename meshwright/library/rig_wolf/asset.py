"""A grey wolf, 0.8 m at the withers, on the standard four-legged rig: a deep chest, a tucked waist,
long legs and a bushy tail. The body and the tail are bound to the rig with automatic weights
(`rig.bind`), and their fur cards follow the skin as it bends. The nine ready-made four-legged
clips are fitted to its proportions. Builds realistic; try --style painted or toon (the cards
become tufts), and `--render "film trot"` (or any clip) to see it move."""

from __future__ import annotations

import meshwright as mw

CLIPS = ("idle", "walk", "trot", "run", "sit", "lie", "attack", "hit", "die")


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"skin": "#5a5550", "fur": "#8d877e", "tip": "#cfc8bb", "pale": "#ddd6c8", "dark": "#3e3a36",
                      "eye": "#c89a2a", "nose": "#161413"})
    skin = mw.material("wool", tint=pal.skin, seed=seed)
    # 1. The rig: the size form, 0.8 m at the withers.
    rig = mw.rig.quadruped(height=0.8, name="wolf_rig")
    b = {x.name: x for x in rig.bones}

    def limb(n: str, r0: float, r1: float, a: float = 0.0, z: float = 1.0) -> mw.BlobShape:
        """A capsule along bone n from fraction a to z."""
        return mw.capsule(b[n].at(a), b[n].at(z), radius=r0, end_radius=r1)

    # 2. The body: haunches, a tucked waist, a deep barrel chest, a thick neck, the skull with a long
    # muzzle and a lower jaw, upright ears, and slender legs on round paws.
    shapes = [
        mw.ellipsoid(0.12, 0.13, 0.16).move(up=0.72, back=0.38),
        mw.capsule((0.0, 0.74, -0.3), (0.0, 0.74, 0.02), radius=0.11, end_radius=0.13),
        mw.ellipsoid(0.14, 0.2, 0.2).move(up=0.67, front=0.17),
        mw.capsule((0.0, 0.76, 0.26), (0.0, 0.87, 0.52), radius=0.1, end_radius=0.075),
        mw.ellipsoid(0.08, 0.075, 0.09).move(up=0.9, front=0.58),
        mw.capsule((0.0, 0.88, 0.62), (0.0, 0.82, 0.83), radius=0.048, end_radius=0.026),
        limb("Jaw", 0.034, 0.018, 0.1, 0.95),
    ]
    for s in ("Left", "Right"):
        x = 1.0 if s == "Left" else -1.0
        shapes += [
            mw.capsule((x * 0.045, 0.94, 0.56), (x * 0.07, 1.03, 0.53), radius=0.032, end_radius=0.006),
            limb(f"{s}Thigh", 0.075, 0.045, 0.1), limb(f"{s}Shin", 0.04, 0.026), limb(f"{s}HindFoot", 0.024, 0.021),
            limb(f"{s}ShoulderBlade", 0.06, 0.055, 0.2), limb(f"{s}UpperArm", 0.052, 0.04), limb(f"{s}Forearm", 0.03, 0.023),
            limb(f"{s}FrontFoot", 0.022, 0.021),
            mw.ellipsoid(0.03, 0.03, 0.045).move(left=x * 0.112, up=0.031, back=0.44),
            mw.ellipsoid(0.03, 0.03, 0.045).move(left=x * 0.112, up=0.031, front=0.325),
        ]
    body = rig.bind(mw.blob(*shapes, blend=0.035, detail=0.011, budget=7000, material=skin, crease=70.0, name="body"))

    # 3. The tail: one capsule per tail bone, bound on its own, combed along its length.
    tail_pts = [b["Tail1"].head] + [b[f"Tail{i}"].tail for i in range(1, 5)]
    tail = rig.bind(mw.blob(*[mw.capsule(tail_pts[i], tail_pts[i + 1], radius=0.045, end_radius=0.04 if i < 3 else 0.02)
                              for i in range(4)], blend=0.02, detail=0.012, budget=900, material=skin, name="tail"))

    # 4. Fur: grey with pale tips, combed back and down; pale under the jaw, chest and belly, a dark
    # saddle, short on the face and lower legs and none on the nose and paw pads.
    groom = mw.groom("back", lift=0.25, clump=0.4, spread=14)
    patches = [
        mw.fur_patch((0.0, 0.84, 0.8), 0.05, density=0.0),
        mw.fur_patch((0.0, 0.88, 0.68), 0.09, length=0.35),
        mw.fur_patch((0.0, 0.8, 0.62), 0.09, color=pal.pale, tip=pal.pale, length=1.2, flow="down"),
        mw.fur_patch((0.0, 0.55, 0.2), 0.16, color=pal.pale, tip=pal.pale, length=1.1, flow="down"),
        mw.fur_patch((0.0, 0.6, -0.15), 0.14, color=pal.pale, tip=pal.pale, length=0.8, flow="down"),
        mw.fur_patch((0.0, 0.88, -0.05), 0.2, color=pal.dark, tip=pal.fur, length=1.2),
        mw.fur_patch((0.0, 0.92, 0.36), 0.12, length=1.5),  # a ruff over the shoulders
    ]
    for x in (0.112, -0.112):
        for z in (-0.44, 0.325):
            patches += [mw.fur_patch((x, 0.02, z), 0.06, density=0.0), mw.fur_patch((x, 0.18, z), 0.14, length=0.3, flow="down")]
    coat = body.fur(0.045, 5500, groom=groom, color=pal.fur, tip=pal.tip, segments=2, patches=patches, seed=seed, name="coat")
    brush = tail.fur(0.07, 6000, groom=mw.groom(along=mw.path(*tail_pts), lift=0.35, clump=0.5, spread=18),
                     color=pal.fur, tip=pal.dark, patches=[mw.fur_patch(tail_pts[-1], 0.08, color=pal.dark, tip=pal.dark)],
                     seed=seed + 1, name="brush")

    # 5. Eyes and nose, rigid on the head.
    head = rig.bone("Head")
    face = [mw.blob(mw.sphere(0.014), detail=0.0025, budget=200, color=pal.eye, name=f"eye_{t}").place("center", at=(0.042 * x, 0.915, 0.645)).on(head) for x, t in ((1.0, "l"), (-1.0, "r"))]
    face.append(mw.blob(mw.ellipsoid(0.02, 0.015, 0.016), detail=0.004, budget=80,
                        material=mw.material("glazed_ceramic", tint=pal.nose, seed=seed), name="nose")
                .place("center", at=(0.0, 0.83, 0.85)).on(head))

    return mw.asset("rig_wolf", rig, body, tail, coat, brush, face, clips=rig.clips(CLIPS), budget=60000,
                    palette=pal, style="realistic")
