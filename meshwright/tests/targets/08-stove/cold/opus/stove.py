"""Cast-iron schoolroom wood stove on a raised brick hearth (realistic style).

Stove body 0.6 W x 0.5 D x 0.7 H on four short cast legs, moulded top edge,
hinged firebox door (hinges on the stove's own left, +X) with a cast air grille
and a brass knob, a brass rail on short brackets round the top, and a 0.15 m
stove pipe rising from the back of the top to 2.2 m. The hearth is 1.0 x 0.9 x
0.12 m of bricks in pale mortar; the stove is set back from its front edge.

Behind the door is a real firebox: the front plate and door frame have an opening
into a soot-black liner with a grate, seen through the door grille and when the
door swings open.
"""

import random

import meshwright as mw

P = mw.Point

# Hearth
HEARTH_W, HEARTH_D, HEARTH_H = 1.0, 0.9, 0.12
PROUD = 0.004          # bricks stand proud of the mortar core by this much
JOINT = 0.008          # mortar joint width
BRICK_L = 0.215
BRICK_W = 0.1025
COURSES = [(0.0, 0.056), (0.064, 0.12)]   # two perimeter courses (y ranges)
PAVER_T = 0.03

# Stove
ZC = -0.10             # stove centre (front-back): set back from hearth front
LEG_H = 0.10
BODY_W, BODY_D, BODY_H = 0.60, 0.50, 0.60
SHELL_T = 0.012        # cast wall thickness
FRONT_T = 0.012        # front plate thickness
FIRE_W, FIRE_H = 0.30, 0.22   # firebox mouth
RAIL_Y = 0.80
RAIL_OUT = 0.05        # how far the rail stands out from the body
RAIL_R = 0.011
PIPE_R = 0.075
PIPE_TOP = 2.2


def _runs(lo, hi, length, joint, offset, min_len=0.05):
    """Running-bond intervals along [lo, hi], first brick shifted back by offset."""
    out = []
    p = lo - offset
    while p < hi - 1e-6:
        a, b = max(p, lo), min(p + length, hi)
        if b - a > 1e-6:
            out.append([a, b])
        p += length + joint
    # the last brick may stop up to one joint short of the corner, which would expose the
    # mortar core on the hearth's end; run it out to the corner instead
    if out and out[-1][1] < hi:
        out[-1][1] = hi
    # never leave a sliver: fold a too-short end brick into its neighbour
    if len(out) > 1 and out[-1][1] - out[-1][0] < min_len:
        out.pop()
        out[-1][1] = hi
    if len(out) > 1 and out[0][1] - out[0][0] < min_len:
        out.pop(0)
        out[0][0] = lo
    return out


