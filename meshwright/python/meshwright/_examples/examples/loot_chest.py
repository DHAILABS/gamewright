"""Loot chest: boarded oak chest with corner posts, iron straps, rounded hinged lid,
lock plate, rivets, and an interior `loot` socket — showcasing looks across the dials."""

from __future__ import annotations

import math
import random

import meshwright as mw

# Overall envelope (shut): width x depth x height ~ 1.00 x 0.66 x 0.64 m
W, D = 1.00, 0.636
HB = 0.40
P = 0.07
INSET = 0.012
WT = 0.035
FOOT = 0.025
FT = 0.03
ST, SW = 0.014, 0.06
STRAP_X = (-0.25, 0.25)

# Lid geometry
A = D / 2 - INSET
AW = W / 2 - INSET
HS = 0.06
B = 0.1706
T = 0.03
CAP = 0.04
N = 7

LOOKS = {
    "flat": mw.look("flat"),
    "toon": mw.look("toon"),
    "painted": mw.look("painted"),
    "realistic": mw.look("realistic"),
    "toon_painted": mw.look.mix("toon", "painted", 0.5),
    "painted_realistic": mw.look.mix("painted", "realistic", 0.5),
    "gritty_storybook": mw.look(
        "painted",
        detail=0.82,
        saturation=0.30,
        contrast=0.62,
        edges=0.70,
        strokes=0.55,
    ),
    "clean_toy": mw.look(
        "flat",
        detail=0.10,
        gloss=0.78,
        outline=0.0,
        saturation=0.64,
        value=0.58,
        rounding=0.004,
    ),
    # Shape dials (slice 27b): the same chest as a toy and as an heirloom.
    "toy": mw.look(
        "flat",
        softness=0.9,
        chunkiness=0.8,
        faceting=0.15,
        detail_scale=0.6,
        detail=0.1,
        gloss=0.7,
        outline=0.0,
        saturation=0.7,
        value=0.62,
    ),
    "heirloom": mw.look(
        "painted",
        wobble=0.7,
        age=0.65,
        detail=0.8,
        saturation=0.38,
        strokes=0.6,
    ),
}


def prism(outline, length, *, material, name, x, y_base):
    """Extrude a (z, y) outline along the asset's left-right axis."""
    us = [p[0] for p in outline]
    vs = [p[1] for p in outline]
    cu = (min(us) + max(us)) / 2
    cv = (min(vs) + max(vs)) / 2
    part = mw.extrude(outline, length, material=material, name=name).turn(-90, about="up")
    return part.place("center", at=mw.Point(x, y_base + cv, cu))


