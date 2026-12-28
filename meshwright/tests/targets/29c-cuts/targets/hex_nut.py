# request: an M8 hex nut, printable, with the usual chamfered corners
# purpose: print
# style: realistic
"""Slice 29c, target 4: an M8 hex nut, 13 mm across flats and 6.5 mm thick. The hexagon is a
six-sided lathe; its corners are chamfered by intersecting it with a double cone (30 degrees to
the faces), and the 8 mm bore is drilled through from the top (no thread).

    uv run meshwright build tests/targets/29c-cuts/targets/hex_nut.py --render "front left, top" --process fdm
"""

import math

import meshwright as mw

FLATS = 0.013
THICK = 0.0065
BORE = 0.008


def build(seed: int = 0) -> mw.Asset:
    steel = mw.material("steel", tint="#9ea3a8", wear=0.15, seed=seed)
    corner = FLATS / 2 / math.cos(math.radians(30))
    hexagon = mw.lathe([(0.0, 0.0), (corner, 0.0), (corner, THICK), (0.0, THICK)], sides=6, material=steel, name="nut")
    # The double cone: 95% of the flats at each face, widening at 30 degrees to the face.
    r0 = FLATS / 2 * 0.95
    grow = THICK / 2 / math.tan(math.radians(30))
    cone = mw.lathe([(0.0, 0.0), (r0, 0.0), (r0 + grow, THICK / 2), (r0, THICK), (0.0, THICK)], sides=48, material=steel)
    # Both lathes are centred on their height; the nut is raised onto the ground after.
    nut = hexagon.intersect(cone).drill(BORE, on="top").move(up=THICK / 2)
    return mw.asset("hex_nut", nut, print=mw.print(process="fdm"))
