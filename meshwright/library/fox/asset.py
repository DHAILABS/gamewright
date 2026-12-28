"""Red fox sitting with its tail wrapped round its feet: a blended skinned body under fur cards
(white chest and cheeks, black stockings and ear backs, a white tail tip), whiskers, and an idle
clip (an ear twitch and a tail swish). Builds in realistic; try --style painted and --style toon
(cards become a few large outlined tufts in toon and flat, which read as scales; painted reads as fur)."""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "fur": "#b9562a",
            "fur_tip": "#d8803f",
            "under": "#8a3b1b",
            "white": "#ebe4d8",
            "black": "#2a201b",
            "eye": "#c98a2a",
            "pupil": "#16110e",
            "nose": "#1c1715",
            "whisker": "#efe9df",
        }
    )
    # The skin under the cards is a shade darker than the fur, so gaps read as depth.
    skin = mw.material("wool", tint=pal.under, seed=seed)
    dark = mw.material("wool", tint=pal.black, seed=seed)
    glossy = mw.material("glazed_ceramic", tint=pal.eye, seed=seed)
    pupil_m = mw.material("glazed_ceramic", tint=pal.pupil, seed=seed)
    nose_m = mw.material("glazed_ceramic", tint=pal.nose, seed=seed)

    # 1. Skeleton: hips on the ground, a near-upright spine, neck, head, two ears and a tail that
    # curls round to the front of the feet.
    hips = mw.bone("hips", (0.0, 0.08, -0.05), (0.0, 0.17, -0.01))
    chest = mw.bone("chest", hips.tail, (0.0, 0.26, 0.04), parent=hips)
    neck = mw.bone("neck", chest.tail, (0.0, 0.33, 0.06), parent=chest)
    head = mw.bone("head", neck.tail, (0.0, 0.37, 0.13), parent=neck)
    ear_l = mw.bone("ear_l", (0.032, 0.395, 0.05), (0.045, 0.45, 0.035), parent=head)
    ear_r = mw.bone("ear_r", (-0.032, 0.395, 0.05), (-0.045, 0.45, 0.035), parent=head)
    tail_pts = [
        (0.0, 0.06, -0.12),
        (-0.07, 0.043, -0.15),
        (-0.135, 0.05, -0.07),
        (-0.14, 0.045, 0.04),
        (-0.085, 0.039, 0.135),
        (0.01, 0.033, 0.165),
    ]
    tails = []
    parent = hips
    for i in range(len(tail_pts) - 1):
        b = mw.bone(f"tail{i + 1}", tail_pts[i], tail_pts[i + 1], parent=parent)
        tails.append(b)
        parent = b
    rig = mw.skeleton("fox_rig", hips, chest, neck, head, ear_l, ear_r, *tails, root=hips)

    # 2. One blended body: haunches on the ground, upright chest, neck, head and pointed muzzle,
    # straight front legs, folded hind legs and paws.
    shapes = [
        mw.ellipsoid(0.085, 0.075, 0.095).move(up=0.075, back=0.045).on(hips),
        mw.ellipsoid(0.07, 0.095, 0.068).turn(-25, about="left").move(up=0.165, front=0.0).on(chest),
        mw.ellipsoid(0.062, 0.07, 0.066).move(up=0.245, front=0.04).on(chest),
        mw.capsule((0.0, 0.26, 0.035), (0.0, 0.335, 0.06), radius=0.045, end_radius=0.04).on(neck),
        mw.ellipsoid(0.058, 0.05, 0.058).move(up=0.372, front=0.075).on(head),
        # A red fox's muzzle: slender but short, deep at the base, with a lower jaw and full cheeks.
        mw.capsule((0.0, 0.362, 0.105), (0.0, 0.352, 0.163), radius=0.035, end_radius=0.013).on(head),
        mw.capsule((0.0, 0.341, 0.1), (0.0, 0.342, 0.152), radius=0.024, end_radius=0.011).on(head),
        mw.ellipsoid(0.037, 0.034, 0.038).move(left=0.042, up=0.348, front=0.088).on(head),
        mw.ellipsoid(0.037, 0.034, 0.038).move(right=0.042, up=0.348, front=0.088).on(head),
    ]
    for side in (1.0, -1.0):
        x = 0.036 * side
        shapes += [
            mw.capsule((x, 0.215, 0.065), (x, 0.022, 0.09), radius=0.022, end_radius=0.014).on(chest),
            mw.ellipsoid(0.019, 0.013, 0.028).move(left=x, up=0.013, front=0.105).on(chest),
            mw.ellipsoid(0.042, 0.062, 0.07).move(left=0.068 * side, up=0.085, back=0.03).on(hips),
            mw.capsule((0.072 * side, 0.03, -0.045), (0.07 * side, 0.014, 0.05), radius=0.017, end_radius=0.013).on(hips),
        ]
    body = mw.blob(*shapes, blend=0.022, detail=0.0075, budget=2600, material=skin, crease=70.0, name="body")
    body = body.stain(pal.black, from_ground=0.12, amount=0.9, seed=seed)  # dark stockings under the fur

    # 3. A bushy tail lying round the feet, one capsule per tail bone.
    tail_shapes = []
    for i, b in enumerate(tails):
        r0 = 0.032 + 0.008 * min(i, 2) - 0.006 * max(0, i - 2)
        r1 = 0.032 + 0.008 * min(i + 1, 2) - 0.006 * max(0, i - 1)
        tail_shapes.append(mw.capsule(tail_pts[i], tail_pts[i + 1], radius=r0, end_radius=r1).on(b))
    tail = mw.blob(*tail_shapes, blend=0.015, detail=0.008, budget=900, material=skin, name="tail")
    tail_path = mw.path(*tail_pts)

    # 4. Ears (black backs) on their own bones, so they can twitch.
    def ear(side: float, bone: mw.Bone, name: str) -> mw.Part:
        def pose(s: mw.BlobShape) -> mw.BlobShape:
            return (
                s.turn(-14 * side, about="front")
                .turn(-12, about="left")
                .move(left=0.036 * side, up=0.42, front=0.045)
                .on(bone)
            )

        # A cone flattened by a thin slab: a pointed, slightly cupped ear.
        return mw.blob(
            pose(mw.cone(0.028, 0.068, round=0.004)),
            intersect=pose(mw.rounded_box(0.08, 0.09, 0.018, radius=0.006)),
            intersect_blend=0.004,
            detail=0.004, budget=220, material=dark, name=name,
        )

    ears = [ear(1.0, ear_l, "ear_left"), ear(-1.0, ear_r, "ear_right")]

    # 5. Fur cards: orange with lighter tips flowing down the body and back over the head, white
    # chest, throat and cheeks, black stockings, none on the nose; the tail combed to its white tip.
    groom = mw.groom("down", lift=0.2, clump=0.45, spread=14)
    patches = [
        mw.fur_patch((0.0, 0.37, 0.08), 0.09, flow="back", length=0.5),
        mw.fur_patch((0.0, 0.352, 0.172), 0.028, density=0.0),
        mw.fur_patch((0.03, 0.382, 0.118), 0.02, density=0.0),  # short fur round the eyes
        mw.fur_patch((-0.03, 0.382, 0.118), 0.02, density=0.0),
        mw.fur_patch((0.0, 0.35, 0.138), 0.05, length=0.3, flow="back"),
        mw.fur_patch((0.0, 0.25, 0.1), 0.085, color=pal.white, tip=pal.white, length=1.1, density=1.6),
        mw.fur_patch((0.0, 0.32, 0.1), 0.06, color=pal.white, tip=pal.white, length=1.0, density=1.4),
        mw.fur_patch((0.06, 0.34, 0.08), 0.045, color=pal.white, tip=pal.white, length=1.25, flow="back"),
        mw.fur_patch((-0.06, 0.34, 0.08), 0.045, color=pal.white, tip=pal.white, length=1.25, flow="back"),
        mw.fur_patch((0.036, 0.06, 0.09), 0.075, color=pal.black, tip=pal.black, length=0.6),
        mw.fur_patch((-0.036, 0.06, 0.09), 0.075, color=pal.black, tip=pal.black, length=0.6),
        mw.fur_patch((0.07, 0.02, 0.0), 0.06, color=pal.black, tip=pal.black, length=0.6),
        mw.fur_patch((-0.07, 0.02, 0.0), 0.06, color=pal.black, tip=pal.black, length=0.6),
    ]
    coat = body.fur(0.034, 20000, groom=groom, color=pal.fur, tip=pal.fur_tip, segments=2,
                    patches=patches, seed=seed, name="coat")
    brush = tail.fur(
        0.05, 8500,
        groom=mw.groom(along=tail_path, lift=0.38, clump=0.5, spread=20),
        color=pal.fur, tip=pal.fur_tip,
        patches=[mw.fur_patch(tail_pts[-1], 0.075, color=pal.white, tip=pal.white, length=1.1)],
        seed=seed + 1, name="brush",
    )

    # 6. Eyes, nose and whiskers on the head.
    face = []
    for side, tag in ((1.0, "l"), (-1.0, "r")):
        face.append(mw.blob(mw.sphere(0.0105), detail=0.003, budget=100, material=glossy, name=f"eye_{tag}")
                    .place("center", at=(0.03 * side, 0.382, 0.118)).on(head))
        face.append(mw.blob(mw.ellipsoid(0.0035, 0.008, 0.004), detail=0.002, budget=60, material=pupil_m, name=f"pupil_{tag}")
                    .place("center", at=(0.0335 * side, 0.382, 0.127)).on(head))
    face.append(mw.blob(mw.ellipsoid(0.012, 0.009, 0.01), detail=0.0025, budget=80, material=nose_m, name="nose")
                .place("center", at=(0.0, 0.354, 0.175)).on(head))
    face.append(mw.whiskers((0.016, 0.346, 0.151), toward=(1.0, -0.05, 0.35), count=4, length=0.055,
                            spread=22, droop=0.2, color=pal.whisker, seed=seed).on(head))

    # 7. Idle: the left ear twitches, the tail tip swishes, the head turns a little.
    idle = mw.clip(
        "idle",
        2.4,
        {
            0.0: mw.pose(),
            0.5: mw.pose(head=("up", 4), tail4=("up", 8), tail5=("up", 12)),
            0.9: mw.pose(head=("up", 5), ear_l=("left", -24), tail4=("up", 10), tail5=("up", 16)),
            1.05: mw.pose(head=("up", 5), ear_l=("left", -3), tail4=("up", 6), tail5=("up", 8)),
            1.6: mw.pose(head=("up", -2), tail4=("up", -6), tail5=("up", -12)),
        },
        loop=True,
    )

    return mw.asset(
        "fox",
        rig,
        body,
        tail,
        ears,
        coat,
        brush,
        face,
        budget=42000,
        palette=pal,
        style="realistic",
        clips=[idle],
    )
