"""Loot chest: boarded wooden chest with corner posts, iron straps, a rounded
hinged lid, an iron lock plate, and a `loot` socket on the inside floor."""

import math
import random

import meshwright as mw

# Overall envelope (shut): width x depth x height ~ 1.00 x 0.66 x 0.64 m
W, D = 1.00, 0.636   # posts; hinge barrels + hasp bring the total to ~0.66
HB = 0.40          # body height (top rim of the open box)
P = 0.07           # corner post section
INSET = 0.012      # wall outer face sits this far inside the post faces
WT = 0.035         # wall board thickness
FOOT = 0.025       # posts stand this far below the walls (little feet)
FT = 0.03          # floor board thickness
ST, SW = 0.014, 0.06   # iron strap thickness and width
STRAP_X = (-0.25, 0.25)

# Lid
A = D / 2 - INSET      # lid half-depth (flush with the wall faces)
AW = W / 2 - INSET     # lid half-width
HS = 0.06              # straight skirt below the curve
B = 0.1706             # rise of the curved top (strap crown lands at ~0.64 m)
T = 0.03               # lid board thickness
CAP = 0.04             # end-cap thickness
N = 7                  # boards around the curve


def prism(outline, length, *, color, name, x, y_base):
    """Extrude an (z, y) outline along the asset's left-right axis.

    `outline` points are (front-back, up) offsets; result is placed so the
    outline's own coordinates land at z = u, y = y_base + v, centred on x.
    """
    us = [p[0] for p in outline]
    vs = [p[1] for p in outline]
    cu = (min(us) + max(us)) / 2
    cv = (min(vs) + max(vs)) / 2
    part = mw.extrude(outline, length, color=color, name=name).turn(-90, about="up")
    return part.place("center", at=mw.Point(x, y_base + cv, cu))


