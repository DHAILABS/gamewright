# Frozen copy of web/frontend/scripts/assets/horned_owl.py at 893279b (the web session's hosted owl of fur,
# hair and feather cards; head bone and look clip). Slice 24b's tests build this copy; never update it to follow web/.
"""A horned owl on a mossy stump. It turns its head to look round, then looks back."""

# Feather, fur and hair cards (engine slice 24): `part.feathers` with colour patches,
# `mw.feather_row` for wings and tail, `part.fur` on the face discs and legs, `part.hair` for the
# ear tufts, `mw.whiskers`. The head is its own part on a bone; its cards follow the bone.

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "under": "#3d2f22",
            "feather": "#6e5236",
            "feather_tip": "#c4a57a",
            "breast": "#b89a70",
            "breast_tip": "#efe3c8",
            "dark": "#3a2a1c",
            "wing": "#4e3a28",
            "wing_tip": "#9c7f58",
            "disc": "#b98c5a",
            "white": "#f0e9d8",
            "down": "#d8c8a8",
            "beak": "#2e2a25",
            "eye": "#e8a418",
            "pupil": "#090909",
            "claw": "#1c1a18",
            "bark": "#4f3d2e",
            "wood": "#8c6f4e",
            "moss": "#5f7f2c",
        }
    )
    skin = mw.material("wool", tint=pal.under, seed=seed)
    bark = mw.material("bark", tint=pal.bark, grime=0.25, scale=0.3, seed=seed)

    # The perch: a broken stump with a root flare, a snapped side branch and moss on top.
    top = 0.42
    stump = (
        mw.lathe(
            [(0.0, 0.0), (0.15, 0.0), (0.115, 0.05), (0.092, 0.14), (0.084, 0.3), (0.088, top), (0.0, top)],
            sides=18, material=bark, cap_color=pal.wood, name="stump",
        )
        .displace(0.014, scale=0.12, seed=seed, detail=0.2)
        .place("bottom", at=mw.ORIGIN)
        .move(down=0.008)
    )
    stump = stump.cover(pal.moss, kind="moss", facing="up", within=65.0, amount=0.8, grain=0.1, seed=seed)
    branch = (
        mw.cylinder(0.026, 0.2, sides=10, material=bark, cap_color=pal.wood, name="branch")
        .turn(62.0, about="front")
        .place("center", at=(-0.13, 0.27, 0.01))
    )
    roots = []
    for i, (ang, reach) in enumerate(((20.0, 0.2), (140.0, 0.17), (250.0, 0.19))):
        root = (
            mw.blob(
                mw.capsule((0.07, 0.07, 0.0), (reach, 0.012, 0.0), radius=0.034, end_radius=0.014),
                detail=0.008, budget=160, material=bark, name=f"root_{i + 1}",
            )
            .turn(ang, about="up", around=mw.ORIGIN)
        )
        roots.append(root)

    # Skeleton: the body stands still; the head turns on its own bone.
    spine = mw.bone("spine", (0.0, top + 0.02, 0.0), (0.0, top + 0.27, 0.01))
    head_b = mw.bone("neck", (0.0, top + 0.27, 0.01), (0.0, top + 0.4, 0.015), parent=spine)
    rig = mw.skeleton("owl_rig", spine, head_b, root=spine)

    body = mw.blob(
        mw.ellipsoid(0.088, 0.12, 0.082).move(up=top + 0.15),
        mw.ellipsoid(0.078, 0.08, 0.072).move(up=top + 0.235, front=0.008),
        blend=0.03, detail=0.008, budget=1800, material=skin, name="body",
    ).on(spine)
    head = mw.blob(
        mw.ellipsoid(0.084, 0.068, 0.076).move(up=top + 0.335, front=0.015),
        mw.ellipsoid(0.05, 0.03, 0.03).move(up=top + 0.318, front=0.07),
        blend=0.02, detail=0.007, budget=1200, material=skin, name="head",
    ).on(head_b)

    # Body feathers: brown back, a pale streaked breast, a white bib under the beak.
    plumage = body.feathers(
        mw.feather(0.052, 0.03, 0.15, color=pal.feather, tip=pal.feather_tip),
        5600,
        groom=mw.groom("down", lift=0.14, spread=12),
        patches=[
            mw.fur_patch((0.0, top + 0.17, 0.085), 0.085, color=pal.breast, tip=pal.breast_tip),
            mw.fur_patch((0.0, top + 0.26, 0.07), 0.05, color=pal.white, tip=pal.white, length=0.8),
            mw.fur_patch((0.0, top + 0.2, -0.085), 0.09, color=pal.dark, tip=pal.feather),
        ],
        seed=seed, name="plumage",
    )
    crown = head.feathers(
        mw.feather(0.034, 0.02, 0.1, color=pal.feather, tip=pal.feather_tip),
        7000,
        groom=mw.groom(away=(0.0, top + 0.33, 0.14), lift=0.1, spread=10),
        patches=[
            mw.fur_patch((0.036, top + 0.342, 0.08), 0.04, density=0.0),
            mw.fur_patch((-0.036, top + 0.342, 0.08), 0.04, density=0.0),
            mw.fur_patch((0.0, top + 0.31, 0.09), 0.025, density=0.0),
        ],
        seed=seed + 1, name="crown",
    )

    # Cards cannot grow on one region of a part only, so the face discs and the ear tufts are
    # small parts of their own with cards on them.
    discs, face_fur, tuft_roots, tufts, eyes = [], [], [], [], []
    for side, tag in ((1.0, "l"), (-1.0, "r")):
        cx = 0.036 * side
        disc = mw.blob(
            mw.ellipsoid(0.04, 0.043, 0.012).move(left=cx, up=top + 0.342, front=0.074),
            detail=0.004, budget=220, material=mw.material("wool", tint=pal.disc, seed=seed),
            name=f"disc_{tag}",
        ).on(head_b)
        discs.append(disc)
        face_fur.append(
            disc.fur(
                0.024, 34000, color=pal.white, tip=pal.disc, segments=2, seed=seed, name=f"disc_fur_{tag}",
                groom=mw.groom(away=(cx, top + 0.342, 0.07), lift=0.06, spread=6),
                patches=[mw.fur_patch((cx, top + 0.342, 0.088), 0.014, density=0.0)],
            )
        )
        root = mw.blob(
            mw.capsule((0.05 * side, top + 0.375, 0.0), (0.066 * side, top + 0.42, -0.004), radius=0.013, end_radius=0.005),
            detail=0.003, budget=120, material=mw.material("wool", tint=pal.dark, seed=seed), name=f"tuft_root_{tag}",
        ).on(head_b)
        tuft_roots.append(root)
        tufts.append(
            root.hair(0.045, 30000, color=pal.dark, tip=pal.feather_tip, seed=seed, name=f"ear_tuft_{tag}",
                      groom=mw.groom((0.35 * side, 1.0, -0.1), lift=0.45, clump=0.75, spread=8))
        )
        eyes.append(
            mw.blob(mw.sphere(0.0175), detail=0.004, budget=140,
                    material=mw.material("glazed_ceramic", tint=pal.eye, seed=seed), name=f"eye_{tag}")
            .place("center", at=(cx, top + 0.342, 0.079)).on(head_b)
        )
        eyes.append(
            mw.blob(mw.ellipsoid(0.0095, 0.0095, 0.005), detail=0.003, budget=60,
                    material=mw.material("glazed_ceramic", tint=pal.pupil, seed=seed), name=f"pupil_{tag}")
            .place("center", at=(cx, top + 0.342, 0.0935)).on(head_b)
        )
    beak = mw.blob(
        mw.capsule((0.0, top + 0.33, 0.086), (0.0, top + 0.3, 0.1), radius=0.012, end_radius=0.004),
        detail=0.003, budget=140, material=mw.material("horn", tint=pal.beak, seed=seed), name="beak",
    ).on(head_b)
    bristles = mw.whiskers((0.009, top + 0.318, 0.092), toward=(1.0, -0.25, 0.5), count=4, length=0.03,
                           spread=30, droop=0.1, color=pal.white, seed=seed, name="bristles").on(head_b)

    # Legs with thick down, and dark toes that grip the edge of the stump.
    legs, down, toes = [], [], []
    for i, side in enumerate((1.0, -1.0)):
        x = 0.036 * side
        leg = mw.blob(
            mw.capsule((x, top + 0.075, 0.02), (x, top + 0.012, 0.04), radius=0.024, end_radius=0.02),
            detail=0.005, budget=220, material=mw.material("wool", tint=pal.down, seed=seed), name=f"leg_{i + 1}",
        )
        legs.append(leg)
        down.append(
            leg.fur(0.022, 42000, color=pal.down, tip=pal.white, segments=2, seed=seed + i,
                    groom=mw.groom("down", lift=0.25, spread=16), name=f"leg_down_{i + 1}")
        )
        for j, splay in enumerate((-0.6, 0.0, 0.6)):
            toes.append(
                mw.blob(
                    mw.capsule((x, top + 0.008, 0.045), (x + 0.02 * splay, top + 0.004, 0.078), radius=0.0065, end_radius=0.004),
                    mw.capsule((x + 0.02 * splay, top + 0.004, 0.078), (x + 0.024 * splay, top - 0.012, 0.086), radius=0.004, end_radius=0.0015),
                    blend=0.003, detail=0.002, budget=90,
                    material=mw.material("horn", tint=pal.claw, seed=seed), name=f"toe_{i + 1}_{j + 1}",
                )
            )

    # Folded wings: rows of long feathers down each side. A short tail fan behind.
    quill = mw.feather(0.16, 0.042, 0.12, color=pal.wing, tip=pal.wing_tip)
    covert = mw.feather(0.09, 0.036, 0.12, color=pal.feather, tip=pal.feather_tip)
    wings = []
    for side, tag in ((1.0, "l"), (-1.0, "r")):
        edge = mw.path(
            (0.078 * side, top + 0.27, 0.03), (0.092 * side, top + 0.22, -0.01), (0.086 * side, top + 0.15, -0.045)
        )
        wings.append(mw.feather_row(quill, along=edge, count=10, toward="down", up=(side, 0.0, 0.0),
                                    lengths=(0.75, 1.0), seed=seed, name=f"wing_{tag}"))
        shoulder = mw.path(
            (0.07 * side, top + 0.285, 0.045), (0.09 * side, top + 0.26, 0.01), (0.088 * side, top + 0.23, -0.03)
        )
        wings.append(mw.feather_row(covert, along=shoulder, count=8, toward="down", up=(side, 0.0, 0.0),
                                    lengths=(0.9, 1.0), seed=seed + 3, name=f"wing_covert_{tag}"))
    tail_edge = mw.path((0.04, top + 0.075, -0.07), (0.0, top + 0.065, -0.085), (-0.04, top + 0.075, -0.07))
    tail = mw.feather_row(quill, along=tail_edge, count=7, toward=(0.0, -1.0, -0.3), fan=30.0,
                          lengths=(0.8, 1.0), seed=seed, name="tail")

    # The owl looks to its left, holds, looks back past centre to its right, and returns.
    look = mw.clip(
        "look",
        6.0,
        {
            0.0: mw.pose(),
            0.8: mw.pose(),
            1.5: mw.pose(neck=[("up", 78), ("front", 6)]),
            2.9: mw.pose(neck=[("up", 80), ("front", 8)]),
            3.5: mw.pose(neck=("up", -8)),
            4.0: mw.pose(neck=[("up", -52), ("front", -5)]),
            5.0: mw.pose(neck=[("up", -54), ("front", -5)]),
            5.6: mw.pose(),
        },
        loop=True,
    )

    return mw.asset(
        "horned_owl", rig, stump, branch, roots, body, head, plumage, crown, discs, face_fur, tuft_roots, tufts,
        eyes, beak, bristles, legs, down, toes, wings, tail,
        palette=pal, budget=40000, style="realistic", clips=[look],
    )
