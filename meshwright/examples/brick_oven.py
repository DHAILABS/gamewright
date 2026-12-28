"""Garden bread oven with rough-stone grimy base, chipped hearth slab, brick courses, and stained plaster dome."""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "stone_base": "#7b756b",
            "stone_dark": "#666158",
            "stone_light": "#8e887d",
            "lichen": "#7e8958",
            "moss_grime": "#3a492a",
            "damp": "#2d2a25",
            "hearth": "#928b7e",
            "brick_a": "#9f4c34",
            "brick_b": "#8c3f2c",
            "brick_c": "#b25a3e",
            "plaster": "#d8ceb8",
            "stain": "#8c806a",
            "soot": "#2e2b29",
            "iron": "#35383c",
            "rust": "#7d4528",
            "firewood": "#6f4e32",
        }
    )

    # 1. Rough-stone pedestal base with front firewood niche, grime, and vertical streaks.
    base_w = 1.12
    base_d = 1.04
    base_h = 0.84
    wall_t = 0.22
    hx = base_w * 0.5
    hz = base_d * 0.5
    stone_tex = {"kind": "rough_stone", "scale": 0.5, "strength": 1.0, "accent": pal.lichen}
    stone_shades = [pal.stone_base, pal.stone_dark, pal.stone_light]

    wood_niche = mw.opening((base_w - 0.01) * 0.5, width=0.56, height=0.54, sill=0.06, name="wood_niche")
    base_front = mw.blocks(
        (-hx + 0.005, 0.0, hz - wall_t * 0.5),
        (hx - 0.005, 0.0, hz - wall_t * 0.5),
        base_h,
        courses=[0.28, 0.28, 0.28],
        depth=wall_t,
        color=pal.stone_base,
        shades=stone_shades,
        block_length=(0.24, 0.36),
        joint=0.012,
        bond="running",
        chip=0.014,
        openings=[wood_niche],
        texture=stone_tex,
        seed=seed + 1,
        name="base_front",
    )
    base_back = mw.blocks(
        (hx - 0.005, 0.0, -hz + wall_t * 0.5),
        (-hx + 0.005, 0.0, -hz + wall_t * 0.5),
        base_h,
        courses=[0.28, 0.28, 0.28],
        depth=wall_t,
        color=pal.stone_base,
        shades=stone_shades,
        block_length=(0.24, 0.36),
        joint=0.012,
        bond="running",
        chip=0.014,
        texture=stone_tex,
        seed=seed + 2,
        name="base_back",
    )
    base_left = mw.blocks(
        (hx - wall_t * 0.5, 0.0, hz - 0.005),
        (hx - wall_t * 0.5, 0.0, -hz + 0.005),
        base_h,
        courses=[0.28, 0.28, 0.28],
        depth=wall_t,
        color=pal.stone_base,
        shades=stone_shades,
        block_length=(0.24, 0.36),
        joint=0.012,
        bond="running",
        chip=0.014,
        texture=stone_tex,
        seed=seed + 3,
        name="base_left",
    )
    base_right = mw.blocks(
        (-hx + wall_t * 0.5, 0.0, -hz + 0.005),
        (-hx + wall_t * 0.5, 0.0, hz - 0.005),
        base_h,
        courses=[0.28, 0.28, 0.28],
        depth=wall_t,
        color=pal.stone_base,
        shades=stone_shades,
        block_length=(0.24, 0.36),
        joint=0.012,
        bond="running",
        chip=0.014,
        texture=stone_tex,
        seed=seed + 4,
        name="base_right",
    )
    niche_floor = (
        mw.box(base_w - 2.0 * wall_t + 0.04, 0.06, base_d - 2.0 * wall_t + 0.04, color=pal.stone_dark, name="niche_floor")
        .place("bottom", at=mw.ORIGIN)
        .texture("rough_stone", scale=0.5, strength=0.9, seed=seed)
    )
    stone_base = (
        mw.group("stone_base", base_front, base_back, base_left, base_right, niche_floor)
        .grime(pal.moss_grime, below=0.46, fade=0.22, amount=0.68, seed=seed + 10)
        .streaks(pal.damp, amount=0.28, seed=seed + 11)
    )

    # Stacked firewood logs resting inside the lower niche on niche_floor
    logs: list[mw.Part] = []
    log_r = 0.046
    log_len = 0.52
    y0 = niche_floor.at("top").y + log_r
    for row, count in enumerate((4, 3, 2)):
        ry = y0 + row * (log_r * 1.72)
        start_x = -0.5 * (count - 1) * (log_r * 2.04)
        for j in range(count):
            lx = start_x + j * (log_r * 2.04) + rng.uniform(-0.004, 0.004)
            log = (
                mw.cylinder(log_r, log_len, sides=8, color=pal.firewood, name=f"log_{row}_{j}")
                .turn(90.0, about="left")
                .place("center", at=mw.Point(lx, ry, 0.08))
                .texture("wood", scale=0.5, strength=0.85, seed=seed + 20)
            )
            logs.append(log)
    firewood = mw.merge("firewood", logs)

    # 2. Chipped stone hearth slab resting cleanly on the pedestal base.
    hearth = (
        mw.box(1.24, 0.09, 1.18, color=pal.hearth, name="hearth_slab")
        .place("bottom", at=mw.Point(0.0, base_h, 0.02))
        .texture("stone", scale=0.5, strength=0.95, seed=seed + 30)
        .chip(0.028, corners=0.80, seed=seed + 31)
    )
    hearth_y = hearth.at("top").y

    # 3. Brick courses forming the oven surround apron and front mouth vestibule.
    brick_shades = [pal.brick_a, pal.brick_b, pal.brick_c]
    brick_tex = {"kind": "stone", "scale": 0.5, "strength": 0.70}
    apron_h = 0.24
    apron_t = 0.14
    ax = 0.48
    az = 0.46

    mouth_op = mw.opening(ax, width=0.38, height=0.22, sill=0.0, name="oven_mouth")
    brick_front = mw.blocks(
        (-ax, hearth_y, az),
        (ax, hearth_y, az),
        apron_h,
        courses=3,
        depth=apron_t,
        color=pal.brick_a,
        shades=brick_shades,
        block_length=(0.17, 0.23),
        joint=0.008,
        bond="running",
        chip=0.008,
        openings=[mouth_op],
        texture=brick_tex,
        seed=seed + 40,
        name="brick_front",
    )
    brick_lintel = (
        mw.box(0.56, 0.075, apron_t + 0.03, color=pal.brick_b, name="brick_lintel")
        .place("bottom", at=mw.Point(0.0, hearth_y + apron_h, az + 0.01))
        .texture("stone", scale=0.5, strength=0.80, seed=seed + 41)
        .chip(0.012, corners=0.6, seed=seed + 42)
    )
    brick_left = mw.blocks(
        (ax, hearth_y, az - apron_t * 0.5),
        (ax, hearth_y, -az + apron_t * 0.5),
        apron_h,
        courses=3,
        depth=apron_t,
        color=pal.brick_a,
        shades=brick_shades,
        block_length=(0.17, 0.23),
        joint=0.008,
        bond="running",
        texture=brick_tex,
        seed=seed + 43,
        name="brick_left",
    )
    brick_right = mw.blocks(
        (-ax, hearth_y, -az + apron_t * 0.5),
        (-ax, hearth_y, az - apron_t * 0.5),
        apron_h,
        courses=3,
        depth=apron_t,
        color=pal.brick_a,
        shades=brick_shades,
        block_length=(0.17, 0.23),
        joint=0.008,
        bond="running",
        texture=brick_tex,
        seed=seed + 44,
        name="brick_right",
    )
    brick_back = mw.blocks(
        (ax, hearth_y, -az),
        (-ax, hearth_y, -az),
        apron_h,
        courses=3,
        depth=apron_t,
        color=pal.brick_a,
        shades=brick_shades,
        block_length=(0.17, 0.23),
        joint=0.008,
        bond="running",
        texture=brick_tex,
        seed=seed + 45,
        name="brick_back",
    )
    firebox_back = (
        mw.box(0.42, 0.23, 0.14, color=pal.soot, name="firebox_back")
        .place("bottom", at=mw.Point(0.0, hearth_y, az - 0.04))
    )
    bricks = mw.group(
        "brick_courses", brick_front, brick_lintel, brick_left, brick_right, brick_back, firebox_back
    )

    # 4. Stained lime-plaster lathe dome rising smoothly above the brick surround.
    dome_profile = [
        (0.45, 0.00),
        (0.44, 0.18),
        (0.39, 0.36),
        (0.30, 0.52),
        (0.17, 0.65),
        (0.00, 0.72),
    ]
    dome = (
        mw.lathe(dome_profile, sides=12, color=pal.plaster, name="plaster_dome")
        .place("bottom", at=mw.Point(0.0, hearth_y + 0.04, -0.05))
        .texture("plaster", scale=0.5, strength=1.0, accent=pal.stain, seed=seed + 50)
    )

    # 5. Brushed iron chimney flue with collar band and rain cap.
    flue = (
        mw.cylinder(0.072, 0.56, sides=10, color=pal.iron, name="flue_pipe")
        .place("bottom", at=mw.Point(0.0, brick_lintel.at("top").y - 0.02, az - 0.01))
        .texture("metal", scale=0.5, strength=0.95, accent=pal.rust, seed=seed + 60)
    )
    flue_collar = flue.band(0.02, 0.08, thickness=0.014, color=pal.iron, name="flue_collar").texture(
        "metal", scale=0.5, strength=0.95, accent=pal.rust, seed=seed + 60
    )
    flue_cap = (
        mw.lathe([(0.125, 0.0), (0.0, 0.065)], sides=10, color=pal.iron, name="flue_cap")
        .place("bottom", at=flue.at("top").move(up=0.055))
        .texture("metal", scale=0.5, strength=0.95, accent=pal.rust, seed=seed + 60)
    )
    strut_l = mw.rod(
        flue.at("top_left").move(down=0.01, right=0.015),
        flue_cap.at("bottom_left").move(right=0.03),
        0.008,
        sides=4,
        color=pal.iron,
        name="flue_strut_left",
    )
    strut_r = strut_l.mirrored("left", at=mw.Point(0.0, 0.0, flue.at("center").z))
    chimney = mw.group("chimney", flue, flue_collar, flue_cap, strut_l, strut_r)

    return mw.asset(
        "brick_oven",
        stone_base,
        firewood,
        hearth,
        bricks,
        dome,
        chimney,
        budget=4000,
        palette=pal,
    )
