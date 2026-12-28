# Frozen copy of web/frontend/scripts/assets/mushroom_house.py at 86e9830 (the web session's carousel asset on v2026.12.06.10). Slice 23c tests build this copy; never update it to follow web/.
"""A storybook cottage made from a big red mushroom, about two metres tall, on a round grassy mound.
It has a round wooden door, glowing windows, a crooked chimney, a lantern, stepping stones and a mailbox."""

from __future__ import annotations

import math

import meshwright as mw

# Technical notes
# - Toon style: every outlined part costs its triangles twice. Small parts get a thin outline
#   (`THIN`) or none, so they do not turn into black blobs.
# - The house (stem, cap and everything fixed to them) is built upright round its own origin,
#   then leaned and set into the mound as one group.
# - Things on the stem are built facing front at the origin and put in place with `_on_stem`.

THIN = 0.007
MID = 0.011

STEM_PROFILE = [(0.68, 0.0), (0.65, 0.12), (0.57, 0.45), (0.51, 0.88), (0.52, 1.12), (0.58, 1.30)]
MOUND_R = 1.36
MOUND_H = 0.20


def _stem_r(h: float) -> float:
    """Radius of the stem at height `h` above its foot."""
    pts = STEM_PROFILE
    if h <= pts[0][1]:
        return pts[0][0]
    for (r0, h0), (r1, h1) in zip(pts, pts[1:]):
        if h <= h1:
            t = (h - h0) / (h1 - h0)
            return r0 + (r1 - r0) * t
    return pts[-1][0]


def _ground(x: float, z: float) -> float:
    """Height of the mound's grass at (x, z)."""
    r = min(1.0, math.hypot(x, z) / MOUND_R)
    return 0.05 + MOUND_H * (1.0 - r**2.6)


def _on_stem(shape, az: float, h: float, out: float = 0.0):
    """Put a shape built facing front at the origin on the stem at azimuth `az` and height `h`."""
    return shape.move(front=_stem_r(h) + out, up=h).turn(az, about="up", around=mw.ORIGIN)


def _ball(r: float, color, name: str, sides: int = 12, squash: float = 1.0) -> mw.Part:
    pts = []
    n = 5 if sides <= 8 else 7
    for i in range(n + 1):
        a = -math.pi / 2 + math.pi * i / n
        pts.append((max(0.0, r * math.cos(a)), r * squash * (1.0 + math.sin(a))))
    return mw.lathe(pts, sides=sides, color=color, name=name).smooth()


def _dome(r: float, h: float, color, name: str, sides: int = 14, skirt: float = 0.0) -> mw.Part:
    """A mushroom-cap dome with a flat underside; `skirt` adds a straight wall below it."""
    pts = [(r, 0.0)] if skirt <= 0 else [(r * 0.96, 0.0), (r, skirt)]
    for i in range(1, 6):
        a = (math.pi / 2) * i / 5
        pts.append((r * math.cos(a), skirt + h * math.sin(a)))
    pts[-1] = (0.0, skirt + h)
    return mw.lathe(pts, sides=sides, color=color, name=name).smooth()


