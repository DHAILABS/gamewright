# request: a user's two seam-allowance wheels, ordered from a print shop in PLA or resin
# purpose: print
# style: flat
"""Slice 29b, target 1: the seam-allowance wheels (slice 29's target 5, the same imported glb)
through the example shop. Each wheel's 2 mm centre hole is declared with `mw.hole`, so it prints
2 mm across after the offer's compensation; the raised labels are checked as text.

    uv run meshwright build tests/targets/29b-print-shop/targets/seam_wheels_shop.py --process shop:pla --render "print preview"
    uv run meshwright build tests/targets/29b-print-shop/targets/seam_wheels_shop.py --process shop:resin_standard
"""

import meshwright as mw

MODEL = "seam_wheels"  # models/seam_wheels.glb: slice 29's copy of a user's hosted build
NODES = [
    "wheel_15mm_body", "wheel_15mm_label", "wheel_15mm_dimple",
    "wheel_20mm_body", "wheel_20mm_label", "wheel_20mm_dimple",
]


def build(seed: int = 0) -> mw.Asset:
    parts = [mw.mesh(MODEL, node=n, origin="model", name=n) for n in NODES]
    holes = []
    for p in parts:
        if p.name.endswith("_body"):
            lo, hi = p.bounds
            centre = ((lo.x + hi.x) / 2, (lo.y + hi.y) / 2, (lo.z + hi.z) / 2)
            holes.append(mw.hole(2.0, at=centre, axis="up", part=p.name))
    return mw.asset(
        "seam_wheels",
        *parts,
        *holes,
        mw.allow("floating_parts", reason="two wheels, printed as two objects"),
        style="flat",
        print=mw.print(process="shop:pla", colour="white"),
    )
