# Frozen copy of web/frontend/scripts/assets/espresso_machine.py at cdf3800 (a carousel asset built on v2026.12.06.10).
# Slice 32b's tests build this copy; never update it to follow web/.
"""A chrome espresso machine with red enamel side panels, standing on a wooden board.
Beside it are two porcelain cups on saucers, one filled with coffee."""

import math

import meshwright as mw

# Layout (metres). The machine stands on the asset's right half of the board, the cups on the left.
MX = -0.09          # centre of the machine, left-right
BODY_W, BODY_H, BODY_D = 0.30, 0.305, 0.22
BODY_FRONT = 0.01   # z of the body's front face
FOOT_H = 0.024


def ball(radius: float, material, name: str, sides: int = 16) -> mw.Part:
    n = 8
    pts = [
        (max(radius * math.sin(math.pi * i / n), 0.0004), radius - radius * math.cos(math.pi * i / n))
        for i in range(n + 1)
    ]
    return mw.lathe(pts, sides=sides, material=material, name=name).smooth()


def rounded_loop(cx: float, y: float, cz: float, w: float, d: float, r: float) -> mw.Path:
    """A closed rounded rectangle lying flat at height y."""
    pts = []
    corners = ((w / 2 - r, d / 2 - r, 0), (-w / 2 + r, d / 2 - r, 90),
               (-w / 2 + r, -d / 2 + r, 180), (w / 2 - r, -d / 2 + r, 270))
    for ox, oz, a0 in corners:
        for k in range(5):
            a = math.radians(a0 + 90 * k / 4)
            pts.append((cx + ox + r * math.cos(a), y, cz + oz + r * math.sin(a)))
    return mw.path(*pts, smooth=False, closed=True)


