"""Cast-iron wood stove on a brick hearth, heating a village schoolroom."""

import meshwright as mw

# The stove stands set back on the hearth: 0.30 m apron in front, 0.10 m behind.
Z0 = -0.10
FRONT = Z0 + 0.25  # front face of the iron body

BRICK_H = 0.054
JOINT = 0.012
RAIL_Y = 0.92  # height of the brass rail, mid-height of the top moulding


def _ring_course(prefix, k, brick, brick_dark, *, along_x, fixed, span, n, thick):
    """One stack-bonded course of hearth bricks along one side of the hearth ring."""
    y0 = k * (BRICK_H + JOINT)
    length = (span - (n - 1) * JOINT) / n
    parts = []
    for i in range(n):
        c = -span / 2 + length / 2 + i * (length + JOINT)
        mat = brick_dark if (i + k) % 3 == 0 else brick
        if along_x:
            size = (length, BRICK_H, thick)
            pos = mw.Point(c, y0 + BRICK_H / 2, fixed)
        else:
            size = (thick, BRICK_H, length)
            pos = mw.Point(fixed, y0 + BRICK_H / 2, c)
        parts.append(
            mw.box(*size, material=mat, bevel=0.003, name=f"{prefix}_c{k}_{i + 1}").place(
                "center", at=pos
            )
        )
    return parts


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette("palette.json")

    # Materials -------------------------------------------------------------
    # Iron is a dark, rough, low-metal surface: a granite base tinted with the palette
    # iron colour reads as cast iron without the metal_tint warning a dark metal gets.
    iron = mw.material("granite", tint=pal.iron, coating="rust", wear=0.25, grime=0.4)
    iron_sooted = mw.material("granite", tint=pal.iron, coating="soot", wear=0.5, grime=0.5)
    brass_polished = mw.material("brass", tint=pal.brass, wear=0.0, grime=0.0)
    brass_dull = mw.material("brass", tint=pal.brass, wear=0.5, grime=0.8)
    brick = mw.material("brick", tint=pal.brick, wear=0.4, grime=0.6)
    brick_dark = mw.material("brick", tint=pal.brick_dark, wear=0.4, grime=0.7)
    mortar = mw.material("plaster", tint=pal.mortar, wear=0.2, grime=0.5)

    # Hearth: 1.0 x 0.9 x 0.12 m. Bricks form a stack-bonded ring; pale mortar fills
    # the middle (set 1 cm inside the ring so no faces are coplanar) ---------------
    ring = []
    for k in range(2):
        ring += _ring_course("hearth_front", k, brick, brick_dark, along_x=True,
                             fixed=0.405, span=1.0, n=5, thick=0.09)
        ring += _ring_course("hearth_back", k, brick, brick_dark, along_x=True,
                             fixed=-0.405, span=1.0, n=5, thick=0.09)
        ring += _ring_course("hearth_left", k, brick, brick_dark, along_x=False,
                             fixed=0.455, span=0.72, n=4, thick=0.09)
        ring += _ring_course("hearth_right", k, brick, brick_dark, along_x=False,
                             fixed=-0.455, span=0.72, n=4, thick=0.09)
    hearth_core = mw.box(0.98, 0.11, 0.88, material=mortar, name="hearth_core").place(
        "bottom", at=mw.ORIGIN
    )
    hearth_top = mw.box(0.8, 0.01, 0.7, material=brick, name="hearth_top").place(
        "bottom", at=mw.Point(0.0, 0.11, 0.0)
    )
    hearth = mw.group("hearth", hearth_core, hearth_top, mw.group("brick_ring", ring))

    # Stove body: 0.6 w x 0.5 d x 0.7 h, hollow with an open front so the firebox
    # behind the door is a dark interior, not a sealed wall ---------------------
    body = mw.box(0.6, 0.7, 0.5, material=iron_sooted, wall=0.03, open="front",
                  name="body").place("bottom", at=mw.Point(0.0, 0.20, Z0))
    front_plate = mw.wall(
        mw.Point(-0.3, 0.20, FRONT), mw.Point(0.3, 0.20, FRONT),
        height=0.7, thickness=0.03, material=iron_sooted,
        openings=[mw.opening(0.3, 0.34, 0.32, sill=0.15, name="firebox")],
        name="front_plate",
    )
    moulding = mw.box(0.66, 0.04, 0.56, material=iron, bevel=0.008,
                      name="top_moulding").place("bottom", at=body.at("top"))
    legs = [
        mw.box(0.06, 0.08, 0.06, material=iron, bevel=0.01, name=f"leg_{i}").place(
            "top", at=mw.Point(x, 0.20, Z0 + z)
        )
        for i, (x, z) in enumerate([(0.25, 0.18), (-0.25, 0.18), (0.25, -0.18), (-0.25, -0.18)], 1)
    ]

    # Hinge straps on the body and knuckles on the door, on the stove's own left (+X)
    hinge_ys = [0.37, 0.51, 0.65]
    straps = [
        mw.box(0.06, 0.04, 0.008, material=iron, name=f"hinge_strap_{i}").place(
            "back", at=mw.Point(0.21, y, FRONT + 0.015)
        )
        for i, y in enumerate(hinge_ys, 1)
    ]

    # Hinged firebox door: 0.36 x 0.34 m, covers the 0.34 x 0.32 m firebox opening
    door = mw.box(0.36, 0.34, 0.025, material=iron_sooted, name="door").place(
        "back", at=mw.Point(0.0, 0.51, FRONT + 0.015)
    )
    door_front = door.at("front")
    knuckles = [
        mw.cylinder(0.012, 0.03, sides=12, material=iron, name=f"knuckle_{i}").place(
            "center", at=mw.Point(0.18, y, door.at("left").z)
        )
        for i, y in enumerate(hinge_ys, 1)
    ]
    # Air grille: a dark recessed plate with slats and frame bars standing proud of it
    grille_recess = mw.box(0.2, 0.13, 0.004, material=iron_sooted, name="grille_recess").place(
        "back", at=mw.Point(0.0, 0.61, door_front.z)
    )
    grille_bars = [
        mw.box(0.012, 0.13, 0.012, material=iron_sooted, name=f"grille_slat_{i}").place(
            "back", at=mw.Point(x, 0.61, door_front.z)
        )
        for i, x in enumerate([-0.09, -0.054, -0.018, 0.018, 0.054, 0.09], 1)
    ]
    grille_frame = [
        mw.box(0.2, 0.012, 0.014, material=iron_sooted, name="grille_top").place(
            "back", at=mw.Point(0.0, 0.675, door_front.z)
        ),
        mw.box(0.2, 0.012, 0.014, material=iron_sooted, name="grille_bottom").place(
            "back", at=mw.Point(0.0, 0.545, door_front.z)
        ),
    ]
    # Knob with a turned profile: polished brass, pointing out of the door
    knob = (
        mw.lathe(
            [(0.0, 0.0), (0.022, 0.0), (0.024, 0.006), (0.02, 0.016), (0.012, 0.026), (0.0, 0.03)],
            sides=16, material=brass_polished, name="door_knob",
        )
        .turn(90, about="left")
        .place("back", at=door_front.move(right=0.13, down=0.05))
    )
    door_group = mw.group(
        "door_assembly", door, *knuckles, grille_recess, *grille_bars, *grille_frame, knob
    ).hinge(at=door.at("left"), about="up", max=90.0)

    # Brass rail round the top, a little out from the body, on short brackets.
    # Front run polished; the rest of the rail and brackets dull and tarnished.
    fl = mw.Point(0.37, RAIL_Y, Z0 + 0.33)
    fr = mw.Point(-0.37, RAIL_Y, Z0 + 0.33)
    br = mw.Point(-0.37, RAIL_Y, Z0 - 0.33)
    bl = mw.Point(0.37, RAIL_Y, Z0 - 0.33)
    rail_front = mw.rod(fl, fr, 0.012, material=brass_polished, name="rail_front")
    rail_rest = mw.group(
        "rail_rest",
        mw.rod(fr, br, 0.012, material=brass_dull, name="rail_right_run"),
        mw.rod(br, bl, 0.012, material=brass_dull, name="rail_back_run"),
        mw.rod(bl, fl, 0.012, material=brass_dull, name="rail_left_run"),
    )
    # Corner knuckles cover the notched rod ends
    corners = [
        mw.cylinder(0.016, 0.03, sides=12, material=brass_dull, name=f"rail_corner_{i}").place(
            "center", at=p
        )
        for i, p in enumerate([fl, fr, br, bl], 1)
    ]
    brackets = [
        mw.rod(mw.Point(x, RAIL_Y, Z0 + 0.25), mw.Point(x, RAIL_Y, Z0 + 0.33), 0.009,
               material=brass_dull, name=f"bracket_front_{i}")
        for i, x in enumerate([0.2, -0.2], 1)
    ] + [
        mw.rod(mw.Point(x, RAIL_Y, Z0 - 0.25), mw.Point(x, RAIL_Y, Z0 - 0.33), 0.009,
               material=brass_dull, name=f"bracket_back_{i}")
        for i, x in enumerate([0.2, -0.2], 1)
    ] + [
        mw.rod(mw.Point(0.30, RAIL_Y, Z0 + z), mw.Point(0.37, RAIL_Y, Z0 + z), 0.009,
               material=brass_dull, name=f"bracket_left_{i}")
        for i, z in enumerate([0.1, -0.1], 1)
    ] + [
        mw.rod(mw.Point(-0.30, RAIL_Y, Z0 + z), mw.Point(-0.37, RAIL_Y, Z0 + z), 0.009,
               material=brass_dull, name=f"bracket_right_{i}")
        for i, z in enumerate([0.1, -0.1], 1)
    ]

    # Soot-stained collar and open-topped round stove pipe, 0.15 m across, to 2.2 m
    collar = mw.cylinder(0.09, 0.05, sides=24, material=iron_sooted, name="pipe_collar").place(
        "bottom", at=moulding.at("top").move(back=0.16)
    )
    pipe_h = 2.2 - collar.at("top").y
    pipe = mw.lathe(
        [(0.075, 0.0), (0.075, pipe_h)], wall=0.012, sides=24, material=iron_sooted, name="pipe"
    ).place("bottom", at=collar.at("top"))

    return mw.asset(
        "stove",
        hearth,
        mw.group("firebox_body", body, front_plate, moulding, *legs, *straps),
        door_group,
        mw.group("brass_rail", rail_front, rail_rest, *corners, *brackets),
        mw.group("flue", collar, pipe),
        budget=6000,
        palette=pal,
        style="realistic",
    )
