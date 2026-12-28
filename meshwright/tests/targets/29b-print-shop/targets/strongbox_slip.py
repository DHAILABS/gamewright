# request: the iron strongbox as a printed box whose lid slips on, ordered in resin or PLA
# purpose: print
# style: realistic
"""Slice 29b, target 2: the strongbox (examples/strongbox.py) with a skirt under its lid that
slips over the box's top, touching it in the model. `mw.fit("slip", lid, box)` cuts the lid back
from the box by the chosen material's clearance when printed (0.15 mm in the example shop's
standard resin, 0.3 mm in its PLA); the glb keeps the skirt touching.

    uv run meshwright build tests/targets/29b-print-shop/targets/strongbox_slip.py --process shop:resin_standard --render "print preview"
    uv run meshwright build tests/targets/29b-print-shop/targets/strongbox_slip.py --process shop:pla --render "print preview"
"""

import math

import meshwright as mw

W, H, D = 0.60, 0.30, 0.40  # body
LID_H = 0.10
EDGE = 0.012  # bevel on every outer edge
SKIRT_T = 0.02  # the lid's skirt: wall thickness and height
SKIRT_H = 0.018


def keyhole(r: float = 0.009, slot_w: float = 0.008, slot_h: float = 0.022) -> list:
    half = slot_w / 2
    a0 = math.asin(half / r)
    pts = []
    for i in range(17):
        a = -math.pi / 2 + a0 + (2 * math.pi - 2 * a0) * i / 16
        pts.append((r * math.cos(a), r * math.sin(a)))
    pts.append((-half * 1.4, -slot_h))
    pts.append((half * 1.4, -slot_h))
    return pts