def cup_and_saucer(tag: str, at: mw.Point, porcelain, spin: float, coffee=None) -> list:
    saucer = mw.lathe(
        [(0.0005, 0.0), (0.034, 0.0), (0.037, 0.004), (0.058, 0.009), (0.067, 0.014)],
        sides=40, wall=0.003, material=porcelain, name=f"saucer_{tag}",
    ).smooth().place("bottom", at=at)
    cup = mw.lathe(
        [(0.022, 0.0), (0.026, 0.003), (0.034, 0.016), (0.039, 0.034), (0.041, 0.052)],
        sides=40, smooth=True, wall=0.003, material=porcelain, name=f"cup_{tag}",
    ).smooth().place("bottom", at=at.move(up=0.0035))
    c = cup.at("bottom")
    loop = mw.arc(
        mw.Point(c.x + 0.036, c.y + 0.042, c.z),
        mw.Point(c.x + 0.060, c.y + 0.030, c.z),
        mw.Point(c.x + 0.031, c.y + 0.012, c.z),
    )
    handle = mw.tube(loop, 0.0042, sides=10, material=porcelain, name=f"cup_handle_{tag}").smooth()
    handle = handle.turn(spin, about="up", around=c)
    parts = [saucer, cup, handle]
    if coffee is not None:
        parts.append(cup.fill(level=0.82, material=coffee, meniscus=True, name=f"coffee_{tag}"))
    return parts


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "enamel_red": "#a3201c",
            "stripe_cream": "#e6dcc2",
            "plastic_black": "#2b2b2e",
            "walnut": "#5a3a24",
            "coffee": "#3a2114",
            "dial": "#e9e4d6",
            "needle": "#b3261e",
            "lamp": "#ff8a2a",
            "board": "#8a5a36",
            "tray_dark": "#3a3c40",
            "steel": "#d3d5d9",
            "satin": "#c4c7cc",
        }
    )

    # ---- materials -------------------------------------------------------------------------
    chrome = mw.material("chrome", seed=seed)
    brushed = mw.material(mw.base(pal.satin, metal=1.0, roughness=0.42, anisotropy=0.7, name="satin_steel"), seed=seed)
    # Big flat panels in mirror chrome reflect one flat grey, so the shell is a slightly rougher
    # polished steel with a duller, cloudy layer that breaks up the reflection.
    polished = mw.material(mw.base(pal.steel, metal=1.0, roughness=0.28, name="polished_steel"), seed=seed)
    shell = mw.layers(polished, [
        mw.layer(brushed, mask=mw.mask.noise(0.09, kind="cloud", seed=seed + 1).remap(0.35, 0.8), opacity=0.6),
    ])
    black = mw.material("plastic_glossy", tint=pal.plastic_black, seed=seed)
    rubber = mw.material("rubber", tint=pal.plastic_black, seed=seed)
    # The mat the spare cups stand on: rubber with worn, lighter ribs.
    mat_rubber_mat = mw.layers(rubber, [
        mw.layer(mw.material("rubber_worn", seed=seed), mask=mw.mask.stripes("v", width=0.004, gap=0.008) * mw.mask.facing("up")),
    ])
    walnut = mw.material("oak", tint=pal.walnut, coating="lacquer", wear=0.05, seed=seed)
    porcelain = mw.material("porcelain", seed=seed)
    board_mat = mw.material("oak", tint=pal.board, coating="varnish", wear=0.15, seed=seed)
    brass = mw.material("brass", wear=0.15, seed=seed)

    # Side panels: red car paint under a clear coat, a cream band, and paint rubbed off the edges.
    paint = mw.base(pal.enamel_red, roughness=0.45, coat=1.0, coat_roughness=0.04, name="red_enamel")
    cream = mw.base(pal.stripe_cream, roughness=0.4, coat=1.0, coat_roughness=0.04, name="cream_enamel")
    worn = (mw.mask.edges(0.004) * mw.mask.noise(0.012, kind="cloud", seed=seed)).threshold(0.5)
    panel_mat = mw.layers(
        mw.material(paint, seed=seed),
        [
            mw.layer(mw.material(cream, seed=seed), mask=mw.mask.stripes("u", width=0.018, offset=-0.262)),
            mw.layer(brushed, mask=worn),
        ],
    )
    # Drip tray grille: slotted steel with dull water marks.
    marks = mw.mask.noise(0.03, kind="spots", seed=seed + 3).threshold(0.6, soft=0.1)
    grille_mat = mw.layers(mw.material("brushed_steel", cutout="slots", scale=0.5, seed=seed),
                           [mw.layer(mw.material("pewter", seed=seed), mask=marks, opacity=0.8)])
    tray_mat = mw.layers(polished, [mw.layer(mw.material("pewter", seed=seed), mask=marks * mw.mask.facing("up"), opacity=0.7)])

    # ---- board -----------------------------------------------------------------------------
    board = mw.box(0.58, 0.028, 0.47, material=board_mat, bevel=0.006, name="board").place("bottom", at=mw.ORIGIN)
    top_y = board.at("top").y

    # ---- body ------------------------------------------------------------------------------
    feet = []
    for i, (fx, fz) in enumerate(((0.125, -0.02), (-0.125, -0.02), (0.125, -0.18), (-0.125, -0.18), (0.12, 0.125), (-0.12, 0.125))):
        feet.append(
            mw.lathe([(0.016, 0.0), (0.018, 0.004), (0.012, 0.012), (0.012, FOOT_H)], sides=16, material=chrome,
                     name=f"foot_{i + 1}").smooth().place("bottom", at=mw.Point(MX + fx, top_y, BODY_FRONT + fz))
        )
    body_y = top_y + FOOT_H
    body = mw.box(BODY_W, BODY_H, BODY_D, material=shell, bevel=0.008, name="body").place(
        "bottom_front", at=mw.Point(MX, body_y, BODY_FRONT)
    )
    # Vent slots cut into the back.
    body = body.knife(mw.rect(0.16, 0.007, round=0.003), on=body.faces("back"),
                      at=[(0, 0.07 - 0.018 * k) for k in range(5)], depth=0)
    body = body.extrude(body.faces("new"), -0.006, material=mw.material("plastic_matte", tint=pal.tray_dark, seed=seed))

    cap = mw.box(BODY_W + 0.012, 0.008, BODY_D + 0.012, material=mw.material(paint, seed=seed), bevel=0.003, name="top_cap").place(
        "bottom", at=body.at("top"))
    skirt = mw.box(BODY_W + 0.008, 0.012, BODY_D + 0.008, material=chrome, bevel=0.003, name="skirt").place(
        "bottom", at=body.at("bottom").move(up=0.001))
    screw = mw.lathe([(0.0045, 0.0), (0.0045, 0.0012), (0.003, 0.0026), (0.0005, 0.003)], sides=10, material=chrome,
                     name="screw").smooth()
    screws = []
    panels = []
    for side, anchor, mine in (("left", "left", "right"), ("right", "right", "left")):
        p = mw.box(0.005, BODY_H - 0.05, BODY_D - 0.045, material=panel_mat, bevel=0.0015, name=f"panel_{side}").place(
            mine, at=body.at(anchor)
        )
        panels.append(p)
        out = 1.0 if side == "left" else -1.0
        c = p.at(anchor)
        for k, (dy, dz) in enumerate(((1, 1), (1, -1), (-1, 1), (-1, -1))):
            screws.append(screw.turn(-90.0 * out, about="front").place(
                mine, at=mw.Point(c.x, c.y + dy * (BODY_H / 2 - 0.04), c.z + dz * (BODY_D / 2 - 0.038))
            ).named(f"screw_{side}_{k + 1}"))

    fascia = mw.box(BODY_W - 0.03, BODY_H - 0.035, 0.004, material=mw.material("brushed_steel", tint=pal.satin, seed=seed), bevel=0.001, name="fascia").place(
        "back", at=body.at("front").move(up=0.004)
    )
    fz = fascia.at("front").z
    badge = mw.box(0.07, 0.014, 0.003, material=brass, bevel=0.001, name="badge").place(
        "back", at=mw.Point(MX, body_y + 0.075, fz)
    )

    # ---- drip tray -------------------------------------------------------------------------
    tray = mw.box(BODY_W - 0.01, 0.048, 0.15, wall=0.004, open="top", material=tray_mat, name="drip_tray").place(
        "bottom_back", at=mw.Point(MX, body_y + 0.002, BODY_FRONT)
    )
    grille = mw.box(BODY_W - 0.02, 0.003, 0.14, material=grille_mat, name="tray_grille").place(
        "top", at=tray.at("top").move(down=0.002)
    )
    tray_band = mw.box(BODY_W - 0.04, 0.026, 0.003, material=mw.material(paint, seed=seed), bevel=0.001,
                       name="tray_band").place("back", at=tray.at("front"))

    # ---- group head and portafilter --------------------------------------------------------
    gy = body_y + 0.185
    gz = BODY_FRONT + 0.07
    neck = mw.cylinder(0.027, 0.07, sides=24, material=chrome, name="group_neck").smooth().turn(90, about="left").place(
        "back", at=mw.Point(MX, gy, fz - 0.002)
    )
    head = mw.lathe(
        [(0.034, 0.0), (0.040, 0.004), (0.040, 0.022), (0.035, 0.028), (0.035, 0.058), (0.028, 0.068),
         (0.012, 0.074), (0.012, 0.082), (0.0005, 0.084)],
        sides=32, material=chrome, name="group_head",
    ).smooth().place("bottom", at=mw.Point(MX, gy - 0.036, gz))
    filt = mw.lathe(
        [(0.0005, 0.0), (0.026, 0.0), (0.034, 0.006), (0.041, 0.012), (0.041, 0.03)],
        sides=32, material=chrome, name="portafilter",
    ).smooth().place("top", at=head.at("bottom").move(up=0.001))
    spout = mw.box(0.03, 0.012, 0.014, material=chrome, bevel=0.003, name="spout").place(
        "top", at=filt.at("bottom").move(up=0.001)
    )
    pf_c = filt.at("center")
    stem = mw.rod(pf_c.move(front=0.038), pf_c.move(front=0.07, down=0.001), 0.007, sides=12, material=chrome,
                  name="handle_stem").smooth()
    grip = mw.lathe(
        [(0.009, 0.0), (0.012, 0.004), (0.0135, 0.03), (0.0155, 0.07), (0.0145, 0.092), (0.008, 0.1), (0.0005, 0.101)],
        sides=20, material=black, name="handle_grip",
    ).smooth().turn(92, about="left").place("back", at=pf_c.move(front=0.066, down=0.001))
    handle = mw.group("filter_handle", stem, grip).turn(28, about="up", around=pf_c)
    # The brew lever on the side of the group.
    lever_from = mw.Point(MX - 0.03, gy + 0.008, gz)
    lever_to = lever_from.move(right=0.05, up=0.012, front=0.01)
    lever = mw.rod(lever_from, lever_to, 0.0045, sides=10, material=chrome, name="lever").smooth()
    lever_knob = ball(0.011, black, "lever_knob").place("center", at=lever_to)

    # ---- gauge -----------------------------------------------------------------------------
    gauge_c = mw.Point(MX, body_y + 0.243, fz)
    bezel = mw.lathe([(0.032, 0.0), (0.035, 0.003), (0.035, 0.011), (0.032, 0.014)], sides=32, wall=0.004,
                     material=chrome, name="gauge_bezel").smooth().turn(90, about="left").place("back", at=gauge_c)
    dial = mw.cylinder(0.0312, 0.004, sides=32, color=pal.dial, name="gauge_dial").turn(90, about="left").place(
        "back", at=gauge_c.move(front=0.003)
    )
    needle = mw.box(0.002, 0.025, 0.0012, color=pal.needle, name="gauge_needle").place(
        "bottom_back", at=dial.at("front").move(down=0.003)
    ).turn(-40, about="front", around=dial.at("front"))
    ticks = []
    dc = dial.at("front")
    for k in range(9):
        a = math.radians(-120 + 30 * k)
        r = 0.025
        ticks.append(mw.box(0.0016, 0.005, 0.0008, color=pal.plastic_black, name=f"gauge_tick_{k + 1}").place(
            "back", at=mw.Point(dc.x + r * math.sin(a), dc.y + r * math.cos(a), dc.z)).turn(
            -math.degrees(a), about="front", around=mw.Point(dc.x + r * math.sin(a), dc.y + r * math.cos(a), dc.z)))
    hub = mw.cylinder(0.003, 0.003, sides=10, material=brass, name="gauge_hub").turn(90, about="left").place(
        "back", at=dial.at("front")
    )
    glass = mw.cylinder(0.0312, 0.003, sides=32, material=mw.material("glass", clarity=0.9, seed=seed),
                        name="gauge_glass").turn(90, about="left").place("back", at=dial.at("front").move(front=0.0035))

    # ---- valves, wands, switches -----------------------------------------------------------
    extras = []
    for side, sgn in (("steam", 1.0), ("water", -1.0)):
        kx = MX + sgn * 0.105
        ky = body_y + 0.235
        boss = mw.cylinder(0.011, 0.016, sides=16, material=chrome, name=f"{side}_valve").smooth().turn(90, about="left").place(
            "back", at=mw.Point(kx, ky, fz)
        )
        knob = mw.lathe(
            [(0.012, 0.0), (0.021, 0.003), (0.021, 0.016), (0.017, 0.021), (0.0005, 0.022)],
            sides=10, material=black, name=f"{side}_knob",
        ).turn(90, about="left").place("back", at=boss.at("front"))
        joint = ball(0.011, chrome, f"{side}_joint").place("center", at=mw.Point(kx, ky - 0.045, fz + 0.012))
        j = joint.at("center")
        drop = 0.135 if side == "steam" else 0.085
        path = mw.path(
            j,
            j.move(front=0.03, down=0.004, left=sgn * 0.004),
            j.move(front=0.052, down=0.03, left=sgn * 0.012),
            j.move(front=0.060, down=drop * 0.6, left=sgn * 0.022),
            j.move(front=0.066, down=drop, left=sgn * 0.03),
        )
        wand = mw.tube(path, 0.0042, sides=10, material=chrome, name=f"{side}_wand").smooth()
        extras += [boss, knob, joint, wand]
        if side == "steam":
            a, b = path.at(0.52), path.at(0.74)
            extras.append(mw.rod(a, b, 0.0075, sides=12, material=rubber, name="wand_grip").smooth())
            t0, t1 = path.at(0.94), path.at(1.0)
            tip_end = mw.Point(t1.x + (t1.x - t0.x) * 0.6, t1.y + (t1.y - t0.y) * 0.6, t1.z + (t1.z - t0.z) * 0.6)
            extras.append(mw.rod(t0, tip_end, 0.0065, sides=12, material=rubber, name="wand_tip").smooth())

    sw_y = body_y + 0.075
    switch_plate = mw.box(0.022, 0.034, 0.003, material=black, bevel=0.001, name="switch_plate").place(
        "back", at=mw.Point(MX + 0.105, sw_y, fz)
    )
    rocker = mw.box(0.014, 0.022, 0.006, material=mw.material("plastic_matte", tint=pal.enamel_red, seed=seed), bevel=0.0015,
                    name="switch_rocker").place("back", at=switch_plate.at("front").move(back=0.001)).turn(
        -8, about="left", around=switch_plate.at("front"))
    lamp_base = mw.base(pal.lamp, roughness=0.2, transmission=0.5, thickness=0.004, name="lamp_lens")
    lamp = ball(0.006, mw.material(lamp_base, glow=pal.lamp, glow_strength=1.8, seed=seed), "lamp", sides=12).turn(
        90, about="left").place("center", at=mw.Point(MX - 0.105, sw_y + 0.008, fz + 0.001))
    lamp_ring = mw.cylinder(0.009, 0.003, sides=16, material=chrome, name="lamp_ring").smooth().turn(90, about="left").place(
        "back", at=mw.Point(MX - 0.105, sw_y + 0.008, fz))
    extras += [switch_plate, rocker, lamp, lamp_ring]

    # ---- top: cup tray and rail ------------------------------------------------------------
    top = cap.at("top")
    cup_tray = mw.box(BODY_W - 0.03, 0.004, BODY_D - 0.03, material=mat_rubber_mat, bevel=0.001, name="cup_tray").place(
        "bottom", at=top
    )
    rail_y = top.y + 0.03
    rail = mw.tube(rounded_loop(top.x, rail_y, top.z, BODY_W - 0.018, BODY_D - 0.018, 0.02), 0.004, sides=10,
                   material=chrome, name="cup_rail").smooth()
    posts = []
    for i, (px, pz) in enumerate(((1, 1), (-1, 1), (1, -1), (-1, -1), (0, 1), (0, -1))):
        base_pt = mw.Point(top.x + px * (BODY_W / 2 - 0.009 - (0.006 if px else 0)), top.y,
                           top.z + pz * (BODY_D / 2 - 0.009 - (0.006 if not px else 0.0)))
        if px:
            base_pt = mw.Point(top.x + px * (BODY_W / 2 - 0.009), top.y, top.z + pz * (BODY_D / 2 - 0.035))
        posts.append(mw.rod(base_pt, mw.Point(base_pt.x, rail_y, base_pt.z), 0.003, sides=8, material=chrome,
                            name=f"rail_post_{i + 1}").smooth())

    # ---- back: rating plate, screws, power cord ---------------------------------------------
    bk = body.at("back")
    plate = mw.box(0.07, 0.035, 0.002, material=brass, bevel=0.0005, name="rating_plate").place(
        "front", at=bk.move(down=0.085, right=0.06))
    back_bits = [plate]
    for k, (dx, dy) in enumerate(((1, 1), (-1, 1), (1, -1), (-1, -1))):
        back_bits.append(screw.turn(-90, about="left").place(
            "front", at=bk.move(left=dx * (BODY_W / 2 - 0.022), up=dy * (BODY_H / 2 - 0.022))).named(f"screw_back_{k + 1}"))
    for k, (dx, dy) in enumerate(((1, 1), (-1, 1), (1, -1), (-1, -1))):
        back_bits.append(screw.turn(90, about="left").place(
            "back", at=fascia.at("front").move(left=dx * (BODY_W / 2 - 0.024), up=dy * (BODY_H / 2 - 0.027) + (0.05 if dy < 0 else 0.0))).named(f"screw_front_{k + 1}"))
    g = bk.move(down=0.095, left=0.09)
    grommet = mw.cylinder(0.009, 0.01, sides=12, material=rubber, name="cord_grommet").smooth().turn(90, about="left").place(
        "front", at=g)
    cy = top_y + 0.0045
    cord_path = mw.path(
        g, g.move(back=0.022, down=0.01), mw.Point(g.x + 0.02, cy + 0.02, g.z - 0.03), mw.Point(g.x + 0.07, cy, g.z - 0.022),
        mw.Point(g.x + 0.12, cy, g.z - 0.012), mw.Point(g.x + 0.165, cy, g.z + 0.0), mw.Point(g.x + 0.195, cy, g.z + 0.018),
    )
    cord = mw.tube(cord_path, 0.0042, sides=8, material=rubber, name="power_cord").smooth()
    pe, pd = cord_path.at(1.0), cord_path.direction(1.0)
    yaw = math.degrees(math.atan2(pd[0], pd[2]))
    plug = mw.box(0.03, 0.016, 0.034, material=black, bevel=0.004, name="plug").place(
        "back", at=mw.Point(pe.x, top_y + 0.008, pe.z)).turn(yaw, about="up", around=pe)
    pins = [mw.box(0.005, 0.0015, 0.016, material=brass, name=f"plug_pin_{k + 1}").place(
        "back", at=mw.Point(pe.x + dx, top_y + 0.008, pe.z + 0.033)).turn(yaw, about="up", around=pe)
        for k, dx in enumerate((0.007, -0.007))]
    back_bits += [grommet, cord, plug, pins]

    # ---- cups ------------------------------------------------------------------------------
    coffee = mw.material("liquid", tint=pal.coffee, clarity=0.08, seed=seed)
    cups = cup_and_saucer("full", mw.Point(0.205, top_y, 0.105), porcelain, rng.jitter(-35.0, 10.0), coffee)
    cups += cup_and_saucer("empty", mw.Point(0.212, top_y, -0.055), porcelain, rng.jitter(40.0, 12.0))

    spare_profile = [(0.018, 0.0), (0.021, 0.003), (0.027, 0.014), (0.030, 0.028), (0.031, 0.042)]
    for i, (sx, sz) in enumerate(((0.07, -0.02), (-0.045, 0.03))):
        spare = mw.lathe(spare_profile, sides=32, smooth=True, wall=0.003, material=porcelain,
                         name=f"spare_cup_{i + 1}").smooth().turn(180, about="front").place(
            "bottom", at=mw.Point(top.x + sx, cup_tray.at("top").y, top.z + sz))
        cups.append(spare)
        sc = spare.at("center")
        ear = mw.tube(mw.arc(mw.Point(sc.x + 0.024, sc.y - 0.012, sc.z), mw.Point(sc.x + 0.044, sc.y - 0.002, sc.z),
                             mw.Point(sc.x + 0.028, sc.y + 0.012, sc.z)), 0.0036, sides=8, material=porcelain,
                      name=f"spare_handle_{i + 1}").smooth().turn(rng.jitter(-50.0 + 130.0 * i, 15.0), about="up", around=sc)
        cups.append(ear)
    sp = mw.Point(0.205, top_y + 0.0175, 0.105)
    spoon_path = mw.path(sp.move(left=0.048, front=0.035, down=0.004), sp.move(left=0.06, front=0.0, down=0.001),
                         sp.move(left=0.056, front=-0.04, up=0.003))
    spoon = mw.sweep(mw.rect(0.006, 0.0016, round=0.0007), spoon_path, material=chrome, name="spoon").smooth()

    return mw.asset(
        "espresso_machine",
        board, feet, body, cap, skirt, panels, screws, fascia, badge, tray, grille, tray_band,
        neck, head, filt, spout, handle, lever, lever_knob,
        mw.group("gauge", bezel, dial, ticks, needle, hub, glass),
        extras, cup_tray, rail, posts, back_bits, cups, spoon,
        palette=pal, style="realistic", budget=40000,
    )