def _window(pal, name: str, r: float, planter: bool = False) -> mw.Group:
    frame = mw.tube(mw.ring(mw.ORIGIN, r, about="front"), 0.032, sides=8, color=pal.wood_dark, name=f"{name}_ring")
    glass = (
        mw.cylinder(r, 0.10, sides=20, color=pal.glow, name=f"{name}_glass")
        .turn(90, about="left")
        .place("front", at=mw.Point(0, 0, 0.012))
        .glow(pal.glow, strength=2.4)
        .outline(None)
    )
    bar_v = mw.box(0.022, 2 * r, 0.022, color=pal.wood_dark, name=f"{name}_bar_v").place(
        "back", at=mw.Point(0, 0, 0.006)
    )
    bar_h = mw.box(2 * r, 0.022, 0.022, color=pal.wood_dark, name=f"{name}_bar_h").place(
        "back", at=mw.Point(0, 0, 0.006)
    )
    frame = mw.merge(f"{name}_frame", frame, bar_v, bar_h).outline(THIN)
    sill = mw.box(2 * r + 0.10, 0.035, 0.09, color=pal.wood, bevel=0.008, name=f"{name}_sill").place(
        "top", at=mw.Point(0, -r - 0.015, 0.0)
    ).outline(THIN)
    if not planter:
        return mw.group(name, frame, glass, sill)
    trough = mw.box(2 * r + 0.04, 0.085, 0.11, color=pal.wood_dark, taper=(1.0, 0.8), bevel=0.01, name=f"{name}_planter")
    trough = trough.turn(180, about="front").place("top_back", at=sill.at("bottom_back").move(up=0.004, front=0.012)).outline(THIN)
    blooms = []
    for i, (dx, c, lift) in enumerate([(-0.09, pal.pink, 0.05), (0.0, pal.spot, 0.075), (0.09, pal.violet, 0.045), (-0.045, pal.grass_dark, 0.02), (0.05, pal.grass_dark, 0.025)]):
        blooms.append(
            _ball(0.04, c, f"{name}_bloom_{i}", sides=8, squash=0.8).place(
                "center", at=trough.at("top").move(left=dx, up=lift - 0.012, front=0.03)
            )
        )
    return mw.group(name, frame, glass, sill, trough, mw.merge(f"{name}_blooms", *blooms).outline(None))


def _small_mushroom(pal, r: float, h: float, name: str, cap_color) -> mw.Group:
    stem = mw.lathe(
        [(r * 0.42, 0.0), (r * 0.30, h * 0.5), (r * 0.34, h)], sides=10, color=pal.stem, name=f"{name}_stem"
    ).smooth().place("bottom", at=mw.ORIGIN)
    cap = _dome(r, r * 0.75, cap_color, f"{name}_cap", sides=14, skirt=r * 0.12).place(
        "bottom", at=stem.at("top").move(down=h * 0.18)
    )
    under = mw.lathe(
        [(r * 0.3, 0.0), (r * 0.9, r * 0.10)], sides=14, color=pal.gill, name=f"{name}_under"
    ).place("top", at=cap.at("bottom").move(up=0.004))
    spots = []
    for i, (az, lift) in enumerate([(20, 0.55), (150, 0.45), (265, 0.6)]):
        a = math.radians(az)
        rr = r * math.cos(math.asin(lift)) * 0.98
        s = _ball(r * 0.23, pal.spot, f"{name}_spot_{i + 1}", sides=8, squash=0.5).place(
            "center", at=mw.Point(rr * math.sin(a), cap.at("bottom").y + r * 0.12 + r * 0.75 * lift, rr * math.cos(a))
        )
        spots.append(s)
    top_spot = _ball(r * 0.27, pal.spot, f"{name}_spot_top", sides=8, squash=0.4).place(
        "center", at=cap.at("top").move(down=r * 0.02)
    )
    dots = mw.merge(f"{name}_spots", *spots, top_spot).outline(None)
    return mw.group(name, mw.merge(f"{name}_body", stem, under, cap).smooth().outline(MID), dots)


def _tuft(pal, h: float, name: str) -> mw.Part:
    blades = []
    for i, (lean, spin, k) in enumerate([(0, 0, 1.0), (24, 40, 0.8), (-26, 170, 0.72), (20, 265, 0.6)]):
        b = (
            mw.lathe([(0.016, 0.0), (0.012, h * k * 0.5), (0.0, h * k)], sides=5, color=pal.grass_light, name=f"b{i}")
            .place("bottom", at=mw.ORIGIN)
            .turn(lean, about="front", around=mw.ORIGIN)
            .turn(spin, about="up", around=mw.ORIGIN)
        )
        blades.append(b)
    return mw.merge(name, *blades).outline(None)