def build(seed: int = 0) -> mw.Asset:
    iron = mw.material("cast_iron", coating="blacking", coating_tint="#24262a", wear=0.35, grime=0.3)
    plate_iron = mw.material("steel", coating="blacking", coating_tint="#3b3d40", wear=0.5)
    brass = mw.material("brass", wear=0.3, grime=0.2)
    dark = mw.material("cast_iron", coating="blacking", coating_tint="#0c0c0d")

    body = mw.box(W, H, D, material=iron, name="body")
    body_edges = body.edges(sharper=30)
    sides = body.faces("sides")
    ends = body.faces("left") | body.faces("right")
    body = body.bevel(body_edges - body.edges(on="top"), EDGE, segments=3)
    body = body.inset(sides, 0.055, depth=0.006)
    slot = mw.rect(0.16, 0.012, round=0.005)
    body = body.knife(slot, on=ends, at=[(0, 0.045), (0, 0.015), (0, -0.015), (0, -0.045)], depth=0)
    body = body.extrude(body.faces("new"), -0.012, material=dark)
    body = body.place("bottom", at=mw.ORIGIN)

    lid = mw.box(W, LID_H, D, material=iron, name="lid")
    lid_edges = lid.edges(sharper=30)
    lid_sides = lid.faces("front") | lid.faces("left") | lid.faces("right")
    lid = lid.bevel(lid_edges - lid.edges(on="bottom"), EDGE, segments=3)
    lid = lid.inset("top", 0.05, depth=-0.008)
    knuckle = mw.rect(0.09, 0.03)
    lid = lid.knife(knuckle, on="back", at=[(-0.17, -0.02), (0.17, -0.02)], depth=0)
    lid = lid.extrude(lid.faces("new"), 0.024)
    caps = lid.faces("new")
    lid = lid.bevel(lid.edges(on=caps, along="left"), 0.011, segments=4)
    lid = lid.move(up=H + LID_H / 2)

    # The skirt: four walls round the box's top, their inner faces on the box's outer faces below
    # the lid (a slip fit with no clearance in the model; printing cuts it) and on the lid's sides
    # above, where they join the lid.
    up = 0.02
    sh = SKIRT_H + up
    sy = H - SKIRT_H + sh / 2
    skirt = mw.merge(
        "lid_skirt",
        mw.box(W + 2 * SKIRT_T, sh, SKIRT_T, material=iron).place("center", at=(0, sy, D / 2 + SKIRT_T / 2)),
        mw.box(W + 2 * SKIRT_T, sh, SKIRT_T, material=iron).place("center", at=(0, sy, -D / 2 - SKIRT_T / 2)),
        mw.box(SKIRT_T, sh, D, material=iron).place("center", at=(W / 2 + SKIRT_T / 2, sy, 0)),
        mw.box(SKIRT_T, sh, D, material=iron).place("center", at=(-W / 2 - SKIRT_T / 2, sy, 0)),
    )

    pin_y = H + LID_H / 2 - 0.02
    pin_z = -D / 2 - 0.012
    hinge_parts = []
    for i, x in enumerate((-0.17, 0.17)):
        hinge_parts.append(mw.rod((x - 0.076, pin_y, pin_z), (x + 0.076, pin_y, pin_z), 0.006, sides=12,
                                  material=brass, name=f"pin_{i}"))
        for j, s in enumerate((-1, 1)):
            kx = x + s * 0.061
            knuckle = mw.lathe([(0.0, 0.0), (0.011, 0.0), (0.011, 0.026), (0.0, 0.026)], sides=24,
                               material=plate_iron, name="knuckle")
            leaf = mw.box(0.026, pin_y - (H - 0.075), 0.004, material=plate_iron, name="leaf")
            hinge_parts.append(mw.merge(
                f"hinge_leaf_{i}_{j}",
                knuckle.turn(90, about="front").place("center", at=(kx, pin_y, pin_z)),
                leaf.place("top", at=(kx, pin_y, -D / 2 - 0.002)),
            ))
    pins = mw.group("hinges", *hinge_parts)

    plate = mw.box(0.10, 0.11, 0.008, material=plate_iron, name="keyhole_plate")
    plate = plate.bevel(plate.edges(on="front"), 0.003, segments=1)
    plate = plate.knife(keyhole(), on="front", at=(0, 0.012), depth=0)
    plate = plate.extrude(plate.faces("new"), -0.005, material=dark)
    plate = plate.place("back", at=(0, H - 0.07, D / 2 - 0.006))
    plate_rivet = mw.lathe([(0.004, 0), (0.004, 0.001), (0.003, 0.0025), (0.0, 0.003)], sides=8,
                           material=brass, name="plate_rivet")
    plate_rivets = plate_rivet.along(plate.edges(on="front", sharper=30), count=1, inset=0.012,
                                     on="front", name="plate_rivets")

    rivet = mw.lathe([(0.0065, 0), (0.0065, 0.0012), (0.005, 0.003), (0.0, 0.0042)], sides=8,
                     material=brass, name="body_rivet")
    body_rivets = rivet.along(body_edges, spacing=0.065, inset=0.028, on=sides, name="body_rivets")
    body_rivets = body_rivets.move(up=H / 2)
    lid_rivet = rivet.named("lid_rivet")
    lid_rivets = lid_rivet.along(lid_edges, spacing=0.065, inset=0.028, on=lid_sides, name="lid_rivets")
    lid_rivets = lid_rivets.move(up=H + LID_H / 2)

    lid_group = mw.group("lid_assembly", lid, skirt, lid_rivets).hinge(
        (0, pin_y, pin_z), about="right", max=105
    )
    return mw.asset(
        "strongbox",
        body, body_rivets, plate, plate_rivets, pins, lid_group,
        # The lid slips over the box: everything that is not the lid.
        mw.fit("slip", lid_group, ["body", "body_rivets", "keyhole_plate", "plate_rivets", "hinges"]),
        mw.allow_overlap("lid_skirt", "body", reason="the skirt slips over the box; printing cuts its clearance"),
        style="realistic",
        budget=24000,
        print=mw.print(height_mm=24, process="shop:resin_standard"),
    )
