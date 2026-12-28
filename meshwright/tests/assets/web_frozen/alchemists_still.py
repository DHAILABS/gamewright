# Frozen copy of web/frontend/scripts/assets/alchemists_still.py at 86e9830 (a carousel asset built on v2026.12.06.10).
# Slice 32b's tests build this copy; never update it to follow web/.
"""A small distilling set on a worn oak board. A flask of green liquid stands over a spirit burner, and a copper coil runs down to a receiving bottle. Round it are potion bottles, a mortar, an open book and a candle."""

import math

import meshwright as mw


def _ball_profile(radius: float, neck_r: float, steps: int = 12) -> list[tuple[float, float]]:
    """Profile of a ball from its lowest point up to where it narrows to `neck_r`."""
    end = math.pi - math.asin(neck_r / radius)
    pts = []
    for i in range(steps + 1):
        a = end * i / steps
        pts.append((max(radius * math.sin(a), 0.0), radius * (1.0 - math.cos(a))))
    return pts


def _flame(name: str, height: float, at: mw.Point, colour, strength: float = 3.0):
    """A glowing teardrop flame."""
    w = height * 0.26
    outer = (
        mw.lathe(
            [(0.0, 0.0), (w * 0.75, height * 0.12), (w, height * 0.30), (w * 0.72, height * 0.55),
             (w * 0.30, height * 0.82), (0.0, height)],
            sides=12, color=colour, name=name,
        )
        .smooth()
        .glow(colour, strength=strength)
        .place("bottom", at=at)
    )
    return outer


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "bench_oak": "#8a643c",
            "bench_dark": "#6e4d2c",
            "glass_tint": "#dcefe6",
            "elixir_green": "#22b04a",
            "distillate_violet": "#8a2be0",
            "tonic_blue": "#1c6fe0",
            "syrup_amber": "#e88a12",
            "tincture_red": "#d21f2c",
            "sulphur": "#e6c416",
            "cork_tan": "#b98d5c",
            "parchment": "#e2d6b8",
            "ink": "#3a2c22",
            "leather_red": "#7a2a22",
            "wax_cream": "#e6dcc0",
            "porcelain": "#e4e0d6",
            "flame_orange": "#ff9a2e",
            "flame_yellow": "#ffc247",
            "ink_glass": "#2c3a4a",
            "quill_white": "#e8e4da",
            "leather_green": "#2f5a3c",
            "leather_blue": "#2a3f6a",
            "wick_dark": "#3a3432",
            "iron_black": "#34363a",
            "philtre_magenta": "#e0218a",
            "brine_teal": "#10b8a8",
            "lemon_oil": "#f2d21a",
            "acid_lime": "#8fdc1a",
            "rack_pine": "#a07a4a",
        }
    )

    batten_mat = mw.material("oak", tint=pal.bench_dark, wear=0.5, grime=0.5, seed=seed + 7)
    glass = mw.material("glass", tint=pal.glass_tint, clarity=0.92, seed=seed)
    frosted = mw.material("frosted_glass", tint=pal.syrup_amber, clarity=0.8, seed=seed)
    brass = mw.material("brass", wear=0.35, grime=0.2, seed=seed)
    copper = mw.material("copper", wear=0.25, grime=0.15, seed=seed)
    iron = mw.material("cast_iron", coating="blacking", coating_tint=pal.iron_black, wear=0.35, grime=0.2, seed=seed)
    cork = mw.material("cork", tint=pal.cork_tan, seed=seed)
    paper = mw.material("paper", tint=pal.parchment, grime=0.15, seed=seed)
    leather = mw.material("leather_smooth", tint=pal.leather_red, wear=0.3, grime=0.2, seed=seed)
    wax = mw.material("wax", tint=pal.wax_cream, seed=seed)
    porcelain = mw.material("porcelain", tint=pal.porcelain, grime=0.1, seed=seed)
    wick_mat = mw.material("linen", tint=pal.wick_dark, seed=seed)

    def liquid(colour, clarity=0.7):
        return mw.material("liquid", tint=colour, clarity=clarity, seed=seed)

    # ------------------------------------------------------------------ bench board
    board_w, board_t, board_d = 0.72, 0.028, 0.40
    batten_h = 0.022
    plank_d = board_d / 3
    T = batten_h + board_t  # top of the board

    def on_bench(x, z, up=0.0):
        return mw.Point(x, T + up, z)

    line_z = -0.05  # the flask, the coil and the receiver stand on one line

    # ------------------------------------------------------------------ flask on a tripod over a burner
    fx = -0.19
    ring_y = 0.160
    ball_r, neck_r = 0.066, 0.016
    ring_r = 0.054
    ball = _ball_profile(ball_r, neck_r)
    ball_top = ball[-1][1]
    flask_profile = ball + [
        (neck_r, ball_top + 0.012),
        (neck_r, ball_top + 0.062),
        (neck_r + 0.004, ball_top + 0.068),
        (neck_r + 0.0035, ball_top + 0.072),
    ]
    # The ball rests in the ring: at the ring's height the ball is as wide as the ring's inside.
    seat_r = ring_r - 0.003
    flask_bottom = ring_y + math.sqrt(ball_r**2 - seat_r**2) - ball_r
    flask = (
        mw.lathe(flask_profile, sides=28, wall=0.003, material=glass, name="flask")
        .smooth()
        .place("bottom", at=on_bench(fx, line_z, flask_bottom))
    )
    elixir = flask.fill(height=0.068, material=liquid(pal.elixir_green, 0.72), meniscus=True, name="elixir")
    flask_top = flask.at("top")
    flask_cork = (
        mw.lathe([(0.0115, 0.0), (0.0145, 0.022), (0.016, 0.034), (0.015, 0.037)], sides=16, material=cork,
                 name="flask_cork")
        .smooth()
        .place("top", at=flask_top.move(up=0.014))
    )

    ring = mw.tube(mw.ring(on_bench(fx, line_z, ring_y), ring_r), 0.004, material=iron, name="tripod_ring").smooth()
    legs = []
    for i in range(3):
        a = math.radians(90 + 120 * i)
        top = on_bench(fx + ring_r * math.cos(a), line_z + ring_r * math.sin(a), ring_y)
        foot = on_bench(fx + 0.092 * math.cos(a), line_z + 0.092 * math.sin(a), 0.0)
        legs.append(mw.rod(foot, top, 0.0035, sides=8, material=iron, name=f"tripod_leg_{i + 1}").smooth())
        legs.append(
            mw.cylinder(0.008, 0.004, sides=10, material=iron, name=f"tripod_foot_{i + 1}").place("bottom", at=foot)
        )
    tripod = mw.group("tripod", ring, legs)

    burner_body = (
        mw.lathe(
            [(0.030, 0.0), (0.036, 0.004), (0.038, 0.016), (0.034, 0.030), (0.020, 0.040), (0.012, 0.044),
             (0.012, 0.052), (0.014, 0.054), (0.014, 0.058), (0.007, 0.060), (0.007, 0.066)],
            sides=24, material=brass, name="burner",
        )
        .smooth()
        .place("bottom", at=on_bench(fx, line_z))
    )
    burner_wick = mw.cylinder(0.0035, 0.008, sides=8, material=wick_mat, name="burner_wick").place(
        "bottom", at=burner_body.at("top").move(down=0.002)
    )
    burner_flame = _flame("burner_flame", 0.046, burner_wick.at("top").move(down=0.003), pal.flame_orange, 3.0)
    burner = mw.group("spirit_burner", burner_body, burner_wick, burner_flame)

    # ------------------------------------------------------------------ glass arm, copper coil, receiver
    cx, coil_r = -0.01, 0.030
    coil_top, coil_bottom, turns = 0.300, 0.140, 6
    rx = 0.085  # receiver

    joint = on_bench(cx - 0.085, line_z + coil_r * 0.6, coil_top + 0.028)
    arm_path = mw.path(
        flask_top.move(down=0.02),
        flask_top.move(up=0.035),
        flask_top.move(up=0.062, left=0.022, front=0.004),
        flask_top.move(up=0.058, left=0.05, front=0.010),
        joint,
    )
    glass_arm = mw.tube(arm_path, 0.0055, sides=10, material=glass, name="glass_arm").smooth()

    coil_pts = [joint]
    steps = turns * 16
    for i in range(steps + 1):
        a = math.radians(90.0 - 360.0 * turns * i / steps)
        y = coil_top + (coil_bottom - coil_top) * i / steps
        coil_pts.append(on_bench(cx + coil_r * math.cos(a), line_z + coil_r * math.sin(a), y))
    coil_pts += [
        on_bench(cx + 0.055, line_z + coil_r * 0.55, coil_bottom - 0.008),
        on_bench(rx - 0.008, line_z + 0.004, coil_bottom - 0.016),
        on_bench(rx, line_z, coil_bottom - 0.034),
        on_bench(rx, line_z, 0.085),
    ]
    coil = mw.tube(mw.path(*coil_pts), 0.004, sides=8, material=copper, name="copper_coil").smooth()
    d = arm_path.direction(1.0)
    union = mw.rod(
        joint.move(left=-d[0] * 0.012, up=-d[1] * 0.012, front=-d[2] * 0.012),
        joint.move(left=d[0] * 0.012, up=d[1] * 0.012, front=d[2] * 0.012),
        0.0075, sides=10, material=brass, name="union",
    ).smooth()

    receiver = (
        mw.lathe(
            [(0.026, 0.0), (0.032, 0.006), (0.034, 0.030), (0.032, 0.056), (0.022, 0.072), (0.013, 0.082),
             (0.013, 0.104), (0.017, 0.109), (0.0165, 0.113)],
            sides=24, wall=0.003, material=glass, name="receiver",
        )
        .smooth()
        .place("bottom", at=on_bench(rx, line_z))
    )
    distillate = receiver.fill(height=0.026, material=liquid(pal.distillate_violet, 0.7), meniscus=True,
                               name="distillate")

    # Retort stand behind the coil, with an arm that grips the coil's top turn.
    sz = line_z - 0.105
    stand_base = mw.box(0.13, 0.012, 0.085, material=iron, bevel=0.003, name="stand_base").place(
        "bottom", at=on_bench(cx, sz)
    )
    stand_rod = mw.cylinder(0.005, 0.40, sides=10, material=iron, name="stand_rod").smooth().place(
        "bottom", at=stand_base.at("top").move(back=0.02)
    )
    rod_xz = stand_rod.at("center")
    grip_y = coil_top + (coil_bottom - coil_top) * (0.5 / turns)  # half a turn down: the back of the coil
    grip = on_bench(cx, line_z - coil_r, grip_y)
    clamp_boss = mw.box(0.022, 0.02, 0.022, material=brass, bevel=0.003, name="clamp_boss").place(
        "center", at=mw.Point(rod_xz.x, grip.y, rod_xz.z)
    )
    clamp_arm = mw.rod(mw.Point(rod_xz.x, grip.y, rod_xz.z), grip.move(back=0.008), 0.0035, sides=8, material=iron,
                       name="clamp_arm").smooth()
    clamp_jaw = mw.box(0.018, 0.016, 0.014, material=brass, bevel=0.002, name="clamp_jaw").place("center", at=grip)
    clamp_screw = mw.rod(clamp_boss.at("left"), clamp_boss.at("left").move(left=0.014), 0.003, sides=6,
                         material=iron, name="clamp_screw")
    stand = mw.group("retort_stand", stand_base, stand_rod, clamp_boss, clamp_arm, clamp_jaw, clamp_screw)

    still = mw.group("still", flask, elixir, flask_cork, tripod, burner, glass_arm, union, coil, receiver,
                     distillate, stand)

    # ------------------------------------------------------------------ bottles and jars
    # Tall eight-sided bottle of frosted glass.
    tall = mw.lathe(
        [(0.028, 0.0), (0.030, 0.006), (0.030, 0.120), (0.022, 0.140), (0.012, 0.150), (0.012, 0.172),
         (0.016, 0.176), (0.016, 0.181)],
        sides=8, wall=0.0035, material=glass, name="tall_bottle",
    ).place("bottom", at=on_bench(-0.300, -0.005))
    tall_liquid = tall.fill(height=0.095, material=liquid(pal.tonic_blue, 0.6), name="tonic")
    tall_cork = (
        mw.lathe([(0.0075, 0.0), (0.0095, 0.02), (0.012, 0.034), (0.011, 0.038)], sides=14, material=cork,
                 name="tall_cork").smooth().place("top", at=tall.at("top").move(up=0.016))
    )

    # Squat jar with a paper label and a wide cork.
    jar = (
        mw.lathe(
            [(0.036, 0.0), (0.041, 0.006), (0.042, 0.070), (0.036, 0.082), (0.030, 0.086), (0.030, 0.096),
             (0.033, 0.099), (0.033, 0.103)],
            sides=24, wall=0.0035, material=frosted, name="jar",
        )
        .smooth()
        .place("bottom", at=on_bench(0.305, -0.02))
    )
    jar_liquid = jar.fill(height=0.066, material=liquid(pal.syrup_amber, 0.25), name="syrup")
    jar_label = jar.band(0.014, 0.044, thickness=0.0012, material=paper, name="jar_label").smooth()
    jar_cork = (
        mw.lathe([(0.0255, 0.0), (0.027, 0.012), (0.031, 0.022), (0.030, 0.026)], sides=18, material=cork,
                 name="jar_cork").smooth().place("top", at=jar.at("top").move(up=0.012))
    )

    # Small round vial.
    vial = (
        mw.lathe(
            _ball_profile(0.024, 0.009, 8)[2:] + [(0.009, 0.060), (0.012, 0.064), (0.012, 0.067)],
            sides=20, wall=0.0025, material=glass, name="vial",
        )
        .smooth()
        .place("bottom", at=on_bench(0.19, 0.005))
    )
    vial_liquid = vial.fill(height=0.03, material=liquid(pal.tincture_red, 0.62), name="tincture")
    vial_cork = (
        mw.lathe([(0.0058, 0.0), (0.0075, 0.014), (0.009, 0.022), (0.008, 0.025)], sides=12, material=cork,
                 name="vial_cork").smooth().place("top", at=vial.at("top").move(up=0.011))
    )
    bottles = mw.group("bottles", tall, tall_liquid, tall_cork, jar, jar_liquid, jar_label, jar_cork, vial,
                       vial_liquid, vial_cork)

    # ------------------------------------------------------------------ bottle rack at the back
    pine = mw.material("pine", tint=pal.rack_pine, wear=0.4, grime=0.3, seed=seed + 3)
    rk_x0, rk_x1, rk_z, rk_d = 0.088, 0.315, -0.162, 0.066
    rk_mid = (rk_x0 + rk_x1) / 2
    rk_in = rk_x1 - rk_x0 - 0.024
    shelf_y = 0.150
    uprights = [
        mw.box(0.012, 0.236, rk_d, material=pine, bevel=0.002, name=f"rack_side_{n}").place(
            "bottom", at=on_bench(x, rk_z))
        for n, x in (("right", rk_x0 + 0.006), ("left", rk_x1 - 0.006))
    ]
    low_shelf = mw.box(rk_in, 0.010, rk_d - 0.004, material=pine, bevel=0.0015, name="rack_floor").place(
        "bottom", at=on_bench(rk_mid, rk_z))
    high_shelf = mw.box(rk_in, 0.010, rk_d - 0.004, material=pine, bevel=0.0015, name="rack_shelf").place(
        "bottom", at=on_bench(rk_mid, rk_z, shelf_y))
    rails = [
        mw.box(rk_in, 0.018, 0.008, material=pine, bevel=0.0015, name=f"rack_rail_{n}").place(
            "bottom_back", at=on_bench(rk_mid, rk_z - rk_d / 2 + 0.002, y))
        for n, y in (("low", 0.075), ("high", 0.212))
    ]
    pegs = [
        mw.cylinder(0.003, 0.003, sides=8, material=brass, name=f"rack_peg_{i + 1}")
        .turn(90, about="front")
        .place("center", at=on_bench(x, rk_z + dz, y + 0.005))
        for i, (x, y, dz) in enumerate(
            (x, y, dz) for x in (rk_x0 - 0.0005, rk_x1 + 0.0005) for y in (0.0, shelf_y) for dz in (-0.018, 0.018)
        )
    ]

    def bottle(name, x, base_y, profile, sides, colour, fill_h, clarity=0.6, body=glass):
        shell = mw.lathe(profile, sides=sides, wall=0.003, material=body, name=name)
        if sides > 8:
            shell = shell.smooth()
        shell = shell.place("bottom", at=on_bench(x, rk_z + 0.002, base_y))
        drink = shell.fill(height=fill_h, material=liquid(colour, clarity), name=name + "_liquid")
        r = profile[-1][0] - 0.0035
        stopper = (
            mw.lathe([(r - 0.002, 0.0), (r, 0.012), (r + 0.0028, 0.022), (r + 0.0018, 0.025)], sides=12,
                     material=cork, name=name + "_cork")
            .smooth()
            .place("top", at=shell.at("top").move(up=0.011))
        )
        return [shell, drink, stopper]

    low_y, high_y = 0.010, shelf_y + 0.010
    shelf_bottles = [
        bottle("philtre", rk_x0 + 0.050, low_y,
               [(0.024, 0.0), (0.029, 0.006), (0.030, 0.050), (0.026, 0.070), (0.014, 0.084), (0.011, 0.088),
                (0.011, 0.106), (0.014, 0.110), (0.0135, 0.113)], 24, pal.philtre_magenta, 0.060),
        bottle("brine", rk_mid + 0.004, low_y,
               [(0.021, 0.0), (0.023, 0.004), (0.023, 0.082), (0.012, 0.096), (0.011, 0.112), (0.014, 0.116),
                (0.0135, 0.119)], 4, pal.brine_teal, 0.070),
        bottle("lemon_oil", rk_x1 - 0.052, low_y,
               [(0.028, 0.0), (0.031, 0.005), (0.030, 0.012), (0.012, 0.074), (0.0105, 0.080), (0.0105, 0.100),
                (0.0135, 0.104), (0.013, 0.107)], 24, pal.lemon_oil, 0.042),
        bottle("acid", rk_x0 + 0.042, high_y,
               [(0.016, 0.0), (0.018, 0.004), (0.018, 0.086), (0.011, 0.098), (0.010, 0.118), (0.013, 0.122),
                (0.0125, 0.125)], 20, pal.acid_lime, 0.072),
        bottle("cordial", rk_mid - 0.006, high_y,
               _ball_profile(0.027, 0.011, 8)[2:] + [(0.0105, 0.066), (0.0105, 0.082), (0.0135, 0.086),
                                                    (0.013, 0.089)], 24, pal.tincture_red, 0.030),
        bottle("essence", rk_x1 - 0.045, high_y,
               [(0.020, 0.0), (0.022, 0.004), (0.022, 0.050), (0.012, 0.062), (0.011, 0.076), (0.014, 0.080),
                (0.0135, 0.083)], 8, pal.distillate_violet, 0.040),
    ]
    rack = mw.group("bottle_rack", uprights, low_shelf, high_shelf, rails, pegs, shelf_bottles)

    # ------------------------------------------------------------------ mortar and pestle
    mx, mz = 0.265, 0.115
    mortar = (
        mw.lathe(
            [(0.030, 0.0), (0.034, 0.004), (0.030, 0.010), (0.040, 0.026), (0.052, 0.046), (0.056, 0.060),
             (0.058, 0.064)],
            sides=28, wall=0.007, material=porcelain, name="mortar",
        )
        .smooth()
        .place("bottom", at=on_bench(mx, mz))
    )
    powder_mat = mw.material("soil", tint=pal.sulphur, seed=seed)
    powder = mortar.fill(height=0.017, material=powder_mat, name="powder")
    pestle = (
        mw.lathe(
            [(0.0, 0.0), (0.011, 0.004), (0.014, 0.014), (0.012, 0.028), (0.008, 0.040), (0.007, 0.100),
             (0.009, 0.118), (0.006, 0.126), (0.0, 0.128)],
            sides=14, material=porcelain, name="pestle",
        )
        .smooth()
        .place("bottom", at=mw.ORIGIN)
        .turn(48, about="front")
        .turn(25, about="up")
    )
    pestle = pestle.move(left=mx - 0.004 - pestle.at("bottom").x + 0.0, up=T + 0.027 - pestle.at("bottom").y,
                         front=mz - pestle.at("center").z)
    heap = (
        mw.lathe([(0.029, 0.0), (0.025, 0.006), (0.015, 0.015), (0.005, 0.0195), (0.0, 0.020)], sides=16,
                 material=powder_mat, name="powder_heap")
        .smooth()
        .displace(0.0012, scale=0.008, seed=seed)
        .place("bottom", at=powder.at("top").move(down=0.0015, left=-0.004, back=0.006))
    )
    spill = (
        mw.lathe([(0.013, 0.0), (0.010, 0.002), (0.004, 0.0045), (0.0, 0.005)], sides=12, material=powder_mat,
                 name="spilt_powder")
        .smooth()
        .displace(0.0008, scale=0.006, seed=seed + 1)
        .place("bottom", at=on_bench(0.192, 0.168, -0.0003))
    )
    grinder = mw.group("mortar_and_pestle", mortar, powder, heap, pestle, spill)

    # ------------------------------------------------------------------ open book
    page_w, page_d = 0.105, 0.150
    cover = mw.box(page_w * 2 + 0.016, 0.004, page_d + 0.012, material=leather, bevel=0.0015, name="book_cover")
    cover = cover.place("bottom", at=mw.ORIGIN)
    pages = []
    for side, sx in (("left", 1), ("right", -1)):
        block = mw.box(page_w, 0.012, page_d, material=paper, round=0.004, name=f"pages_{side}").place(
            "bottom", at=cover.at("top").move(left=sx * (page_w / 2 + 0.001), down=0.001)
        )
        pages.append(block)
        for row in range(7):
            w = page_w * (0.72 if row != 6 else 0.4)
            line = mw.box(w, 0.0006, 0.0035, color=pal.ink, name=f"text_{side}_{row + 1}").place(
                "bottom", at=block.at("top").move(down=0.0002, back=-0.05 + row * 0.016 + 0.0,
                                                  left=-(page_w * 0.72 - w) / 2 * 1.0)
            )
            pages.append(line)
    ribbon = mw.box(0.008, 0.0012, page_d + 0.05, color=pal.tincture_red, name="ribbon").place(
        "bottom_back", at=cover.at("top_back").move(up=0.011)
    )
    book = mw.group("book", cover, pages, ribbon).turn(-9, about="up").move(left=0.03, up=T, front=0.105)

    # ------------------------------------------------------------------ candle stub in a brass dish
    kx, kz = -0.285, 0.115
    dish = (
        mw.lathe([(0.020, 0.0), (0.038, 0.003), (0.044, 0.010), (0.045, 0.012)], sides=24, wall=0.002,
                 material=brass, name="candle_dish")
        .smooth()
        .place("bottom", at=on_bench(kx, kz))
    )
    # One blended body: the stub, a pool of wax in the dish, and short runs with a bead at the end.
    c0 = on_bench(kx, kz, 0.002)
    wax_shapes = [
        mw.capsule(c0.move(up=0.016), c0.move(up=0.040), radius=0.0165),
        mw.ellipsoid(0.027, 0.005, 0.025).move(left=kx + 0.003, up=c0.y + 0.003, front=kz + 0.002),
    ]
    for i in range(5):
        a = math.radians(rng.jitter(30 + 72 * i, 18))
        length = rng.jitter(0.016, 0.007)
        top_y = rng.jitter(0.047, 0.004)
        px, pz = kx + 0.0165 * math.cos(a), kz + 0.0165 * math.sin(a)
        wax_shapes.append(
            mw.capsule(c0.move(left=px - kx, front=pz - kz, up=top_y),
                       c0.move(left=(px - kx) * 1.08, front=(pz - kz) * 1.08, up=top_y - length),
                       radius=0.0022, end_radius=0.0040)
        )
    candle = mw.blob(
        *wax_shapes, blend=0.004,
        minus=[mw.sphere(0.016).move(left=kx, up=c0.y + 0.066, front=kz)], minus_blend=0.003,
        detail=0.0022, budget=1800, material=wax, name="candle",
    )
    candle_wick = mw.cylinder(0.0012, 0.010, sides=6, material=wick_mat, name="candle_wick").place(
        "bottom", at=on_bench(kx, kz, 0.050)
    )
    candle_flame = _flame("candle_flame", 0.034, candle_wick.at("top").move(down=0.004), pal.flame_yellow, 3.0)
    dish_handle = mw.tube(
        mw.ring(on_bench(kx - 0.052, kz, 0.008), 0.011), 0.0025, sides=8, material=brass, name="dish_handle"
    ).smooth()
    candle_group = mw.group("candle_stub", dish, candle, candle_wick, candle_flame, dish_handle)

    # ------------------------------------------------------------------ loose sheets, inkwell and quill
    sx0, sz0 = -0.135, 0.108
    under_sheet = (
        mw.box(0.125, 0.0008, 0.165, material=paper, name="under_sheet")
        .place("bottom", at=mw.ORIGIN)
        .turn(9, about="up")
        .move(left=sx0 - 0.012, up=T, front=sz0 + 0.004)
    )
    sheet = mw.box(0.125, 0.0008, 0.165, material=paper, name="loose_sheet").place("bottom", at=mw.ORIGIN)
    notes = []
    for row in range(6):
        w = 0.09 if row != 5 else 0.05
        notes.append(
            mw.box(w, 0.0005, 0.003, color=pal.ink, name=f"note_{row + 1}").place(
                "bottom", at=sheet.at("top").move(down=0.0002, front=-0.03 + row * 0.015, left=(0.09 - w) / 2)
            )
        )
    top_sheet = mw.group("written_sheet", sheet, notes).turn(24, about="up").move(left=sx0, up=T + 0.0008, front=sz0)

    ix, iz = -0.098, 0.040
    inkwell = (
        mw.lathe(
            [(0.020, 0.0), (0.024, 0.004), (0.024, 0.026), (0.016, 0.034), (0.011, 0.036), (0.011, 0.042),
             (0.014, 0.044), (0.014, 0.047)],
            sides=20, wall=0.003, material=mw.material("glass", tint=pal.ink_glass, clarity=0.55, seed=seed),
            name="inkwell",
        )
        .smooth()
        .place("bottom", at=on_bench(ix, iz, 0.0016))
    )
    ink = inkwell.fill(height=0.024, material=liquid(pal.ink, 0.05), name="ink")
    shaft = mw.tube(mw.path((0.0, 0.0, 0.0), (0.0, 0.17, 0.0)), 0.0016, end_radius=0.0007, sides=6,
                    color=pal.quill_white, name="quill_shaft").smooth()
    vane = mw.extrude(
        [(0.0, 0.045), (0.010, 0.060), (0.015, 0.095), (0.013, 0.135), (0.006, 0.162), (0.0, 0.172),
         (-0.005, 0.160), (-0.009, 0.130), (-0.010, 0.095), (-0.007, 0.062)],
        0.0008, color=pal.quill_white, name="quill_vane",
    )
    vane = vane.move(up=0.045 - vane.at("bottom").y)
    quill = (
        mw.group("quill", shaft, vane)
        .turn(30, about="front", around=mw.ORIGIN)
        .turn(35, about="up", around=mw.ORIGIN)
        # The tip stands on the inkwell's floor, off centre, so the shaft leans on the neck.
        .move(left=ix + 0.0115, up=T + 0.0055, front=iz - 0.008)
    )
    writing = mw.group("writing_things", under_sheet, top_sheet, inkwell, ink, quill)

    spare_cork = (
        mw.lathe([(0.0075, 0.0), (0.0095, 0.02), (0.011, 0.03)], sides=12, material=cork, name="spare_cork")
        .smooth()
        .turn(90, about="front")
        .turn(40, about="up")
    )
    spare_cork = spare_cork.move(left=0.135 - spare_cork.at("center").x, up=T - spare_cork.at("bottom").y,
                                 front=0.045 - spare_cork.at("center").z)

    # ------------------------------------------------------------------ the board itself
    # Built last, so its oak can carry soot round the burner and an ink blot by the inkwell.
    marks = [
        mw.near(burner_body, "soot", radius=0.075, amount=0.85),
        mw.near(inkwell, "soot", radius=0.04, amount=0.9),
    ]
    oak = [
        mw.material("oak", tint=t, wear=0.45, grime=0.35, deposits=marks, seed=seed + i)
        for i, t in enumerate([pal.bench_oak, pal.bench_dark, pal.bench_oak])
    ]
    planks = []
    for i in range(3):
        length = board_w + rng.jitter(0.0, 0.008)
        planks.append(
            mw.box(length, board_t, plank_d - 0.002, material=oak[i], bevel=0.003, name=f"plank_{i + 1}")
            .chip(count=4, size=0.013, edges="edges", seed=seed + 11 + i)
            .place("bottom", at=mw.Point(0.0, batten_h, (i - 1) * plank_d))
        )
    battens = [
        mw.box(0.05, batten_h, board_d - 0.04, material=batten_mat, bevel=0.003, name=f"batten_{n}")
        .place("bottom", at=mw.Point(x, 0.0, 0.0))
        for n, x in (("right", -0.325), ("left", 0.325))
    ]
    nails = []
    for bx in (-0.343, 0.343):
        for i in range(3):
            for dz in (-0.035, 0.035):
                nails.append(
                    mw.cylinder(0.0045, 0.0016, sides=8, material=iron, name=f"nail_{len(nails) + 1}").place(
                        "bottom", at=mw.Point(bx + rng.jitter(0.0, 0.003), batten_h + board_t - 0.0004,
                                              (i - 1) * plank_d + dz)
                    )
                )
    bench = mw.group("bench", planks, battens, nails)

    return mw.asset(
        "alchemists_still",
        bench,
        still,
        bottles,
        rack,
        grinder,
        book,
        candle_group,
        writing,
        spare_cork,
        palette=pal,
        budget=40000,
        detail="medium",
        style="realistic",
    )
