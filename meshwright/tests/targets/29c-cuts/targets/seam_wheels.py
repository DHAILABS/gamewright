# request: a user's two seam-allowance wheels (15 and 20 mm allowance), printed at real size by a print service
# purpose: print
# style: flat
"""Slice 29c, target 1: the seam wheels (slice 29's target 5), now built as geometry rather than
imported: a turned body with a flared rim, 45 and 55 mm across and 3.5 mm thick; a drilled centre
hole for the pencil; six real dimples cut round the top for grip; and the allowance embossed 0.4 mm
proud. Each wheel is one closed part, printed as its own object.

    uv run meshwright build tests/targets/29c-cuts/targets/seam_wheels.py --render "front left, top, print" --process resin
    uv run meshwright build tests/targets/29c-cuts/targets/seam_wheels.py --render print --process fdm
"""

import math

import meshwright as mw

THICK = 0.0035
HOLE = 0.006  # pencil hole
DIMPLE = 0.0022  # dimple ball radius
DIMPLE_DEPTH = 0.0007
LABEL_H = 0.005
RELIEF = 0.0004


def wheel(across: float, allowance_mm: int, colour: str, name: str) -> mw.Part:
    r = across / 2
    # A disc whose rim flares out under a 45-degree lip (prints without supports bottom down).
    profile = [(0.0, 0.0), (r - 0.0012, 0.0), (r, 0.0012), (r, 0.0020), (r - 0.0015, THICK), (0.0, THICK)]
    body = mw.lathe(profile, sides=96, color=colour, name=name).move(up=THICK / 2)
    body = body.drill(HOLE, on="top")
    # Six dimples on a ring between the label and the rim: balls whose centres sit above the top.
    ring = r * 0.72
    balls = []
    for k in range(6):
        a = math.radians(30 + 60 * k)
        balls.append(
            mw.lathe(
                [(DIMPLE * math.sin(math.pi * i / 8), -DIMPLE * math.cos(math.pi * i / 8)) for i in range(9)],
                sides=16,
                color=colour,
            ).move(left=ring * math.cos(a), front=ring * math.sin(a), up=THICK + DIMPLE - DIMPLE_DEPTH)
        )
    body = body.cut(balls)
    label = mw.text(f"{allowance_mm} mm", LABEL_H, weight=0.16)
    return body.emboss(label, RELIEF, on="top", at=(0.0, -r * 0.42))


def build(seed: int = 0) -> mw.Asset:
    small = wheel(0.045, 15, "#d8c49a", "wheel_15mm")
    large = wheel(0.055, 20, "#9ab8d8", "wheel_20mm").move(left=0.058)
    return mw.asset(
        "seam_wheels",
        small,
        large,
        mw.allow("floating_parts", reason="two wheels, printed as two objects"),
        style="flat",
        print=mw.print(process="resin"),
    )
