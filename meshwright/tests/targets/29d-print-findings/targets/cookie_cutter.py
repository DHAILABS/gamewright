# request: a 100 mm flower cookie cutter with a 0.6 mm cutting edge, printed on a filament printer
# purpose: print
# style: flat
"""Slice 29d, target 1: one closed sweep, so it prints by the exact path with its edge kept.

The wall's profile (across, up, in mm): a 0.6 mm cutting edge at the bottom, widening to 1.2 mm at
12 mm up, then a 4 mm lip for the hand on top. The path is a closed flower 100 mm across.

    uv run meshwright build tests/targets/29d-print-findings/targets/cookie_cutter.py --render "front left, print"
"""

import math

import meshwright as mw

MM = 0.001


def build(seed: int = 0) -> mw.Asset:
    profile = [(-0.3, 0), (0.3, 0), (0.6, 12), (2.0, 13), (2.0, 15), (-2.0, 15), (-2.0, 13), (-0.6, 12)]
    petals = 6
    pts = []
    for i in range(petals * 4):
        a = 2 * math.pi * i / (petals * 4)
        r = 48.0 if i % 4 == 0 else (42.0 if i % 2 else 36.0)
        pts.append((r * math.cos(a) * MM, 0.0, r * math.sin(a) * MM))
    path = mw.path(*pts, closed=True)
    wall = mw.sweep([(x * MM, y * MM) for x, y in profile], path, color="#d05a7a", name="wall")
    wall = wall.place("bottom", at=mw.ORIGIN)
    return mw.asset("cookie_cutter", wall, detail="high", print=mw.print(process="fdm"))
