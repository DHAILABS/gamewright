# request: a 0.6 mm gear with 20 µm teeth on a 0.1 mm shaft, for micro printing at real size
# purpose: print
# style: flat
"""Slice 29, target 6: a part under a millimetre at real size. A 0.6 mm spur gear, 20 teeth 20 µm
tall and 28 µm wide at the tip, 0.12 mm thick, on a raised 0.24 mm hub with a 0.1 mm shaft standing
through it (all three join, so they print as one piece). `process="micro"`, `unit="micron"`.

    uv run meshwright build tests/targets/29-miniature/targets/micro_gear.py --render "front left, print"
"""

import math

import meshwright as mw

TEETH = 20
R_ROOT = 0.00028     # 0.56 mm across the roots
R_TIP = 0.0003       # 0.6 mm across the tips: teeth 20 µm tall
HUB_R = 0.00012      # 0.24 mm hub
THICK = 0.00012


def gear_outline() -> list[tuple[float, float]]:
    pts = []
    for i in range(TEETH):
        a0 = 2 * math.pi * i / TEETH
        step = 2 * math.pi / TEETH
        # root, flank up, tip (0.3 of a step: 28 µm), flank down
        for frac, r in ((0.0, R_ROOT), (0.1, R_TIP), (0.4, R_TIP), (0.5, R_ROOT)):
            pts.append((r * math.cos(a0 + frac * step), r * math.sin(a0 + frac * step)))
    return pts


def build(seed: int = 0) -> mw.Asset:
    steel = "#9aa3ab"
    gear = mw.extrude(gear_outline(), THICK, color=steel, name="gear").turn(90, about="right").place("bottom", at=mw.ORIGIN)
    hub = mw.cylinder(HUB_R, THICK * 1.6, sides=48, color=steel, name="hub").place("bottom", at=mw.ORIGIN)
    shaft = mw.cylinder(0.00005, 0.0004, sides=32, color="#c8a040", name="shaft").place("bottom", at=mw.ORIGIN)
    return mw.asset(
        "micro_gear",
        gear,
        hub,
        shaft,
        style="flat",
        print=mw.print(process="micro", unit="micron"),
    )