def _hearth(rng, pal):
    # Each brick is its own box, so use the continuous fired-clay base: the "brick"
    # base paints its own bond and pale mortar, which would outline every box.
    # Floor dirt settles as a crevice deposit, heaviest on the lowest course.
    dirt = dict(coating="soot", coating_tint=pal.floor_dirt)
    mortar = mw.material("plaster", tint=pal.mortar, **dirt, wear=0.45, grime=0.6, scale=0.5)
    low_a = mw.material("terracotta", tint=pal.brick, **dirt, wear=0.7, grime=1.0)
    low_b = mw.material("terracotta", tint=pal.brick_dark, **dirt, wear=0.7, grime=1.0)
    up_a = mw.material("terracotta", tint=pal.brick, **dirt, wear=0.35, grime=0.6)
    up_b = mw.material("terracotta", tint=pal.brick_dark, **dirt, wear=0.35, grime=0.6)
    top_a = mw.material("terracotta", tint=pal.brick, grime=0.3)
    top_b = mw.material("terracotta", tint=pal.brick_dark, grime=0.3)

    hw, hd = HEARTH_W / 2, HEARTH_D / 2
    core = mw.box(
        HEARTH_W - 2 * PROUD, HEARTH_H - PROUD, HEARTH_D - 2 * PROUD,
        material=mortar, name="hearth_mortar",
    ).place("bottom", at=mw.ORIGIN)

    half = (BRICK_L + JOINT) / 2
    inner_z = (-hd + BRICK_W + JOINT, hd - BRICK_W - JOINT)
    courses = []
    for ci, (y0, y1) in enumerate(COURSES):
        mats = (low_a, low_b) if ci == 0 else (up_a, up_b)
        h, yc = y1 - y0, (y0 + y1) / 2
        bricks = []

        def pick():
            return mats[1] if rng.random() < 0.4 else mats[0]

        # front and back faces run the full width (they turn the corners)
        for zf, off in ((hd - BRICK_W / 2, 0.0 if ci == 0 else half),
                        (-hd + BRICK_W / 2, half if ci == 0 else 0.0)):
            for a, b in _runs(-hw, hw, BRICK_L, JOINT, off):
                bricks.append(
                    mw.box(b - a, h, BRICK_W, material=pick())
                    .place("center", at=P((a + b) / 2, yc, zf))
                )
        # left and right faces fill between them
        for xf, off in ((hw - BRICK_W / 2, half if ci == 0 else 0.0),
                        (-hw + BRICK_W / 2, 0.0 if ci == 0 else half)):
            for a, b in _runs(inner_z[0], inner_z[1], BRICK_L, JOINT, off):
                bricks.append(
                    mw.box(BRICK_W, h, b - a, material=pick())
                    .place("center", at=P(xf, yc, (a + b) / 2))
                )
        courses.append(mw.merge(f"hearth_course_{ci + 1}", *bricks))

    # flat pavers filling the top inside the border course
    x0, x1 = -hw + BRICK_W + JOINT, hw - BRICK_W - JOINT
    z0, z1 = inner_z
    rows = 6
    row_w = ((z1 - z0) - (rows - 1) * JOINT) / rows
    pavers = []
    for r in range(rows):
        zc = z0 + row_w / 2 + r * (row_w + JOINT)
        off = 0.0 if r % 2 == 0 else half
        for a, b in _runs(x0, x1, BRICK_L, JOINT, off):
            m = top_b if rng.random() < 0.4 else top_a
            pavers.append(
                mw.box(b - a, PAVER_T, row_w, material=m)
                .place("top", at=P((a + b) / 2, HEARTH_H, zc))
            )
    paving = mw.merge("hearth_pavers", *pavers)
    return mw.group("hearth", core, *courses, paving)


