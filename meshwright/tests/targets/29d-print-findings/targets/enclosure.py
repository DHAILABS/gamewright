# request: a small device enclosure of four printed parts (base, body, crown, status ring), on a filament printer
# purpose: print
# style: flat
"""Slice 29d, round 2, targets 5 and 6: an enclosure like the chat test's "Skippy", about 130 mm tall.

A base plate, a body with 3 mm walls, a display opening and vents (cut with `cut`), a crown on top and a
status ring round the body's neck. Assembled, the parts touch; `separate=True` prints each as its own object.
`JOINTS = True` (or the environment variable MW_ENCLOSURE_JOINTS=1) puts the crown, ring and body on joints
instead, the older way to print parts apart (target 6). MW_ENCLOSURE_EXACT=0 forces the grid, to time it.

    uv run meshwright build tests/targets/29d-print-findings/targets/enclosure.py --render "front left, print"
"""

import os

import meshwright as mw

MM = 0.001
JOINTS = os.environ.get("MW_ENCLOSURE_JOINTS") == "1"
EXACT = os.environ.get("MW_ENCLOSURE_EXACT") != "0"


def build(seed: int = 0) -> mw.Asset:
    W, D = 80, 64  # body outside, mm
    base = mw.box((W + 12) * MM, 8 * MM, (D + 12) * MM, color="#30343a", bevel=2 * MM, name="base")
    base = base.place("bottom", at=mw.ORIGIN)

    # The body: a box 3 mm thick, open at the bottom, with a display window and six vents.
    outer = mw.box(W * MM, 96 * MM, D * MM, color="#e8e4da", name="body")
    inner = mw.box((W - 6) * MM, 96 * MM, (D - 6) * MM, color="#e8e4da", name="hollow").move(up=-3 * MM)
    body = outer.cut(inner)
    window = mw.box(54 * MM, 34 * MM, 10 * MM, color="#202020", name="window").move(up=14 * MM, front=D / 2 * MM)
    body = body.cut(window)
    for i in range(6):
        vent = mw.box(10 * MM, 3 * MM, (D + 10) * MM, color="#202020", name="vent")
        body = body.cut(vent.move(up=(-30 + i * 6) * MM, left=(W / 2 - 1.5) * MM).move(left=0))
    body = body.named("body").place("bottom", at=base.at("top"))

    # The crown: a stepped lathe cap on the body's top.
    crown = mw.lathe([(0, 0), (34 * MM, 0), (34 * MM, 6 * MM), (24 * MM, 14 * MM), (0, 16 * MM)],
                     color="#d06a3a", smooth=True, name="crown")
    crown = crown.place("bottom", at=body.at("top"))

    # The status ring: a round tube lying on the body's top, round the crown.
    top = body.at("top").y
    ring = mw.tube(mw.ring((0, top + 2.5 * MM, 0), 37 * MM), 2.5 * MM, color="#3ab0d0", name="status_ring")

    if JOINTS:
        crown = crown.hinge(at=crown.at("bottom"), about="left", max=1)
        ring = ring.hinge(at=(0, top, 0), about="left", max=1)
        body = body.hinge(at=body.at("bottom"), about="left", max=1)
        return mw.asset("enclosure", base, body, crown, ring, detail="medium", print=mw.print(process="fdm", exact=EXACT))
    return mw.asset("enclosure", base, body, crown, ring, detail="medium",
                    print=mw.print(process="fdm", separate=True, exact=EXACT))