def _flower(pal, h: float, name: str, petal) -> mw.Group:
    stalk = mw.cylinder(0.008, h, sides=5, color=pal.grass_dark, name=f"{name}_stalk").place("bottom", at=mw.ORIGIN)
    head = mw.lathe(
        [(0.0, 0.0), (0.05, 0.012), (0.055, 0.024), (0.0, 0.03)], sides=6, color=petal, name=f"{name}_petals"
    ).place("bottom", at=stalk.at("top").move(down=0.004))
    eye = _ball(0.02, pal.glow_soft, f"{name}_eye", sides=6, squash=0.7).place("bottom", at=head.at("top").move(down=0.012))
    return mw.group(name, stalk, head, eye).outline(None)


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "grass": "#6cbf3a",
            "grass_light": "#93d94a",
            "grass_dark": "#3f8f34",
            "soil": "#7a4f2e",
            "stem": "#f6e7c6",
            "stem_shade": "#e3c996",
            "cap": "#e2332a",
            "cap_orange": "#f28a1e",
            "spot": "#fff3d6",
            "gill": "#f3d7a4",
            "gill_dark": "#d9a868",
            "wood": "#b06a2c",
            "wood_dark": "#6e3d1c",
            "iron": "#3d4654",
            "brass": "#f2c23a",
            "stone": "#d2c9b4",
            "stone_dark": "#8a90a0",
            "glow": "#ffd24a",
            "glow_soft": "#ffe27a",
            "blue": "#3d8fd6",
            "pink": "#ff7fb0",
            "violet": "#9a6be0",
            "shadow": "#3b3f73",
            "ink": "#2a1a24",
        }
    )

    # ------------------------------------------------------------------ mound
    soil = mw.lathe(
        [(MOUND_R + 0.02, 0.0), (MOUND_R + 0.05, 0.05), (MOUND_R - 0.03, 0.09)],
        sides=32, color=pal.soil, name="soil_rim",
    ).smooth().place("bottom", at=mw.ORIGIN)
    mound_pts = []
    for i in range(9):
        r = MOUND_R * (1.0 - i / 8)
        mound_pts.append((r, _ground(r, 0.0) - 0.05))
    mound = (
        mw.lathe(mound_pts, sides=32, color=pal.grass, name="mound").smooth().place("bottom", at=mw.Point(0, 0.05, 0))
    )

    # ------------------------------------------------------------------ house (upright, own origin)
    stem = mw.lathe(STEM_PROFILE, sides=28, smooth=True, color=pal.stem, name="stem").smooth()
    stem = stem.place("bottom", at=mw.ORIGIN)
    foot = stem.band(0.0, 0.10, thickness=0.03, color=pal.stem_shade, name="stem_foot").smooth()

    # Door: a round porch boss let into the stem, with the door leaf in its mouth.
    door_h, door_r = 0.42, 0.28
    porch_front = _stem_r(door_h) + 0.07
    porch = (
        mw.cylinder(door_r + 0.075, 0.34, sides=24, color=pal.wood_dark, name="door_frame")
        .turn(90, about="left")
        .place("front", at=mw.Point(0, door_h, porch_front))
    )
    door = (
        mw.cylinder(door_r, 0.06, sides=24, color=pal.wood, name="door")
        .turn(90, about="left")
        .place("front", at=mw.Point(0, door_h, porch_front + 0.022))
    )
    door_z = porch_front + 0.022
    grooves = mw.merge(
        "door_grooves",
        *[
            mw.box(0.012, 2 * math.sqrt(door_r**2 - x**2) - 0.03, 0.01, color=pal.wood_dark, name=f"g{i}").place(
                "back", at=mw.Point(x, door_h, door_z - 0.004)
            )
            for i, x in enumerate([-0.145, 0.0, 0.145])
        ],
    ).outline(None)
    hinges = []
    for i, dy in enumerate([0.13, -0.13]):
        half = math.sqrt(door_r**2 - dy**2)
        strap = mw.box(0.30, 0.045, 0.02, color=pal.iron, bevel=0.006, name=f"hinge_strap_{i + 1}").place(
            "right_back", at=mw.Point(-half + 0.01, door_h + dy, door_z - 0.004)
        )
        knuckle = mw.cylinder(0.026, 0.085, sides=10, color=pal.iron, name=f"hinge_pin_{i + 1}").place(
            "center", at=mw.Point(-half - 0.005, door_h + dy, door_z + 0.008)
        )
        hinges += [strap.outline(THIN), knuckle.outline(THIN)]
    knob = _ball(0.04, pal.brass, "door_knob", sides=12).turn(90, about="left").place(
        "back", at=mw.Point(0.19, door_h - 0.01, door_z - 0.006)
    ).outline(THIN)
    peep = (
        mw.cylinder(0.05, 0.03, sides=12, color=pal.glow, name="door_peephole")
        .turn(90, about="left")
        .place("back", at=mw.Point(0.0, door_h + 0.13, door_z - 0.012))
        .glow(pal.glow, strength=2.0)
        .outline(None)
    )
    peep_ring = mw.tube(
        mw.ring(mw.Point(0, door_h + 0.13, door_z + 0.006), 0.055, about="front"), 0.014, sides=6,
        color=pal.iron, name="door_peephole_ring",
    ).outline(None)
    hood = _dome(0.30, 0.15, pal.cap, "door_hood", sides=20, skirt=0.035).place(
        "bottom", at=mw.Point(0, door_h + door_r + 0.055, _stem_r(door_h + door_r + 0.06) - 0.03)
    ).turn(-12, about="left", around=mw.Point(0, door_h + door_r + 0.055, _stem_r(door_h + door_r + 0.06))).outline(MID)
    hood_spots = []
    for i, (dx, dz, sr) in enumerate([(-0.14, 0.12, 0.05), (0.03, 0.17, 0.06), (0.17, 0.08, 0.045)]):
        dot = mw.lathe([(sr, 0.0), (sr, 0.02), (sr * 0.6, 0.034), (0.0, 0.038)], sides=10, color=pal.spot, name=f"door_hood_spot_{i + 1}")
        top = hood.at("top")
        hood_spots.append(
            dot.smooth().seat(on=hood, at=mw.Point(top.x + dx, top.y + 0.5, top.z + dz), along=(0.0, -1.0, 0.0), clearance=-0.018)
        )
    hood_dots = mw.group("door_hood_spots", hood_spots).outline(None)
    door_group = mw.group("door_set", porch, door, grooves, hinges, knob, peep, peep_ring, hood, hood_dots)

    # Windows: two at the front sides, one at the back so the back view is not bare.
    win_a = _on_stem(_window(pal, "window_left", 0.135, planter=True), 76.0, 0.84)
    win_b = _on_stem(_window(pal, "window_right", 0.115), -52.0, 0.92)
    win_c = _on_stem(_window(pal, "window_back", 0.135), 185.0, 0.70)

    # Lantern on a hook by the door.
    hook_path = mw.path((0, 0.0, -0.06), (0, 0.07, 0.10), (0, 0.09, 0.22), (0, 0.04, 0.29), (0, -0.01, 0.27))
    hook = mw.tube(hook_path, 0.014, sides=6, color=pal.iron, name="lantern_hook").outline(THIN)
    hang = mw.Point(0, -0.01, 0.27)
    l_ring = mw.tube(mw.ring(hang.move(down=0.03), 0.026, about="left"), 0.008, sides=5, color=pal.iron, name="lantern_ring").outline(None)
    l_top = mw.lathe(
        [(0.075, 0.0), (0.05, 0.03), (0.018, 0.055), (0.012, 0.07)], sides=8, color=pal.iron, name="lantern_top"
    ).place("top", at=hang.move(down=0.045))
    l_glass = (
        mw.lathe([(0.045, 0.0), (0.058, 0.05), (0.05, 0.11)], sides=8, color=pal.glow, name="lantern_glass")
        .place("top", at=l_top.at("bottom").move(up=0.004))
        .glow(pal.glow, strength=3.0)
        .outline(None)
    )
    l_base = mw.lathe([(0.03, 0.0), (0.06, 0.012), (0.06, 0.03)], sides=8, color=pal.iron, name="lantern_base").place(
        "top", at=l_glass.at("bottom").move(up=0.004)
    )
    lantern = mw.group("lantern", hook, l_ring, l_top.outline(0.009), l_glass, l_base.outline(0.009))
    lantern = _on_stem(lantern, 37.0, 1.0)

    # Cap: red top, pale underside with gill ridges.
    cap_y, ck, cap_h = 1.16, 0.88, 0.62
    cap_top = (
        mw.lathe(
            [(r * ck, h * cap_h / 0.73) for r, h in
             [(0.98, 0.0), (1.06, 0.05), (1.09, 0.13), (1.05, 0.26), (0.93, 0.42), (0.70, 0.58), (0.38, 0.69), (0.0, 0.73)]],
            sides=32, smooth=True, color=pal.cap, name="cap",
        )
        .smooth()
        .place("bottom", at=mw.Point(0, cap_y, 0))
    )
    cap_under = mw.lathe(
        [(0.42, 0.0), (0.985 * ck, 0.10), (0.985 * ck, 0.13)], sides=32, color=pal.gill, name="cap_underside"
    ).smooth().place("bottom", at=mw.Point(0, cap_y - 0.085, 0))
    gill = mw.rod(
        mw.Point(0, cap_y - 0.085, 0.47), mw.Point(0, cap_y - 0.002, 0.95 * ck), 0.012, sides=4, color=pal.gill_dark, name="gill"
    )
    gills = mw.merge("cap_gills", gill.around(28, about="up", at=mw.ORIGIN)).outline(None)
    collar = mw.lathe(
        [(_stem_r(0.96) + 0.035, 0.0), (_stem_r(1.0) + 0.06, 0.03), (_stem_r(1.03) + 0.02, 0.07)],
        sides=28, color=pal.stem_shade, name="stem_ring",
    ).smooth().place("bottom", at=mw.Point(0, 0.95, 0))

    # Pale spots seated on the cap.
    spot_specs = [  # azimuth, height above cap bottom (share), radius
        (20, 0.52, 0.17), (75, 0.30, 0.13), (118, 0.62, 0.15), (170, 0.34, 0.16), (215, 0.60, 0.13),
        (262, 0.36, 0.15), (312, 0.58, 0.16), (345, 0.24, 0.10), (48, 0.80, 0.11), (228, 0.86, 0.10),
        (142, 0.22, 0.09), (290, 0.20, 0.08),
    ]
    spots = []
    for i, (az, share, sr) in enumerate(spot_specs):
        az += rng.uniform(-8, 8)
        a = math.radians(az)
        spot = mw.lathe(
            [(sr * 0.96, 0.0), (sr, 0.03), (sr * 0.8, 0.052), (sr * 0.4, 0.064), (0.0, 0.068)],
            sides=12, color=pal.spot, name=f"cap_spot_{i + 1}",
        ).smooth()
        src = mw.Point(2.0 * math.sin(a), cap_y + cap_h * share + 0.9, 2.0 * math.cos(a))
        aim = mw.Point(0, cap_y + cap_h * share * 0.6, 0)
        d = (aim.x - src.x, aim.y - src.y, aim.z - src.z)
        spots.append(spot.seat(on=cap_top, at=src, along=d, clearance=-0.03))
    cap_spots = mw.group("cap_spots", spots).outline(THIN)

    # Crooked chimney pipe out of the cap.
    ch_path = mw.path((0.46, cap_y + 0.36, -0.18), (0.51, cap_y + 0.58, -0.18), (0.45, cap_y + 0.70, -0.16), (0.52, cap_y + 0.84, -0.15))
    chimney = mw.tube(ch_path, 0.07, sides=12, color=pal.stone_dark, name="chimney").outline(MID)
    ch_top = ch_path.at(1.0)
    ch_collar = mw.cylinder(0.092, 0.05, sides=12, color=pal.iron, name="chimney_collar").place(
        "center", at=mw.Point(ch_top.x, ch_top.y - 0.02, ch_top.z)
    ).turn(-12, about="front", around=ch_top).outline(None)
    ch_hat = mw.lathe([(0.03, 0.0), (0.03, 0.05), (0.13, 0.05), (0.13, 0.07), (0.0, 0.14)], sides=12, color=pal.iron, name="chimney_hat").place(
        "bottom", at=mw.Point(ch_top.x, ch_top.y - 0.01, ch_top.z)
    ).turn(-12, about="front", around=ch_top)
    ch_flash = mw.lathe([(0.15, 0.0), (0.14, 0.03), (0.085, 0.07)], sides=12, color=pal.iron, name="chimney_flashing").seat(
        on=cap_top, at=mw.Point(0.47, cap_y + 2.0, -0.18), along=(0.0, -1.0, 0.0), clearance=-0.015
    ).outline(THIN)
    chimney_group = mw.group("chimney_set", chimney, ch_collar, ch_hat, ch_flash)

    cap_group = mw.group("cap_set", cap_top, cap_under, gills, cap_spots, chimney_group).turn(
        -4.0, about="front", around=mw.Point(0, cap_y, 0)
    ).turn(-10.0, about="left", around=mw.Point(0, cap_y, 0))

    mw.allow("toon_banding", cap_under, reason="the underside of the cap is in shade from every side")
    house = mw.group("house", stem, foot, collar, door_group, win_a, win_b, win_c, lantern, cap_group)
    house = house.scale(0.94, around=mw.ORIGIN).turn(5.0, about="front", around=mw.ORIGIN).move(up=_ground(0, 0) - 0.06)

    # ------------------------------------------------------------------ on the mound
    def on_ground(shape, x, z, sink=0.02):
        return shape.place("bottom", at=mw.Point(x, _ground(x, z) - sink, z))

    stones = []
    for i, (x, z, r, spin) in enumerate([(0.0, 0.82, 0.18, 10), (0.10, 1.03, 0.14, 40), (0.27, 1.19, 0.12, 75)]):
        s = mw.lathe([(r * 0.9, 0.0), (r, 0.035), (r * 0.94, 0.06), (r * 0.8, 0.07)], sides=14, color=pal.stone, name=f"stepping_stone_{i + 1}").smooth()
        s = s.scale(1.0, 1.0, 0.82).turn(spin, about="up")
        tilt = math.degrees(math.atan2(_ground(x, z - 0.1) - _ground(x, z + 0.1), 0.2))
        s = s.turn(tilt, about="left")
        stones.append(on_ground(s, x, z, sink=0.035).outline(MID))
    stones_g = mw.group("stepping_stones", stones)

    # Mailbox on a post beside the path.
    post = mw.box(0.07, 0.62, 0.07, color=pal.wood, bevel=0.01, name="mailbox_post")
    mb_outline = [(-0.10, 0.0), (0.10, 0.0), (0.10, 0.08)]
    for i in range(1, 8):
        a = math.pi * i / 8
        mb_outline.append((0.10 * math.cos(a), 0.08 + 0.10 * math.sin(a)))
    mb_outline.append((-0.10, 0.08))
    post = post.place("bottom", at=mw.ORIGIN)
    mbox = mw.extrude(mb_outline, 0.30, color=pal.blue, bevel=0.012, name="mailbox_box").smooth().place(
        "bottom", at=post.at("top").move(down=0.01)
    )
    mb_door = mw.extrude([(x * 0.8, y * 0.8) for x, y in mb_outline], 0.02, color=pal.spot, name="mailbox_door").place(
        "back_bottom", at=mbox.at("front_bottom").move(up=0.018, back=0.004)
    ).outline(None)
    mb_knob = _ball(0.016, pal.brass, "mailbox_knob", sides=8).place("back", at=mb_door.at("front").move(back=0.004, up=0.02)).outline(None)
    flag_pole = mw.box(0.024, 0.20, 0.026, color=pal.cap, name="mailbox_flag_pole").place(
        "bottom_right", at=mbox.at("left").move(down=0.03, right=0.002, front=0.06)
    )
    flag = mw.box(0.024, 0.075, 0.10, color=pal.cap, name="mailbox_flag").place(
        "top_front", at=flag_pole.at("top_back").move(front=0.022)
    )
    mb_flag = mw.merge("mailbox_flag", flag_pole, flag).outline(MID)
    mailbox = mw.group("mailbox", post.outline(MID), mbox.outline(MID), mb_door, mb_knob, mb_flag)
    mailbox = mailbox.turn(40, about="up", around=mw.ORIGIN)
    mailbox = mailbox.move(left=1.02, front=0.50, up=_ground(1.02, 0.50) - 0.06)

    # Small mushrooms by hand: they are part of the picture's outline.
    shroom_specs = [
        (-0.95, 0.62, 0.17, 0.20, pal.cap_orange, 8),
        (-1.13, 0.38, 0.10, 0.12, pal.cap, -10),
        (1.05, -0.45, 0.14, 0.17, pal.cap_orange, -9),
        (-0.25, -1.08, 0.13, 0.15, pal.cap, 7),
    ]
    shrooms = []
    for i, (x, z, r, h, c, lean) in enumerate(shroom_specs):
        m = _small_mushroom(pal, r, h, f"small_mushroom_{i + 1}", c).turn(lean, about="front", around=mw.ORIGIN)
        m = m.turn(rng.uniform(0, 360), about="up", around=mw.ORIGIN)
        shrooms.append(m.move(left=x, front=z, up=_ground(x, z) - 0.03))
    shrooms_g = mw.group("small_mushrooms", shrooms)

    # Firewood stacked against the back of the house.
    logs = []
    for i, (dz, row) in enumerate([(-0.15, 0), (0.0, 0), (0.15, 0), (-0.075, 1), (0.075, 1), (0.0, 2)]):
        logs.append(
            mw.cylinder(0.075, 0.42 - 0.03 * (i % 3), sides=10, color=pal.wood, cap_color=pal.gill, name=f"log_{i}")
            .turn(90, about="front")
            .place("center", at=mw.Point(0.01 * (i % 2), 0.075 + 0.128 * row, dz))
        )
    wx, wz = 0.93 * math.sin(math.radians(205)), 0.93 * math.cos(math.radians(205))
    woodpile = (
        mw.merge("woodpile", *logs).smooth().outline(MID)
        .turn(205, about="up", around=mw.ORIGIN)
        .move(left=wx, front=wz, up=_ground(wx, wz) - 0.03)
    )

    keep_off = [stem, stones_g, mailbox, shrooms_g, porch, woodpile]
    tufts = mw.scatter(
        [_tuft(pal, 0.16, "tuft_tall"), _tuft(pal, 0.11, "tuft_short")],
        over=mound, facing="up", within=40, avoid=keep_off, count=22, spacing=0.05,
        scale=(0.8, 1.25), align=0.3, sink=0.05, merge=True, name="grass_tufts", seed=seed,
    )
    flowers = mw.scatter(
        [_flower(pal, 0.13, "flower_pink", pal.pink), _flower(pal, 0.10, "flower_violet", pal.violet),
         _flower(pal, 0.12, "flower_white", pal.spot)],
        over=mound, facing="up", within=40, avoid=keep_off + [tufts], count=12, spacing=0.06,
        scale=(0.85, 1.2), align=0.2, sink=0.04, merge=True, name="flowers", seed=seed + 1,
    ).outline(MID)

    return mw.asset(
        "mushroom_house",
        mw.group("ground", soil, mound, stones_g),
        house,
        mailbox,
        shrooms_g,
        woodpile,
        tufts,
        flowers,
        palette=pal,
        detail="medium",
        style="toon",
        toon=mw.toon(bands=3, shadow=pal.shadow, shadow_amount=0.38, rim=0.3, outline=0.018, outline_color=pal.ink),
        budget=40000,
        outline_budget=24000,
    )
