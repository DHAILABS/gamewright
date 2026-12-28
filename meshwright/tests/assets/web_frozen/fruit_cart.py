# Frozen copy of web/frontend/scripts/assets/fruit_cart.py at 86e9830 (the web session's carousel asset on v2026.12.06.10). Slice 23c tests build this copy; never update it to follow web/.
"""A market seller's hand cart loaded with fruit, in the hand-painted look. It has a striped awning, crates of apples and oranges, melons, pumpkins, a hanging scale and a chalk price board."""

import math

import meshwright as mw

# Layout: the cart's long axis runs left-right (X). The handles point to the asset's right (-X),
# so the front-left camera sees one long side with a wheel, and the loaded tail end (+X).

BED_LEN = 1.30
BED_W = 0.80
BED_Y = 0.72          # underside of the bed planks
BED_T = 0.05
BED_TOP = BED_Y + BED_T
AXLE_X = 0.08
WHEEL_Z = 0.49
POLE_TOP = 1.98
RIDGE_Y = 2.24


def _wheel(name: str, wood, wood_dark, iron) -> mw.Group:
    """A spoked wheel about the origin, its axle along front-back."""
    felloe = mw.sweep(mw.rect(0.075, 0.062), mw.ring(mw.ORIGIN, 0.398, about="front"),
                      material=wood, name=f"{name}_felloe")
    tyre = mw.sweep(mw.rect(0.022, 0.074), mw.ring(mw.ORIGIN, 0.445, about="front"),
                    material=iron, name=f"{name}_tyre")
    spoke = mw.lathe([(0.03, 0.0), (0.034, 0.05), (0.022, 0.12), (0.022, 0.31)], sides=6, material=wood,
                     name=f"{name}_spoke").place("bottom", at=mw.Point(0.0, 0.06, 0.0))
    spokes = spoke.around(10, about="front", name=f"{name}_spokes")
    hub = (mw.lathe([(0.062, 0.0), (0.092, 0.03), (0.092, 0.11), (0.062, 0.14)], sides=12,
                    material=wood_dark, name=f"{name}_hub")
           .turn(90, about="left").place("center", at=mw.ORIGIN))
    hub_band = (mw.cylinder(0.098, 0.036, sides=12, material=iron, name=f"{name}_hub_band")
                .turn(90, about="left").place("center", at=mw.ORIGIN))
    cap = (mw.cylinder(0.036, 0.19, sides=8, material=iron, name=f"{name}_cap")
           .turn(90, about="left").place("center", at=mw.ORIGIN))
    return mw.group(name, felloe, tyre, spokes, hub, hub_band, cap)


def _crate(name: str, w: float, h: float, d: float, wood, wood_dark) -> mw.Group:
    body = mw.box(w, h, d, wall=0.02, open="top", material=wood, name=f"{name}_body").place(
        "bottom", at=mw.ORIGIN)
    parts = [body]
    for i, y in ((1, h - 0.05),):
        for tag, z in (("f", d / 2), ("b", -d / 2)):
            parts.append(mw.box(w + 0.012, 0.045, 0.014, bevel=0.003, material=wood_dark,
                                name=f"{name}_slat_{tag}{i}").place("center", at=mw.Point(0, y + 0.02, z)))
    for i, (sx, sz) in enumerate(((1, 1), (1, -1), (-1, 1), (-1, -1))):
        parts.append(mw.box(0.045, h + 0.02, 0.045, bevel=0.005, material=wood_dark,
                            name=f"{name}_cleat_{i}").place(
            "bottom", at=mw.Point(sx * (w / 2 - 0.008), 0.0, sz * (d / 2 - 0.008))))
    return mw.group(name, *parts)


