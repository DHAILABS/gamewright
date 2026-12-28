"""Iron strongbox: box modelling with selections and edits (slice 21).

Shows every edit on parts of a part: bevelled edges, inset panels, vent slots cut with the knife
and extruded inward, hinge knuckles extruded from the lid and rounded with a bevel, a keyhole
plate, rivets along every edge, and a lid on a hinge. Bevelled parts shade with weighted
normals in `realistic` (flat faces, smooth bevels).

    meshwright build examples/strongbox.py
    meshwright build examples/strongbox.py --style painted
"""

import math

import meshwright as mw

W, H, D = 0.60, 0.30, 0.40  # body
LID_H = 0.10
EDGE = 0.012  # bevel on every outer edge


def keyhole(r: float = 0.009, slot_w: float = 0.008, slot_h: float = 0.022) -> list:
    """A keyhole outline: a round head over a tapering slot (one simple polygon)."""
    half = slot_w / 2
    a0 = math.asin(half / r)
    pts = []
    for i in range(17):  # round head, from the slot's right side over the top to its left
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

    # --- body: bevel the outer edges (the rim under the lid stays crisp), recess a panel in each
    # side, cut vent slots in the ends ---
    body = mw.box(W, H, D, material=iron, name="body")
    body_edges = body.edges(sharper=30)          # kept: rivets go along these after the bevel
    sides = body.faces("sides")                  # the four side faces, by id
    ends = body.faces("left") | body.faces("right")
    body = body.bevel(body_edges - body.edges(on="top"), EDGE, segments=3)
    body = body.inset(sides, 0.055, depth=0.006)  # the side faces become recessed panels
    slot = mw.rect(0.16, 0.012, round=0.005)
    body = body.knife(slot, on=ends, at=[(0, 0.045), (0, 0.015), (0, -0.015), (0, -0.045)], depth=0)
    body = body.extrude(body.faces("new"), -0.012, material=dark)  # vents pushed inward
    body = body.place("bottom", at=mw.ORIGIN)

    # --- lid: bevelled (not where it meets the body), raised top panel, two hinge knuckles
    # extruded from its back ---
    lid = mw.box(W, LID_H, D, material=iron, name="lid")
    lid_edges = lid.edges(sharper=30)
    lid_sides = lid.faces("front") | lid.faces("left") | lid.faces("right")  # the back holds the hinges
    lid = lid.bevel(lid_edges - lid.edges(on="bottom"), EDGE, segments=3)
    lid = lid.inset("top", 0.05, depth=-0.008)   # raised panel
    knuckle = mw.rect(0.09, 0.03)
    lid = lid.knife(knuckle, on="back", at=[(-0.17, -0.02), (0.17, -0.02)], depth=0)
    lid = lid.extrude(lid.faces("new"), 0.024)   # knuckles stand out of the back
    caps = lid.faces("new")
    lid = lid.bevel(lid.edges(on=caps, along="left"), 0.011, segments=4)  # round them
    # Move by the box's centre: place("bottom") would centre the bounds, knuckles included.
    lid = lid.move(up=H + LID_H / 2)

    # Hinges: a brass pin through each lid knuckle, held by two body knuckles on leaves screwed
    # to the body's back.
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
            hinge_parts.append(mw.merge(  # one forged piece: a leaf screwed to the back, rolled round the pin
                f"hinge_leaf_{i}_{j}",
                knuckle.turn(90, about="front").place("center", at=(kx, pin_y, pin_z)),
                leaf.place("top", at=(kx, pin_y, -D / 2 - 0.002)),
            ))
    pins = mw.group("hinges", *hinge_parts)

    # --- keyhole plate on the front panel, under the lid ---
    plate = mw.box(0.10, 0.11, 0.008, material=plate_iron, name="keyhole_plate")
    plate = plate.bevel(plate.edges(on="front"), 0.003, segments=1)  # a chamfer
    plate = plate.knife(keyhole(), on="front", at=(0, 0.012), depth=0)
    plate = plate.extrude(plate.faces("new"), -0.005, material=dark)
    plate = plate.place("back", at=(0, H - 0.07, D / 2 - 0.006))
    plate_rivet = mw.lathe([(0.004, 0), (0.004, 0.001), (0.003, 0.0025), (0.0, 0.003)], sides=8,
                           material=brass, name="plate_rivet")
    plate_rivets = plate_rivet.along(plate.edges(on="front", sharper=30), count=1, inset=0.012,
                                     on="front", name="plate_rivets")

    # --- rivets along every edge of body and lid, on the side faces beside each edge ---
    rivet = mw.lathe([(0.0065, 0), (0.0065, 0.0012), (0.005, 0.003), (0.0, 0.0042)], sides=8,
                     material=brass, name="body_rivet")  # copies are named body_rivet_1, _2, ...
    body_rivets = rivet.along(body_edges, spacing=0.065, inset=0.028, on=sides, name="body_rivets")
    body_rivets = body_rivets.move(up=H / 2)
    lid_rivet = rivet.named("lid_rivet")
    lid_rivets = lid_rivet.along(lid_edges, spacing=0.065, inset=0.028, on=lid_sides, name="lid_rivets")
    lid_rivets = lid_rivets.move(up=H + LID_H / 2)

    lid_group = mw.group("lid_assembly", lid, lid_rivets).hinge(
        (0, pin_y, pin_z), about="right", max=105
    )
    return mw.asset(
        "strongbox",
        body, body_rivets, plate, plate_rivets, pins, lid_group,
        style="realistic",
        budget=24000,
    )