def arc(da, db, phis):
    return [(da * math.cos(f), HS + db * math.sin(f)) for f in phis]


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    pal = mw.palette(
        {
            "chest_wood_s0": "#744d29",
            "chest_wood_s1": "#7a532f",
            "chest_wood_s2": "#805935",
            "chest_band_s0": "#46494d",
            "chest_band_s1": "#4c4f53",
            "chest_trim_s1": "#5e4127",
            "chest_trim_s2": "#64472d",
            "chest_lock_s1": "#9f8448",
        }
    )

    wood_colors = [pal.chest_wood_s0, pal.chest_wood_s1, pal.chest_wood_s2]
    off = rng.randrange(3)
    wood_colors = wood_colors[off:] + wood_colors[:off]

    wood_mats = [
        mw.material("oak", tint=c, wear=0.32, grime=0.26, seed=seed + i)
        for i, c in enumerate(wood_colors)
    ]
    trim_mat = mw.material("oak", tint=pal.chest_trim_s1, wear=0.36, grime=0.30, seed=seed + 10)
    trim_hi_mat = mw.material("oak", tint=pal.chest_trim_s2, wear=0.30, grime=0.22, seed=seed + 11)
    band_mat = mw.material(
        "cast_iron", coating="blacking", coating_tint=pal.chest_band_s1, wear=0.40, grime=0.28, seed=seed + 20
    )
    band_dk_mat = mw.material(
        "cast_iron", coating="blacking", coating_tint=pal.chest_band_s0, wear=0.35, grime=0.30, seed=seed + 21
    )
    lock_mat = mw.material("brass", tint=pal.chest_lock_s1, wear=0.45, grime=0.20, seed=seed + 30)

    # ---------------- body ----------------
    posts = []
    for sx, lx in ((1, "left"), (-1, "right")):
        for sz, lz in ((1, "front"), (-1, "back")):
            posts.append(
                mw.box(P, HB, P, material=trim_mat, bevel=0.004, name=f"post_{lz}_{lx}").place(
                    "bottom", at=mw.Point(sx * (W / 2 - P / 2), 0, sz * (D / 2 - P / 2))
                )
            )

    ph = (HB - FOOT) / 3
    boards = []
    for k in range(3):
        y = FOOT + k * ph
        m_fb = wood_mats[k % 3]
        m_side = wood_mats[(k + 1) % 3]
        boards += [
            mw.box(W - 2 * P, ph, WT, material=m_fb, bevel=0.002, name=f"board_front_{k}").place(
                "bottom_front", at=mw.Point(0, y, D / 2 - INSET)
            ),
            mw.box(W - 2 * P, ph, WT, material=m_fb, bevel=0.002, name=f"board_back_{k}").place(
                "bottom_back", at=mw.Point(0, y, -(D / 2 - INSET))
            ),
            mw.box(WT, ph, D - 2 * P, material=m_side, bevel=0.002, name=f"board_left_{k}").place(
                "bottom_left", at=mw.Point(W / 2 - INSET, y, 0)
            ),
            mw.box(WT, ph, D - 2 * P, material=m_side, bevel=0.002, name=f"board_right_{k}").place(
                "bottom_right", at=mw.Point(-(W / 2 - INSET), y, 0)
            ),
        ]

    floor = mw.box(
        W - 2 * (INSET + WT), FT, D - 2 * (INSET + WT), material=wood_mats[1], name="floor"
    ).place("bottom", at=mw.Point(0, FOOT, 0))

    sh = HB - FOOT
    straps = []
    rivets = []
    for i, x in enumerate(STRAP_X):
        straps += [
            mw.box(SW, sh, ST, material=band_mat, bevel=0.002, name=f"strap_front_{i}").place(
                "bottom_back", at=mw.Point(x, FOOT, D / 2 - INSET)
            ),
            mw.box(SW, sh, ST, material=band_mat, bevel=0.002, name=f"strap_back_{i}").place(
                "bottom_front", at=mw.Point(x, FOOT, -(D / 2 - INSET))
            ),
        ]
        for r_idx, ry in enumerate((FOOT + 0.06, FOOT + sh * 0.5, HB - 0.06)):
            rivets.append(
                mw.cylinder(0.008, 0.006, sides=8, material=lock_mat, name=f"rivet_f_{i}_{r_idx}")
                .smooth()
                .turn(90, about="left")
                .place("back", at=mw.Point(x, ry, D / 2 - INSET + ST - 0.001))
                .detail("fine")
            )

    straps += [
        mw.box(ST, sh, SW, material=band_mat, bevel=0.002, name="strap_left").place(
            "bottom_right", at=mw.Point(W / 2 - INSET, FOOT, 0)
        ),
        mw.box(ST, sh, SW, material=band_mat, bevel=0.002, name="strap_right").place(
            "bottom_left", at=mw.Point(-(W / 2 - INSET), FOOT, 0)
        ),
    ]

    lock_plate = mw.box(
        0.16, 0.16, 0.02, material=lock_mat, bevel=0.003, name="lock_plate"
    ).place("top_back", at=mw.Point(0, HB - 0.005, D / 2 - INSET))

    hinge_z = -(A + ST)
    knuckles = [
        mw.rod(
            (x - 0.045, HB, hinge_z),
            (x + 0.045, HB, hinge_z),
            0.012,
            sides=10,
            material=band_dk_mat,
            name=f"hinge_knuckle_{i}",
        ).smooth()
        for i, x in enumerate(STRAP_X)
    ]

    body = mw.group(
        "body",
        mw.group("frame", posts, floor),
        mw.group("boards", boards),
        mw.group("ironwork", straps, lock_plate, knuckles, rivets),
    )

    # ---------------- lid ----------------
    phis = [math.pi * i / N for i in range(N + 1)]
    cap_outline = [(A, 0.0), *arc(A, B, phis), (-A, 0.0)]
    caps = [
        prism(cap_outline, CAP, material=trim_hi_mat, name="lid_cap_left", x=AW - CAP / 2, y_base=HB),
        prism(cap_outline, CAP, material=trim_hi_mat, name="lid_cap_right", x=-(AW - CAP / 2), y_base=HB),
    ]

    inner_len = 2 * AW - 2 * CAP
    skirts = [
        mw.box(inner_len, HS, T, material=wood_mats[0], name="lid_skirt_front").place(
            "bottom_front", at=mw.Point(0, HB, A)
        ),
        mw.box(inner_len, HS, T, material=wood_mats[0], name="lid_skirt_back").place(
            "bottom_back", at=mw.Point(0, HB, -A)
        ),
    ]

    outer = arc(A, B, phis)
    inner = arc(A - T, B - T, phis)
    lid_boards = []
    for i in range(N):
        outline = [outer[i], outer[i + 1], inner[i + 1], inner[i]]
        lid_boards.append(
            prism(
                outline,
                inner_len,
                material=wood_mats[(i + 2) % 3],
                name=f"lid_board_{i}",
                x=0,
                y_base=HB,
            )
        )

    strap_outline = (
        [(A + ST, 0.0)]
        + arc(A + ST, B + ST, phis)
        + [(-(A + ST), 0.0), (-A, 0.0)]
        + arc(A, B, phis)[::-1]
        + [(A, 0.0)]
    )
    lid_straps = [
        prism(strap_outline, SW, material=band_mat, name=f"lid_strap_{i}", x=x, y_base=HB)
        for i, x in enumerate(STRAP_X)
    ]

    hasp = mw.box(0.06, 0.12, 0.026, material=band_dk_mat, bevel=0.002, name="hasp").place(
        "top_back", at=mw.Point(0, HB + 0.05, A)
    )

    lid = mw.group("lid", caps, skirts, lid_boards, lid_straps, hasp).hinge(
        at=mw.Point(0, HB, hinge_z), about="right", max=110
    )

    loot = mw.socket("loot", floor.at("top"), facing="up")

    return mw.asset("loot_chest", body, lid, loot, budget=3000, palette=pal, look=LOOKS["painted"])