def _basket(name: str, r: float, h: float, wicker, wicker_dark) -> mw.Group:
    body = mw.lathe([(r * 0.72, 0.0), (r * 0.9, h * 0.45), (r, h)], sides=14, wall=0.018,
                    material=wicker, name=f"{name}_body").place("bottom", at=mw.ORIGIN)
    parts = [body]
    for i in range(3):
        lo = h * (0.3 + 0.22 * i)
        parts.append(
            mw.sweep(mw.rect(0.02, h * 0.12),
                              mw.ring(mw.Point(0, lo + h * 0.06, 0), r * (0.74 + 0.25 * (lo + h * 0.06) / h) + 0.004),
                              material=wicker_dark if i % 2 else wicker, name=f"{name}_weave_{i}").smooth()
        )
    rim = mw.tube(mw.ring(mw.Point(0, h, 0), r + 0.004), 0.02, sides=8, material=wicker_dark,
                  name=f"{name}_rim").smooth()
    parts.append(rim)
    return mw.group(name, *parts)


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette({
        "wood": "#a8713f", "wood_dark": "#6f4526", "plank": "#b98850", "paint_teal": "#2f8f8a",
        "iron": "#4a4f58", "brass": "#d9a441", "awning_cream": "#f2e3c0", "awning_red": "#b52f2a",
        "wicker": "#c99a55", "wicker_dark": "#9a6c34", "apple_red": "#c92f2a", "apple_green": "#8fb53a",
        "orange": "#f08a1d", "melon": "#3f7d3a", "melon_stripe": "#86b04a", "pumpkin": "#e0701c",
        "pumpkin_dark": "#c2561a", "banana": "#f2cd3a", "stem": "#5d4a26", "slate": "#39424a",
        "chalk": "#eee9da", "sack": "#c7ab7a", "rope": "#a98a55", "pile_shadow": "#7a2a1c", "grape": "#6a3a8c", "flame": "#ffc45a",
    })
    wood = mw.material("oak", tint=pal.wood, wear=0.3, grime=0.3, seed=seed)
    wood_dark = mw.material("oak", tint=pal.wood_dark, wear=0.25, grime=0.3, seed=seed + 1)
    plank = mw.material("pine", tint=pal.plank, wear=0.3, grime=0.25, seed=seed + 2)
    teal = mw.material("pine", coating="paint", coating_tint=pal.paint_teal, wear=0.35, grime=0.2, seed=seed + 3)
    iron = mw.material("cast_iron", coating="blacking", coating_tint=pal.iron, wear=0.4, grime=0.2, seed=seed + 4)
    brass = mw.material("brass", tint=pal.brass, wear=0.2, grime=0.1, seed=seed + 5)
    canvas_cream = mw.material("canvas", tint=pal.awning_cream, wear=0.1, grime=0.1, seed=seed + 6)
    canvas_red = mw.material("canvas", tint=pal.awning_red, wear=0.1, grime=0.1, seed=seed + 7)
    awning_mat = mw.layers(canvas_cream, [mw.layer(canvas_red, mask=mw.mask.stripes("v", width=0.14, gap=0.14))])
    wicker = mw.material("weathered_wood", tint=pal.wicker, wear=0.2, grime=0.3, seed=seed + 8)
    wicker_dark = mw.material("weathered_wood", tint=pal.wicker_dark, wear=0.2, grime=0.3, seed=seed + 9)

    def fruit_mat(c, s):
        return mw.material("wax", tint=c, seed=seed + s)

    # ---------------- chassis ----------------
    shafts = []
    for tag, z in (("front", 0.31), ("back", -0.31)):
        shaft = mw.box(1.72, 0.08, 0.075, bevel=0.01, material=wood, name=f"shaft_{tag}").place(
            "right", at=mw.Point(-1.07, BED_Y - 0.04, z))
        grip = (mw.lathe([(0.03, 0.0), (0.036, 0.05), (0.03, 0.2), (0.04, 0.26)], sides=10,
                         material=wood_dark, name=f"grip_{tag}").smooth()
                .turn(90, about="front").place("left", at=shaft.at("right").move(left=0.01)))
        block = mw.box(0.11, 0.2, 0.085, bevel=0.008, material=wood_dark, name=f"axle_block_{tag}").place(
            "top", at=mw.Point(AXLE_X, BED_Y - 0.08, z))
        leg = mw.box(0.075, BED_Y - 0.08, 0.075, taper=0.75, bevel=0.008, material=wood,
                     name=f"prop_leg_{tag}").turn(180, about="front").place(
            "top", at=mw.Point(-0.52, BED_Y - 0.08, z))
        ferrule = mw.box(0.03, 0.092, 0.087, bevel=0.004, material=iron, name=f"shaft_ferrule_{tag}").place(
            "center", at=shaft.at("right").move(left=0.03))
        foot = mw.box(0.085, 0.03, 0.085, bevel=0.005, material=iron, name=f"prop_foot_{tag}").place(
            "bottom", at=mw.Point(-0.52, 0.0, z))
        shafts += [shaft, grip, block, leg, ferrule, foot]
    leg_bar = mw.box(0.05, 0.05, 0.62, bevel=0.006, material=wood_dark, name="prop_leg_bar").place(
        "center", at=mw.Point(-0.52, 0.34, 0.0))
    axle = (mw.cylinder(0.034, 2 * WHEEL_Z + 0.02, sides=10, material=iron, name="axle")
            .turn(90, about="left").place("center", at=mw.Point(AXLE_X, 0.456, 0.0)))
    chassis = mw.group("chassis", *shafts, leg_bar, axle)

    wheels = []
    for tag, z in (("front", WHEEL_Z), ("back", -WHEEL_Z)):
        w = _wheel(f"wheel_{tag}", wood, wood_dark, iron).move(left=AXLE_X, up=0.456, front=z)
        wheels.append(w.spin(at=mw.Point(AXLE_X, 0.456, z), about="front"))

    # ---------------- bed and side boards ----------------
    bed_parts = []
    n_pl = 5
    pw = BED_W / n_pl
    for i in range(n_pl):
        bed_parts.append(mw.box(BED_LEN + rng.jitter(0.0, 0.012), BED_T, pw - 0.006, bevel=0.006, material=plank,
                                name=f"bed_plank_{i}").place(
            "bottom", at=mw.Point(0.0, BED_Y, -BED_W / 2 + pw * (i + 0.5))))
    side_h = 0.15
    for tag, z in (("front", BED_W / 2 - 0.02), ("back", -BED_W / 2 + 0.02)):
        bed_parts.append(mw.box(BED_LEN - 0.02, side_h, 0.04, bevel=0.008, material=teal,
                                name=f"side_board_{tag}").place("bottom", at=mw.Point(0, BED_TOP, z)))
    for tag, x in (("tail", BED_LEN / 2 - 0.03), ("head", -BED_LEN / 2 + 0.03)):
        bed_parts.append(mw.box(0.04, side_h, BED_W - 0.08, bevel=0.008, material=teal,
                                name=f"end_board_{tag}").place("bottom", at=mw.Point(x, BED_TOP, 0)))
    for i, (sx, sz) in enumerate(((1, 1), (1, -1), (-1, 1), (-1, -1))):
        strap = mw.box(0.16, 0.05, 0.01, bevel=0.002, material=iron, name=f"corner_strap_{i}").place(
            "back" if sz > 0 else "front",
            at=mw.Point(sx * (BED_LEN / 2 - 0.16), BED_TOP + side_h / 2, sz * (BED_W / 2)))
        studs = [mw.box(0.022, 0.022, 0.008, bevel=0.003, material=iron, name=f"strap_stud_{i}{k}").place(
            "back" if sz > 0 else "front", at=strap.at("front" if sz > 0 else "back").move(left=dx))
            for k, dx in enumerate((-0.05, 0.05))]
        bed_parts += [strap, *studs]
    bed = mw.group("bed", *bed_parts)

    # ---------------- awning frame ----------------
    px, pz = BED_LEN / 2 - 0.035, BED_W / 2 - 0.03
    frame = []
    for i, (sx, sz) in enumerate(((1, 1), (1, -1), (-1, 1), (-1, -1))):
        frame.append(mw.box(0.065, POLE_TOP - BED_TOP, 0.065, bevel=0.008, material=wood,
                            name=f"pole_{i}").place("bottom", at=mw.Point(sx * px, BED_TOP, sz * pz)))
    rails = []
    for tag, z in (("front", pz), ("back", -pz)):
        rails.append(mw.box(BED_LEN + 0.30, 0.055, 0.055, bevel=0.008, material=wood_dark,
                            name=f"eave_rail_{tag}").place("bottom", at=mw.Point(0, POLE_TOP, z)))
    for tag, x in (("tail", px), ("head", -px)):
        frame.append(mw.box(0.055, 0.055, BED_W, bevel=0.008, material=wood_dark,
                            name=f"end_rail_{tag}").place("top", at=mw.Point(x, POLE_TOP, 0)))
        frame.append(mw.box(0.055, RIDGE_Y - POLE_TOP, 0.055, bevel=0.006, material=wood,
                            name=f"king_post_{tag}").place("bottom", at=mw.Point(x, POLE_TOP, 0)))
    ridge = mw.box(BED_LEN + 0.30, 0.055, 0.055, bevel=0.008, material=wood_dark, name="ridge_pole").place(
        "bottom", at=mw.Point(0, RIDGE_Y, 0))
    for i, (sx, sz) in enumerate(((1, 1), (1, -1), (-1, 1), (-1, -1))):
        frame.append(mw.rod(mw.Point(sx * (px - 0.01), POLE_TOP - 0.3, sz * pz), mw.Point(sx * (px - 0.3), POLE_TOP + 0.005, sz * pz),
                            0.02, sides=4, material=wood_dark, name=f"knee_brace_{i}"))
    rafters = []
    for i, x in enumerate((-0.76, 0.76)):
        for tag, sz in (("f", 1), ("b", -1)):
            rafters.append(mw.rod(mw.Point(x, RIDGE_Y + 0.03, sz * 0.02), mw.Point(x, POLE_TOP + 0.03, sz * (pz + 0.02)),
                                  0.022, sides=4, material=wood, name=f"rafter_{tag}{i}"))
    frame_g = mw.group("awning_frame", *frame, *rails, ridge, *rafters)

    cloth = (
        mw.cloth(width=BED_LEN + 0.36, height=1.36, thickness=0.008, density=0.075, material=awning_mat,
                 seed=seed, name="awning")
        .cut_edge("bottom", shape="scallop", count=9, depth=0.05)
        .cut_edge("top", shape="scallop", count=9, depth=0.05)
        .turn(90, about="right")
        .place("center", at=mw.Point(0, RIDGE_Y + 0.07, 0))
    )
    for u in (0.03, 0.26, 0.5, 0.74, 0.97):
        cloth = cloth.pin((u, 0.5))
    awning = cloth.drape_over(ridge, *rails, *rafters).settle(gravity=1.0, stiffness="canvas")

    # ---------------- goods on the bed ----------------
    apple_prof = [(0.016, 0.0), (0.042, 0.014), (0.052, 0.046), (0.044, 0.078), (0.02, 0.09)]
    apple_r = mw.lathe(apple_prof, sides=8, smooth=True, material=fruit_mat(pal.apple_red, 20), name="apple_red").smooth(60)
    apple_g = mw.lathe(apple_prof, sides=8, smooth=True, material=fruit_mat(pal.apple_green, 21), name="apple_green").smooth(60)
    orange_prof = [(0.014, 0.0), (0.04, 0.014), (0.052, 0.05), (0.04, 0.086), (0.014, 0.1)]
    orange = mw.lathe(orange_prof, sides=8, smooth=True, material=fruit_mat(pal.orange, 22), name="orange").smooth(60)
    lemon_prof = [(0.008, 0.0), (0.03, 0.018), (0.04, 0.05), (0.03, 0.082), (0.008, 0.1)]
    lemon = mw.lathe(lemon_prof, sides=8, smooth=True, material=fruit_mat(pal.banana, 23), name="lemon").smooth(60)

    # Fruit is piled with two scatters: one over a block that fills the container, one over a
    # smaller, higher block in the middle. The blocks are painted as the shadow between the fruit.
    def pile(name, w, d, top, fruits, sd, shadow, round_=False):
        if round_:
            lower = mw.cylinder(w / 2, top, sides=12, color=shadow, name=f"{name}_fill")
            upper = mw.cylinder(w / 4, 0.075, sides=8, color=shadow, name=f"{name}_heap")
        else:
            lower = mw.box(w, top, d, color=shadow, name=f"{name}_fill")
            upper = mw.box(w * 0.6, 0.075, d * 0.45, color=shadow, name=f"{name}_heap")
        lower = lower.place("bottom", at=mw.Point(0, 0.018, 0))
        upper = upper.place("bottom", at=lower.at("top"))
        l1 = mw.scatter(fruits, over=lower, facing="up", spacing=-0.02, scale=(0.95, 1.05), avoid=upper,
                        align=0.4, tilt=25, sink=0.3, name=f"{name}_layer1", seed=seed + sd)
        l2 = mw.scatter(fruits, over=upper, facing="up", spacing=-0.02, scale=(0.95, 1.05),
                        align=0.4, tilt=25, sink=0.3, name=f"{name}_layer2", seed=seed + sd + 50)
        return [lower, upper, l1, l2]

    def crate_of(name, x, z, yaw, fruits, sd, shadow):
        w, h, d = 0.44, 0.21, 0.31
        crate = _crate(name, w, h, d, plank, wood_dark)
        return mw.group(f"{name}_set", crate, *pile(name, w - 0.05, d - 0.05, h - 0.045, fruits, sd, shadow)).turn(
            yaw, about="up").move(left=x, up=BED_TOP, front=z)

    crate_a = crate_of("crate_apples", 0.33, 0.165, rng.jitter(4.0, 3.0), [apple_r, apple_r, apple_g], 30, pal.pile_shadow)
    crate_o = crate_of("crate_oranges", -0.14, 0.17, rng.jitter(-3.0, 3.0), [orange], 31, pal.pumpkin_dark)
    basket = _basket("basket", 0.165, 0.2, wicker, wicker_dark)
    basket_set = mw.group("basket_set", basket, *pile("basket", 0.27, 0.27, 0.15, [lemon, lemon, apple_g], 32,
                                                      pal.wicker_dark, round_=True)).move(
        left=-0.43, up=BED_TOP, front=0.15)

    riser = mw.box(1.14, 0.12, 0.3, bevel=0.008, material=plank, name="riser").place(
        "bottom", at=mw.Point(0.0, BED_TOP, -0.185))
    ry = BED_TOP + 0.12

    def pumpkin(name, r, x, z, yaw):
        h = r * 1.35
        body = mw.lathe([(r * 0.3, 0.0), (r * 0.85, h * 0.16), (r, h * 0.5), (r * 0.85, h * 0.86), (r * 0.25, h)],
                        sides=12, smooth=True, color=[pal.pumpkin, pal.pumpkin_dark] * 6,
                        name=f"{name}_body").place("bottom", at=mw.ORIGIN)
        stem = mw.lathe([(0.03, 0.0), (0.018, 0.03), (0.022, 0.07)], sides=6, material=mw.material("bark", tint=pal.stem, seed=seed),
                        name=f"{name}_stem").place("bottom", at=body.at("top").move(down=0.012))
        return mw.group(name, body, stem).turn(yaw, about="up").move(left=x, up=ry, front=z)

    def melon(name, r, length, x, z, yaw):
        body = mw.lathe([(r * 0.2, 0.0), (r * 0.8, length * 0.14), (r, length * 0.5), (r * 0.8, length * 0.86), (r * 0.2, length)],
                        sides=12, smooth=True, color=[pal.melon, pal.melon_stripe, pal.melon] * 4,
                        name=name).smooth(60)
        return body.turn(90, about="front").turn(yaw, about="up").place("bottom", at=mw.Point(x, ry, z))

    back_row = mw.group(
        "back_row", riser,
        pumpkin("pumpkin_big", 0.15, 0.39, -0.185, 20),
        pumpkin("pumpkin_small", 0.11, 0.10, -0.16, 75),
        melon("melon_a", 0.115, 0.3, -0.24, -0.18, 8),
        melon("melon_b", 0.10, 0.25, -0.47, -0.2, 80),
    )
    goods = mw.group("goods", crate_a, crate_o, basket_set, back_row)

    # ---------------- hanging things on the tail end rail ----------------
    rail_y = POLE_TOP - 0.055
    sz = -0.12
    s_hook = mw.rod(mw.Point(px, rail_y + 0.01, sz), mw.Point(px, rail_y - 0.14, sz), 0.009, sides=6, material=iron, name="scale_hook")
    s_body = (mw.cylinder(0.085, 0.06, sides=12, material=brass, name="scale_body").turn(90, about="front")
              .place("top", at=mw.Point(px, rail_y - 0.13, sz)))
    s_face = (mw.cylinder(0.066, 0.012, sides=12, color=pal.chalk, name="scale_face").turn(90, about="front")
              .place("right", at=s_body.at("left").move(right=0.004)))
    s_needle = mw.box(0.008, 0.055, 0.014, color=pal.iron, name="scale_needle").turn(25, about="left").place(
        "right", at=s_face.at("left").move(right=0.002))
    s_stem = mw.rod(s_body.at("bottom").move(up=0.01), s_body.at("bottom").move(down=0.09), 0.009, sides=6, material=iron, name="scale_stem")
    top_pt = s_body.at("bottom").move(down=0.085)
    pan_y = top_pt.y - 0.26
    pan = mw.lathe([(0.05, 0.0), (0.13, 0.025), (0.15, 0.05)], sides=12, wall=0.012, material=brass, name="scale_pan").place(
        "bottom", at=mw.Point(px, pan_y, sz))
    chains = [mw.rod(top_pt, mw.Point(px + 0.135 * math.cos(math.radians(a)), pan_y + 0.045, sz + 0.135 * math.sin(math.radians(a))),
                     0.006, sides=4, material=iron, name=f"scale_chain_{i}") for i, a in enumerate((30, 150, 270))]
    grng = mw.Random(seed + 77)
    # The big middle sphere fills the hollow that the blend would otherwise leave between the grapes.
    berries = [mw.sphere(0.026).move(up=0.026), mw.sphere(0.04).move(up=0.048)]
    for ring_r, ring_y, ring_n in ((0.048, 0.026, 7), (0.03, 0.06, 4), (0.0, 0.09, 1)):
        for k in range(ring_n):
            a = math.radians(360.0 * k / ring_n + grng.uniform(-8, 8))
            berries.append(mw.sphere(0.026).move(left=ring_r * math.cos(a), up=ring_y, front=ring_r * math.sin(a)))
    pan_apple = mw.blob(*berries, blend=0.004, detail=0.006, budget=700, material=fruit_mat(pal.grape, 25),
                        name="grapes").place("bottom", at=pan.at("bottom").move(up=0.012))
    scale = mw.group("scale", s_hook, s_body, s_face, s_needle, s_stem, pan, *chains, pan_apple)

    bx, bz = -0.36, pz
    b_hook = mw.rod(mw.Point(bx, POLE_TOP + 0.01, bz), mw.Point(bx, POLE_TOP - 0.1, bz), 0.009, sides=6, material=iron, name="banana_hook")
    b_stem = mw.cylinder(0.022, 0.06, sides=6, material=mw.material("bark", tint=pal.stem, seed=seed + 1), name="banana_stem").place(
        "top", at=mw.Point(bx, POLE_TOP - 0.085, bz))
    b0 = b_stem.at("bottom")
    banana = mw.tube(mw.arc(mw.Point(0.012, 0.02, 0), mw.Point(0.085, -0.09, 0), mw.Point(0.05, -0.23, 0)), 0.026,
                     end_radius=0.012, sides=6, material=fruit_mat(pal.banana, 24), name="banana").smooth(60)
    bananas = banana.around(6, about="up", start=10, name="bananas").move(left=b0.x, up=b0.y, front=b0.z)
    banana_bunch = mw.group("banana_bunch", b_hook, b_stem, bananas)

    # ---------------- chalk price board on the front tail pole ----------------
    bc = mw.Point(px + 0.12, 1.22, pz + 0.0325)
    slate = mw.box(0.30, 0.22, 0.02, material=mw.material("slate", tint=pal.slate, seed=seed), name="board_slate").place("back", at=bc)
    frame_parts = [
        mw.box(0.34, 0.035, 0.032, bevel=0.005, material=wood_dark, name="board_frame_top").place("back", at=bc.move(up=0.1275)),
        mw.box(0.34, 0.035, 0.032, bevel=0.005, material=wood_dark, name="board_frame_bottom").place("back", at=bc.move(down=0.1275)),
        mw.box(0.035, 0.22, 0.032, bevel=0.005, material=wood_dark, name="board_frame_left").place("back", at=bc.move(left=0.1525)),
        mw.box(0.035, 0.22, 0.032, bevel=0.005, material=wood_dark, name="board_frame_right").place("back", at=bc.move(right=0.1525)),
    ]
    f0 = slate.at("front")
    strokes = [  # (x, y, w, h, tilt): a round fruit, a dash and the price "3"
        (0.085, 0.045, 0.05, 0.012, 0), (0.085, -0.005, 0.05, 0.012, 0), (0.115, 0.02, 0.012, 0.05, 0), (0.055, 0.02, 0.012, 0.05, 0),
        (0.0, 0.02, 0.04, 0.012, 0),
        (-0.085, 0.055, 0.05, 0.012, 0), (-0.085, 0.015, 0.04, 0.012, 0), (-0.085, -0.025, 0.05, 0.012, 0), (-0.113, 0.015, 0.012, 0.09, 0),
        (0.0, -0.07, 0.2, 0.01, -3),
    ]
    chalk = [mw.box(w, h, 0.004, color=pal.chalk, name=f"chalk_{i}").turn(t, about="front").place(
        "back", at=f0.move(right=x, up=y, back=0.001)) for i, (x, y, w, h, t) in enumerate(strokes)]
    price_board = mw.group("price_board", slate, *frame_parts, mw.merge("chalk_marks", *chalk))

    # ---------------- lantern on the front head pole ----------------
    lx, ly, lz = -px - 0.2, 1.62, pz
    l_arm = mw.box(0.26, 0.03, 0.03, bevel=0.004, material=iron, name="lantern_arm").place(
        "left", at=mw.Point(-px - 0.03, ly, lz))
    l_stay = mw.rod(mw.Point(-px - 0.03, ly - 0.14, lz), mw.Point(lx + 0.02, ly - 0.01, lz), 0.011, sides=4, material=iron, name="lantern_stay")
    l_ring = mw.tube(mw.ring(mw.Point(lx, ly - 0.04, lz), 0.03, about="front"), 0.008, sides=6, material=iron, name="lantern_ring")
    l_cap = mw.lathe([(0.075, 0.0), (0.06, 0.02), (0.02, 0.06), (0.02, 0.075)], sides=8, material=iron, name="lantern_cap").place(
        "top", at=mw.Point(lx, ly - 0.062, lz))
    l_glass = mw.lathe([(0.045, 0.0), (0.058, 0.07), (0.045, 0.14)], sides=8, color=pal.flame, name="lantern_glass").place(
        "top", at=l_cap.at("bottom")).glow(pal.flame, strength=2.5)
    l_base = mw.lathe([(0.05, 0.0), (0.068, 0.012), (0.068, 0.03), (0.05, 0.04)], sides=8, material=iron, name="lantern_base").place(
        "top", at=l_glass.at("bottom"))
    l_bars = mw.box(0.012, 0.15, 0.012, material=iron, name="lantern_bar").place(
        "center", at=l_glass.at("center").move(front=0.06)).around(4, about="up", at=l_glass.at("center"), start=45, name="lantern_bars")
    lantern = mw.group("lantern", l_arm, l_stay, l_ring, l_cap, l_glass, l_base, l_bars)

    # ---------------- sack leaning on the front wheel ----------------
    sack_mat = mw.material("burlap", tint=pal.sack, wear=0.2, grime=0.25, seed=seed + 12)
    sack = mw.lathe([(0.12, 0.0), (0.19, 0.06), (0.2, 0.22), (0.16, 0.4), (0.07, 0.47), (0.06, 0.5), (0.1, 0.56)],
                    sides=12, smooth=True, material=sack_mat, name="sack").smooth(60)
    sack_tie = mw.tube(mw.ring(mw.Point(0, 0.49, 0), 0.066), 0.012, sides=6, material=mw.material("burlap", tint=pal.rope, seed=seed),
                       name="sack_tie")
    sack_g = (mw.group("sack_group", sack.place("bottom", at=mw.ORIGIN), sack_tie).scale(0.88).turn(-9, about="left")
              .place("bottom", at=mw.Point(0.5, 0.0, WHEEL_Z + 0.037 + 0.165)))

    return mw.asset(
        "fruit_cart", chassis, *wheels, bed, frame_g, awning, goods, scale, banana_bunch, price_board, lantern, sack_g,
        palette=pal, style="painted", detail="medium",
        painted=mw.painted(light="up left front", warmth=0.6, edges=0.6, strokes=0.5),
        textures=1024, budget=40000,
    )