def _seg(a, b):
    return mw.path(a, b, smooth=False)


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    pal = mw.palette("palette.json")

    # ---- materials ------------------------------------------------------------------
    # Blackened cast iron. The palette's "iron" (#3a3734) is darker than any bare-metal
    # albedo (a metallic base tinted with it trips metal_tint and reads as plastic), and a
    # material carries one coating, so stove-black paint would leave no slot for rust or
    # soot. Old blackened/oxidised cast iron is a rough dielectric surface, so the iron
    # uses the non-metallic, finely pored "terracotta" recipe tinted to palette iron, with
    # rust or soot as the coating where each belongs.
    def iron(coating, wear, grime, tint_coat=None):
        kw = dict(coating=coating, wear=wear, grime=grime)
        if tint_coat is not None:
            kw["coating_tint"] = tint_coat
        return mw.material("terracotta", tint=pal.iron, **kw)

    iron_body = iron("rust", 0.15, 0.45)          # big flat walls: rust only in crevices
    iron_trim = iron("rust", 0.40, 0.55)          # moulding, panels: rust in the joints
    iron_low = iron("rust", 0.50, 0.80)           # plinth and feet near the floor
    iron_soot = iron("soot", 0.55, 0.45, pal.soot)    # door, front plate, top plate, pipe
    iron_soot_heavy = iron("soot", 0.90, 0.55, pal.soot)  # door frame, pipe collar
    firebox_mat = iron("soot", 1.0, 0.9, pal.soot)    # inside the firebox

    # Brass: the base polishes bright where worn; tarnish = grime + a little verdigris.
    # Four steps from the polished front of the rail to the dull back, changing only at
    # bracket eyes so no hard seam shows on the bare rail.
    brass_steps = [
        mw.material("brass", tint=pal.brass, wear=0.9, grime=0.0),
        mw.material("brass", tint=pal.brass, wear=0.6, grime=0.35),
        mw.material("brass", tint=pal.brass, coating="verdigris", wear=0.12, grime=0.7),
        mw.material("brass", tint=pal.brass, coating="verdigris", wear=0.25, grime=1.0),
    ]
    brass_bright, brass_dull = brass_steps[0], brass_steps[-1]

    hearth = _hearth(rng, pal)
    floor_y = HEARTH_H

    # ---- legs, plinth, body, moulded top -------------------------------------------
    leg_profile = [(0.030, 0.0), (0.024, 0.015), (0.020, 0.045), (0.026, 0.080), (0.036, LEG_H)]
    legs = []
    for sx, lx in ((1, "left"), (-1, "right")):
        for sz, lz in ((1, "front"), (-1, "back")):
            legs.append(
                mw.lathe(leg_profile, sides=12, smooth=True, material=iron_low, name=f"leg_{lz}_{lx}")
                .place("bottom", at=P(sx * 0.255, floor_y, ZC + sz * 0.205))
                .smooth()
            )
    plinth = mw.box(0.63, 0.03, 0.53, bevel=0.006, material=iron_low, name="plinth").place(
        "bottom", at=P(0, floor_y + LEG_H, ZC)
    )
    y_body = plinth.at("top").y
    z_back = ZC - BODY_D / 2
    z_front = ZC + BODY_D / 2                      # front face of the front plate
    # hollow cast shell, open at the front; the front plate closes it
    shell = mw.box(
        BODY_W, BODY_H, BODY_D - FRONT_T, wall=SHELL_T, open="front", material=iron_body, name="body"
    ).place("bottom_back", at=P(0, y_body, z_back))
    door_y = y_body + 0.33                          # firebox / door centre height
    fire_sill = door_y - FIRE_H / 2 - y_body
    front_plate = mw.wall(
        P(-BODY_W / 2, y_body, z_front - FRONT_T / 2), P(BODY_W / 2, y_body, z_front - FRONT_T / 2),
        height=BODY_H, thickness=FRONT_T, material=iron_soot, name="front_plate",
        openings=[mw.opening(at=BODY_W / 2, width=FIRE_W, height=FIRE_H, sill=fire_sill)],
    )
    y_top = y_body + BODY_H
    bead = mw.box(0.615, 0.015, 0.515, bevel=0.005, material=iron_trim, name="top_bead").place(
        "bottom", at=P(0, y_top, ZC)
    )
    cove = mw.box(
        0.615, 0.025, 0.515, taper=(0.645 / 0.615, 0.545 / 0.515), material=iron_trim, name="top_cove"
    ).place("bottom", at=bead.at("top"))
    top_plate = mw.box(0.65, 0.03, 0.55, bevel=0.008, material=iron_soot, name="top_plate").place(
        "bottom", at=cove.at("top")
    )
    panel_left = mw.box(0.012, 0.40, 0.34, bevel=0.004, material=iron_trim, name="side_panel_left").place(
        "right", at=P(BODY_W / 2, y_body + BODY_H / 2 - 0.02, ZC)
    )
    panel_right = panel_left.mirrored("left", at=P(0, 0, ZC), name="side_panel_right")

    # ---- firebox: liner and grate seen through the mouth -----------------------------
    liner_w, liner_h, liner_d = FIRE_W + 0.06, FIRE_H + 0.06, 0.30
    z_inner = z_front - FRONT_T                     # back face of the front plate
    liner = mw.box(liner_w, liner_h, liner_d, wall=0.01, open="front", material=firebox_mat).place(
        "front", at=P(0, door_y, z_inner)
    )
    floor_top = liner.at("bottom").y + 0.01
    grate = [
        mw.rod(P(x, floor_top + 0.006, liner.at("back").z + 0.01), P(x, floor_top + 0.006, z_inner - 0.02),
               0.006, sides=8, material=firebox_mat)
        for x in (-0.12, -0.06, 0.0, 0.06, 0.12)
    ]
    firebox = mw.merge("firebox", liner, *grate)

    # ---- door frame (a cast ring round the mouth) -----------------------------------
    frame_w, frame_h, frame_t = 0.42, 0.34, 0.015
    frame = mw.wall(
        P(-frame_w / 2, door_y - frame_h / 2, z_front + frame_t / 2),
        P(frame_w / 2, door_y - frame_h / 2, z_front + frame_t / 2),
        height=frame_h, thickness=frame_t, material=iron_soot_heavy, name="door_frame",
        openings=[mw.opening(at=frame_w / 2, width=FIRE_W, height=FIRE_H, sill=(frame_h - FIRE_H) / 2)],
    )
    z_ff = z_front + frame_t                        # frame front face

    # ---- firebox door with a real grille opening --------------------------------------
    door_w, door_h, door_t = 0.36, 0.28, 0.02
    gw, gh = 0.20, 0.09
    gy = door_y - 0.03
    zc_d = z_ff + door_t / 2
    door_panel = mw.wall(
        P(-door_w / 2, door_y - door_h / 2, zc_d), P(door_w / 2, door_y - door_h / 2, zc_d),
        height=door_h, thickness=door_t, material=iron_soot, name="door_panel",
        openings=[mw.opening(at=door_w / 2, width=gw, height=gh, sill=gy - gh / 2 - (door_y - door_h / 2))],
    )
    z_df = z_ff + door_t                            # door front face

    grille_bits = [
        mw.box(gw + 0.024, 0.012, 0.008, material=iron_soot).place("back", at=P(0, gy + gh / 2 + 0.006, z_df)),
        mw.box(gw + 0.024, 0.012, 0.008, material=iron_soot).place("back", at=P(0, gy - gh / 2 - 0.006, z_df)),
        mw.box(0.012, gh, 0.008, material=iron_soot).place("back", at=P(gw / 2 + 0.006, gy, z_df)),
        mw.box(0.012, gh, 0.008, material=iron_soot).place("back", at=P(-gw / 2 - 0.006, gy, z_df)),
    ]
    nbars = 7
    for i in range(nbars):
        bx = -gw / 2 + (i + 1) * gw / (nbars + 1)
        grille_bits.append(mw.box(0.009, gh, 0.014, material=iron_soot).place("center", at=P(bx, gy, zc_d)))
    grille = mw.merge("door_grille", *grille_bits)

    knuckle_r = 0.012
    px = door_w / 2 + 0.014
    pz = z_ff + knuckle_r
    fixed_bits, door_bits = [], []
    for dy in (0.09, -0.09):
        yh = door_y + dy
        fixed_bits.append(
            mw.cylinder(knuckle_r, 0.03, sides=12, material=iron_soot).place("center", at=P(px, yh, pz))
        )
        fixed_bits.append(
            mw.box(0.016, 0.03, 0.004, material=iron_soot).place("back_right", at=P(px, yh, z_ff))
        )
        for sign in (1, -1):
            yk = yh + sign * 0.025
            door_bits.append(
                mw.cylinder(knuckle_r, 0.02, sides=12, material=iron_soot).place("center", at=P(px, yk, pz))
            )
            door_bits.append(
                mw.box(0.09, 0.02, 0.005, material=iron_soot).place("back_left", at=P(px, yk, z_df))
            )
    frame_hinges = mw.merge("hinge_knuckles_fixed", *fixed_bits).smooth()
    door_hinges = mw.merge("door_hinge_straps", *door_bits).smooth()

    knob = (
        mw.lathe(
            [(0.008, 0.0), (0.008, 0.022), (0.017, 0.033), (0.022, 0.046), (0.016, 0.060), (0.0, 0.065)],
            sides=12, smooth=True, material=brass_bright, name="door_knob",
        )
        .smooth()
        .turn(90, about="left")
        .place("back", at=P(-door_w / 2 + 0.045, door_y, z_df))
    )
    door = mw.group("firebox_door", door_panel, door_hinges, grille, knob).hinge(
        at=P(px, door_y, pz), about="up", max=100
    )

    # ---- brass rail on bracketed eyes ------------------------------------------------
    A = BODY_W / 2 + RAIL_OUT
    zf = ZC + BODY_D / 2 + RAIL_OUT
    zb = ZC - BODY_D / 2 - RAIL_OUT
    r = 0.06
    s = r * (1 - 0.70710678)
    y = RAIL_Y
    z_side_eye = ZC                                 # where the side steps change
    # step 0: front run; 1: corners; 2: front half of the sides; 3: rest (dull)
    front_run = _seg(P(-A + r, y, zf), P(A - r, y, zf))
    corners = [
        mw.arc(P(-A, y, zf - r), P(-A + s, y, zf - s), P(-A + r, y, zf)),
        mw.arc(P(A - r, y, zf), P(A - s, y, zf - s), P(A, y, zf - r)),
    ]
    sides_front = [_seg(P(A, y, zf - r), P(A, y, z_side_eye)), _seg(P(-A, y, z_side_eye), P(-A, y, zf - r))]
    back_run = (
        _seg(P(A, y, z_side_eye), P(A, y, zb + r))
        .then(mw.arc(P(A, y, zb + r), P(A - s, y, zb + s), P(A - r, y, zb)))
        .then(_seg(P(A - r, y, zb), P(-A + r, y, zb)))
        .then(mw.arc(P(-A + r, y, zb), P(-A + s, y, zb + s), P(-A, y, zb + r)))
        .then(_seg(P(-A, y, zb + r), P(-A, y, z_side_eye)))
    )

    def tube(path, mat):
        return mw.tube(path, RAIL_R, sides=12, material=mat)

    rail_front = tube(front_run, brass_steps[0]).named("rail_front").smooth()
    rail_corners = mw.merge("rail_corners", *[tube(c, brass_steps[1]) for c in corners]).smooth()
    rail_sides_front = mw.merge("rail_sides_front", *[tube(p, brass_steps[2]) for p in sides_front]).smooth()
    rail_back = tube(back_run, brass_steps[3]).named("rail_sides_back").smooth()

    # brackets end in an eye round the rail; eyes sit on every step change
    bracket_bits = []
    eye_r, eye_len = 0.016, 0.022

    def eye_along_x(pt):
        return mw.cylinder(eye_r, eye_len, sides=12, material=brass_dull).turn(90, about="front").place(
            "center", at=pt)

    def eye_along_z(pt):
        return mw.cylinder(eye_r, eye_len, sides=12, material=brass_dull).turn(90, about="left").place(
            "center", at=pt)

    for x in (-(A - r), A - r):                      # front corners: front -> corner step
        bracket_bits.append(mw.rod(P(x, y, z_front - 0.003), P(x, y, zf), 0.006, sides=8, material=brass_dull))
        bracket_bits.append(eye_along_x(P(x, y, zf)))
    for x in (-0.2, 0.2):                            # back
        bracket_bits.append(mw.rod(P(x, y, z_back + 0.003), P(x, y, zb), 0.006, sides=8, material=brass_dull))
        bracket_bits.append(eye_along_x(P(x, y, zb)))
    for sx in (-1, 1):
        for z in (zf - r, z_side_eye):               # corner -> side step, side -> dull step
            bracket_bits.append(
                mw.rod(P(sx * (BODY_W / 2 - 0.003), y, z), P(sx * A, y, z), 0.006, sides=8, material=brass_dull)
            )
            bracket_bits.append(eye_along_z(P(sx * A, y, z)))
    rail_brackets = mw.merge("rail_brackets", *bracket_bits).smooth()

    # ---- stove pipe (open, hollow flue) -------------------------------------------
    top_y = top_plate.at("top").y
    pipe_z = z_back + 0.11
    collar = (
        mw.lathe(
            [(0.100, 0.0), (0.100, 0.012), (0.090, 0.024), (0.086, 0.030), (0.086, 0.065)],
            sides=24, material=iron_soot_heavy, name="pipe_collar",
        )
        .place("bottom", at=P(0, top_y, pipe_z))
        .smooth()
    )
    pipe_len = PIPE_TOP - top_y
    pipe = mw.lathe(
        [(PIPE_R, 0.0), (PIPE_R, pipe_len)], sides=24, wall=0.002, material=iron_soot, name="stove_pipe"
    ).place("bottom", at=P(0, top_y, pipe_z))
    seams = [
        pipe.band(0.55, 0.57, thickness=0.004, material=iron_soot, name="pipe_seam_1").smooth(),
        pipe.band(1.12, 1.14, thickness=0.004, material=iron_soot, name="pipe_seam_2").smooth(),
    ]
    pipe = pipe.smooth()
    damper_y = top_y + 0.40
    damper_rod = mw.rod(
        P(-PIPE_R - 0.012, damper_y, pipe_z), P(PIPE_R + 0.04, damper_y, pipe_z), 0.005,
        sides=8, material=iron_soot, name="damper_rod",
    )
    damper_grip = mw.box(0.012, 0.014, 0.06, bevel=0.003, material=iron_soot, name="damper_grip").place(
        "right", at=damper_rod.at("left")
    )

    stove = mw.group(
        "stove_body", *legs, plinth, shell, front_plate, firebox, bead, cove, top_plate,
        panel_left, panel_right, frame, frame_hinges,
    )
    rail = mw.group("rail", rail_front, rail_corners, rail_sides_front, rail_back, rail_brackets)
    flue = mw.group("flue", collar, pipe, *seams, damper_rod, damper_grip)

    return mw.asset(
        "stove", hearth, stove, door, rail, flue,
        budget=6000, palette=pal, style="realistic", detail="medium",
    )