def arc(da, db, phis):
    return [(da * math.cos(f), HS + db * math.sin(f)) for f in phis]


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    pal = mw.palette("palette.json")
    wood = [pal["chest_wood_s0"], pal["chest_wood_s1"], pal["chest_wood_s2"]]
    off = rng.randrange(3)
    wood = wood[off:] + wood[:off]
    trim, trim_hi = pal["chest_trim_s1"], pal["chest_trim_s2"]
    band, band_dk = pal["chest_band_s1"], pal["chest_band_s0"]
    lock = pal["chest_lock_s1"]

    # ---------------- body ----------------
    posts = []
    for sx, lx in ((1, "left"), (-1, "right")):
        for sz, lz in ((1, "front"), (-1, "back")):
            posts.append(
                mw.box(P, HB, P, color=trim, name=f"post_{lz}_{lx}").place(
                    "bottom", at=mw.Point(sx * (W / 2 - P / 2), 0, sz * (D / 2 - P / 2))
                )
            )

    ph = (HB - FOOT) / 3
    boards = []
    for k in range(3):
        y = FOOT + k * ph
        c_fb = wood[k % 3]
        c_side = wood[(k + 1) % 3]
        boards += [
            mw.box(W - 2 * P, ph, WT, color=c_fb, name=f"board_front_{k}").place(
                "bottom_front", at=mw.Point(0, y, D / 2 - INSET)
            ),
            mw.box(W - 2 * P, ph, WT, color=c_fb, name=f"board_back_{k}").place(
                "bottom_back", at=mw.Point(0, y, -(D / 2 - INSET))
            ),
            mw.box(WT, ph, D - 2 * P, color=c_side, name=f"board_left_{k}").place(
                "bottom_left", at=mw.Point(W / 2 - INSET, y, 0)
            ),
            mw.box(WT, ph, D - 2 * P, color=c_side, name=f"board_right_{k}").place(
                "bottom_right", at=mw.Point(-(W / 2 - INSET), y, 0)
            ),
        ]

    floor = mw.box(
        W - 2 * (INSET + WT), FT, D - 2 * (INSET + WT), color=wood[1], name="floor"
    ).place("bottom", at=mw.Point(0, FOOT, 0))

    sh = HB - FOOT
    straps = []
    for i, x in enumerate(STRAP_X):
        straps += [
            mw.box(SW, sh, ST, color=band, name=f"strap_front_{i}").place(
                "bottom_back", at=mw.Point(x, FOOT, D / 2 - INSET)
            ),
            mw.box(SW, sh, ST, color=band, name=f"strap_back_{i}").place(
                "bottom_front", at=mw.Point(x, FOOT, -(D / 2 - INSET))
            ),
        ]
    straps += [
        mw.box(ST, sh, SW, color=band, name="strap_left").place(
            "bottom_right", at=mw.Point(W / 2 - INSET, FOOT, 0)
        ),
        mw.box(ST, sh, SW, color=band, name="strap_right").place(
            "bottom_left", at=mw.Point(-(W / 2 - INSET), FOOT, 0)
        ),
    ]

    lock_plate = mw.box(0.16, 0.16, 0.02, color=lock, name="lock_plate").place(
        "top_back", at=mw.Point(0, HB - 0.005, D / 2 - INSET)
    )

    hinge_z = -(A + ST)
    knuckles = [
        mw.rod(
            (x - 0.045, HB, hinge_z), (x + 0.045, HB, hinge_z), 0.012,
            sides=6, color=band_dk, name=f"hinge_knuckle_{i}",
        )
        for i, x in enumerate(STRAP_X)
    ]

    body = mw.group(
        "body",
        mw.group("frame", posts, floor),
        mw.group("boards", boards),
        mw.group("ironwork", straps, lock_plate, knuckles),
    )

    # ---------------- lid ----------------
    phis = [math.pi * i / N for i in range(N + 1)]
    cap_outline = [(A, 0.0), *arc(A, B, phis), (-A, 0.0)]
    caps = [
        prism(cap_outline, CAP, color=trim_hi, name="lid_cap_left", x=AW - CAP / 2, y_base=HB),
        prism(cap_outline, CAP, color=trim_hi, name="lid_cap_right", x=-(AW - CAP / 2), y_base=HB),
    ]

    inner_len = 2 * AW - 2 * CAP
    skirts = [
        mw.box(inner_len, HS, T, color=wood[0], name="lid_skirt_front").place(
            "bottom_front", at=mw.Point(0, HB, A)
        ),
        mw.box(inner_len, HS, T, color=wood[0], name="lid_skirt_back").place(
            "bottom_back", at=mw.Point(0, HB, -A)
        ),
    ]

    outer = arc(A, B, phis)
    inner = arc(A - T, B - T, phis)
    lid_boards = []
    for i in range(N):
        outline = [outer[i], outer[i + 1], inner[i + 1], inner[i]]
        lid_boards.append(
            prism(outline, inner_len, color=wood[(i + 2) % 3], name=f"lid_board_{i}",
                  x=0, y_base=HB)
        )

    strap_outline = (
        [(A + ST, 0.0)]
        + arc(A + ST, B + ST, phis)
        + [(-(A + ST), 0.0), (-A, 0.0)]
        + arc(A, B, phis)[::-1]
        + [(A, 0.0)]
    )
    lid_straps = [
        prism(strap_outline, SW, color=band, name=f"lid_strap_{i}", x=x, y_base=HB)
        for i, x in enumerate(STRAP_X)
    ]

    hasp = mw.box(0.06, 0.12, 0.026, color=band_dk, name="hasp").place(
        "top_back", at=mw.Point(0, HB + 0.05, A)
    )

    lid = mw.group("lid", caps, skirts, lid_boards, lid_straps, hasp).hinge(
        at=mw.Point(0, HB, hinge_z), about="right", max=110
    )

    loot = mw.socket("loot", floor.at("top"), facing="up")

    return mw.asset("loot_chest", body, lid, loot, budget=800, palette=pal)
