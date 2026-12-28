# request: a 200 mm spatula with a thin flexible blade, printed on a filament printer
# purpose: print
# style: flat
"""Slice 29d, target 2: built from overlapping parts (blade, edge, neck, handle), so it prints on
the grid; at 200 mm the grid meets its 720-cell cap, so the report gives the cell, the deviation
and the thickness numbers.

Lying flat, the length along front-back: a 1.2 mm blade 60 by 80 mm with a 0.6 mm front edge, a
neck and a round handle.

    uv run meshwright build tests/targets/29d-print-findings/targets/spatula.py --render "front left, print"
"""

import meshwright as mw

MM = 0.001


def build(seed: int = 0) -> mw.Asset:
    blade_outline = mw.rect(60 * MM, 80 * MM, round=10 * MM)
    blade = mw.extrude(blade_outline, 1.2 * MM, color="#3c7d5a", name="blade")
    blade = blade.turn(90, about="left").place("bottom_front", at=(0, 0, 100 * MM))
    edge = mw.box(56 * MM, 0.6 * MM, 8 * MM, color="#3c7d5a", name="edge")
    edge = edge.place("bottom_front", at=(0, 0, 105 * MM))
    neck = mw.box(16 * MM, 4 * MM, 30 * MM, color="#3c7d5a", name="neck")
    neck = neck.place("bottom_back", at=(0, 0, 2 * MM)).move(front=10 * MM)
    handle_path = mw.path((0, 6 * MM, -98 * MM), (0, 6 * MM, 18 * MM), smooth=False)
    handle = mw.tube(handle_path, 6 * MM, color="#26342c", name="handle")
    return mw.asset("spatula", blade, edge, neck, handle, detail="medium", print=mw.print(process="fdm"))
