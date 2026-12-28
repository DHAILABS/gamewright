# request: a user's two seam-allowance wheels (15 and 20 mm allowance), printed at real size by a print service
# purpose: print
# style: flat
"""Slice 29, target 5: a user's own model, rebuilt from the hosted build's glb (`models/seam_wheels.glb`,
engine 2026.12.06.3) as six named parts at their own places: each wheel's body, raised label and
"dimple". Real size, 45 and 55 mm across, 3.5 mm thick; printed as two objects.

    uv run meshwright build tests/targets/29-miniature/targets/seam_wheels.py --render "front left, print" --process fdm
"""

import meshwright as mw

NODES = [
    "wheel_15mm_body", "wheel_15mm_label", "wheel_15mm_dimple",
    "wheel_20mm_body", "wheel_20mm_label", "wheel_20mm_dimple",
]


def build(seed: int = 0) -> mw.Asset:
    parts = [mw.mesh("seam_wheels", node=n, origin="model", name=n) for n in NODES]
    return mw.asset(
        "seam_wheels",
        *parts,
        mw.allow("floating_parts", reason="two wheels, printed as two objects"),
        style="flat",
        print=mw.print(process="resin"),
    )
