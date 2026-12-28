"""Weathered oak maritime sea chest with forged iron bands, canvas liner, and painted guild emblem."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "oak_base": "#7a5d42",
            "canvas_liner": "#cbb391",
            "forged_iron": "#2b2e33",
            "aged_brass": "#a88743",
        }
    )

    # Image-backed weathered oak planks (realistic, worn varnish, grime) and woven canvas liner
    mat_oak = mw.material(
        mw.image("oak_planks", size=0.85, kind="wood"),
        coating="varnish",
        wear=0.38,
        grime=0.28,
        seed=seed,
    )
    mat_canvas = mw.material(
        mw.image("canvas_cloth", size=0.55, kind="fabric"),
        wear=0.14,
        grime=0.20,
        seed=seed,
    )
    mat_iron = mw.material("cast_iron", coating="blacking", wear=0.38, grime=0.34, seed=seed)
    mat_brass = mw.material("brass", wear=0.52, grime=0.24, seed=seed)

    # Overall proportions: 0.90 m wide x 0.48 m tall x 0.50 m deep, grounded at y = 0
    w = 0.90 + rng.jitter(0.0, 0.01)
    d = 0.50
    skid_h = 0.028
    body_h = 0.365
    wall_t = 0.026
    lid_skirt_h = 0.042
    lid_slab_h = 0.036

    # --- 1. Oak bottom skids & plinth base (grounded at y = 0) ---
    skid_l = mw.box(0.068, skid_h, d + 0.012, material=mat_oak, bevel=0.004, name="skid_left").place(
        "bottom_left", at=mw.Point(w * 0.5 - 0.035, 0.0, 0.0)
    )
    skid_r = skid_l.mirrored("left", name="skid_right")

    plinth_h = 0.032
    plinth = mw.box(w + 0.022, plinth_h, d + 0.022, material=mat_oak, bevel=0.004, name="base_plinth").place(
        "bottom", at=mw.Point(0.0, skid_h, 0.0)
    )
    body_y0 = skid_h + plinth_h

    # --- 2. Planked chest walls (hollow interior lined with canvas sailcloth) ---
    plank_n = 3
    plank_gap = 0.002
    plank_h = (body_h - plank_gap * (plank_n - 1)) / plank_n

    front_plank = mw.box(w, plank_h, wall_t, material=mat_oak, bevel=0.003, name="front_plank").place(
        "bottom_front", at=mw.Point(0.0, body_y0, d * 0.5)
    )
    front_wall = front_plank.repeat(plank_n, toward="up", spacing=plank_h + plank_gap, name="front_wall")
    back_wall = front_wall.mirrored("front", name="back_wall")

    side_plank = mw.box(wall_t, plank_h, d - 2 * wall_t, material=mat_oak, bevel=0.003, name="left_plank").place(
        "bottom_left", at=mw.Point(w * 0.5, body_y0, 0.0)
    )
    left_wall = side_plank.repeat(plank_n, toward="up", spacing=plank_h + plank_gap, name="left_wall")
    right_wall = left_wall.mirrored("left", name="right_wall")

    # Inner woven canvas lining (visible when the hinged lid opens)
    inner_w = w - 2 * wall_t - 0.004
    inner_d = d - 2 * wall_t - 0.004
    liner_floor = mw.box(inner_w, 0.012, inner_d, material=mat_canvas, name="liner_floor").place(
        "bottom", at=mw.Point(0.0, body_y0, 0.0)
    )
    liner_front = mw.box(inner_w, body_h - 0.025, 0.006, material=mat_canvas, name="liner_front").place(
        "bottom_front", at=mw.Point(0.0, body_y0 + 0.012, inner_d * 0.5)
    )
    liner_back = liner_front.mirrored("front", name="liner_back")
    liner_left = mw.box(0.006, body_h - 0.025, inner_d - 0.012, material=mat_canvas, name="liner_left").place(
        "bottom_left", at=mw.Point(inner_w * 0.5, body_y0 + 0.012, 0.0)
    )
    liner_right = liner_left.mirrored("left", name="liner_right")
    canvas_liner = mw.group("canvas_liner", liner_floor, liner_front, liner_back, liner_left, liner_right)

    # --- 3. Forged iron bands, corner brackets, rivets, lockplate & side handles ---
    band_w = 0.044
    band_t = 0.007
    band_x = w * 0.30
    body_top_y = body_y0 + body_h

    # Vertical iron belly bands on front & back (aligned with lid straps)
    fband_l = mw.box(band_w, body_h + 0.008, band_t, material=mat_iron, bevel=0.0015, name="front_band_left").place(
        "bottom_back", at=mw.Point(band_x, body_y0 - 0.004, d * 0.5)
    )
    fband_r = fband_l.mirrored("left", name="front_band_right")
    front_bands = mw.group("front_bands", fband_l, fband_r)
    back_bands = front_bands.mirrored("front", name="back_bands")

    # Iron rivets along the front & back bands
    rivet_fl = (
        mw.cylinder(0.006, 0.005, sides=8, material=mat_iron, name="rivet_fl")
        .smooth()
        .turn(90, about="left")
        .place("back", at=mw.Point(band_x, body_y0 + 0.055, d * 0.5 + band_t))
    )
    rivets_fl = rivet_fl.repeat(3, toward="up", spacing=0.125, name="rivets_fl")
    rivets_fr = (
        mw.cylinder(0.006, 0.005, sides=8, material=mat_iron, name="rivet_fr")
        .smooth()
        .turn(90, about="left")
        .place("back", at=mw.Point(-band_x, body_y0 + 0.055, d * 0.5 + band_t))
        .repeat(3, toward="up", spacing=0.125, name="rivets_fr")
    )
    front_rivets = mw.group("front_rivets", rivets_fl, rivets_fr)
    back_rivets = front_rivets.mirrored("front", name="back_rivets")

    # Heavy corner iron L-brackets at bottom & top corners of the body
    corner_h = 0.042
    corner_tfl_f = mw.box(0.082, corner_h, band_t, material=mat_iron, bevel=0.0015, name="corner_tfl_f").place(
        "top_front_left", at=mw.Point(w * 0.5 + band_t, body_top_y - 0.012, d * 0.5 + band_t)
    )
    corner_tfl_s = mw.box(band_t, corner_h, 0.082, material=mat_iron, bevel=0.0015, name="corner_tfl_s").place(
        "top_front_left", at=mw.Point(w * 0.5 + band_t, body_top_y - 0.012, d * 0.5 + band_t)
    )
    corner_bfl_f = mw.box(0.082, corner_h, band_t, material=mat_iron, bevel=0.0015, name="corner_bfl_f").place(
        "bottom_front_left", at=mw.Point(w * 0.5 + band_t, body_y0 + 0.012, d * 0.5 + band_t)
    )
    corner_bfl_s = mw.box(band_t, corner_h, 0.082, material=mat_iron, bevel=0.0015, name="corner_bfl_s").place(
        "bottom_front_left", at=mw.Point(w * 0.5 + band_t, body_y0 + 0.012, d * 0.5 + band_t)
    )
    corners_fl = mw.group("corners_fl", corner_tfl_f, corner_tfl_s, corner_bfl_f, corner_bfl_s)
    corners_fr = mw.group(
        "corners_fr",
        corner_tfl_f.mirrored("left", name="corner_tfr_f"),
        corner_tfl_s.mirrored("left", name="corner_tfr_s"),
        corner_bfl_f.mirrored("left", name="corner_bfr_f"),
        corner_bfl_s.mirrored("left", name="corner_bfr_s"),
    )
    corners_front = mw.group("corners_front", corners_fl, corners_fr)
    corners_back = corners_front.mirrored("front", name="corners_back")

    # Front lockplate escutcheon + brass keyhole plate + iron staple
    lock_plate = mw.box(0.095, 0.110, 0.008, material=mat_iron, bevel=0.002, name="lock_plate").place(
        "top_back", at=mw.Point(0.0, body_top_y - 0.006, d * 0.5)
    )
    keyhole_boss = mw.box(0.024, 0.044, 0.006, material=mat_brass, bevel=0.0015, name="keyhole_boss").place(
        "back", at=lock_plate.at("front").move(down=0.012)
    )
    lock_staple = mw.box(0.026, 0.020, 0.016, material=mat_iron, bevel=0.002, name="lock_staple").place(
        "back", at=lock_plate.at("front").move(up=0.024)
    )

    # Forged iron carrying handles on left & right ends
    handle_y = body_y0 + body_h * 0.56
    hplate_l = mw.box(0.008, 0.056, 0.155, material=mat_iron, bevel=0.002, name="handle_plate_left").place(
        "right", at=mw.Point(w * 0.5, handle_y, 0.0)
    )
    hloop_l_f = mw.box(0.020, 0.022, 0.022, material=mat_iron, bevel=0.002, name="handle_mount_lf").place(
        "right", at=hplate_l.at("left").move(front=0.048)
    )
    hloop_l_b = hloop_l_f.mirrored("front", at=hplate_l.at("center"), name="handle_mount_lb")
    bail_path_l = mw.path(
        hloop_l_f.at("center"),
        hloop_l_f.at("center").move(left=0.014, down=0.012),
        hloop_l_f.at("center").move(left=0.024, down=0.028),
        hloop_l_f.at("center").move(left=0.028, down=0.042, back=0.016),
        hplate_l.at("left").move(left=0.030, down=0.048),
        hloop_l_b.at("center").move(left=0.028, down=0.042, front=0.016),
        hloop_l_b.at("center").move(left=0.024, down=0.028),
        hloop_l_b.at("center").move(left=0.014, down=0.012),
        hloop_l_b.at("center"),
    )
    bail_l = mw.sweep(mw.circle(0.0075, sides=14), bail_path_l, material=mat_iron, name="handle_bail_left").smooth()
    side_handle_l = mw.group("side_handle_left", hplate_l, hloop_l_f, hloop_l_b, bail_l)
    side_handle_r = side_handle_l.mirrored("left", name="side_handle_right")

    # Rear forged iron hinge knuckles
    hinge_l = (
        mw.cylinder(0.010, 0.052, sides=12, material=mat_iron, name="hinge_left")
        .smooth()
        .turn(90, about="front")
        .place("front", at=mw.Point(band_x, body_top_y, -d * 0.5 - 0.004))
    )
    hinge_r = hinge_l.mirrored("left", name="hinge_right")

    chest_body = mw.group(
        "chest_body",
        skid_l,
        skid_r,
        plinth,
        front_wall,
        back_wall,
        left_wall,
        right_wall,
        canvas_liner,
        front_bands,
        back_bands,
        front_rivets,
        back_rivets,
        corners_front,
        corners_back,
        lock_plate,
        keyhole_boss,
        lock_staple,
        side_handle_l,
        side_handle_r,
        hinge_l,
        hinge_r,
    )

    # --- 4. Hinged oak lid with iron straps, hasp, and worn painted guild emblem decal ---
    lid_w = w + 0.016
    lid_d = d + 0.016
    lid_skirt = mw.box(lid_w, lid_skirt_h, lid_d, material=mat_oak, bevel=0.003, name="lid_skirt").place(
        "bottom", at=mw.Point(0.0, body_top_y, 0.0)
    )
    lid_top = (
        mw.box(
            lid_w + 0.008,
            lid_slab_h,
            lid_d + 0.008,
            material=mat_oak,
            taper=(0.96, 0.94),
            bevel=0.006,
            name="lid_top",
        )
        .place("bottom", at=lid_skirt.at("top"))
        .decal(
            mw.image("guild_emblem"),
            on="top",
            at=(0.0, 0.0),
            size=0.31,
            layer="paint",
            key="white",
        )
    )

    # Iron straps running over the lid, aligned with front/back body bands
    lid_top_y = lid_top.at("top").y
    lstrap_top_l = mw.box(
        band_w, band_t, lid_d * 0.94 + 0.006, material=mat_iron, bevel=0.0015, name="lid_strap_top_left"
    ).place("bottom", at=mw.Point(band_x, lid_top_y - 0.001, 0.0))
    lstrap_top_r = lstrap_top_l.mirrored("left", name="lid_strap_top_right")

    lstrap_front_l = mw.box(
        band_w, lid_skirt_h + lid_slab_h * 0.72, band_t, material=mat_iron, bevel=0.0015, name="lid_strap_front_left"
    ).place("bottom_back", at=mw.Point(band_x, body_top_y + 0.002, lid_d * 0.5))
    lstrap_front_r = lstrap_front_l.mirrored("left", name="lid_strap_front_right")
    lstrap_fronts = mw.group("lid_strap_fronts", lstrap_front_l, lstrap_front_r)
    lstrap_backs = lstrap_fronts.mirrored("front", name="lid_strap_backs")

    # Hinged front iron hasp hanging from the lid over the lock staple
    hasp_top = mw.box(0.044, 0.034, 0.008, material=mat_iron, bevel=0.0015, name="hasp_mount").place(
        "bottom_back", at=mw.Point(0.0, body_top_y + 0.004, lid_d * 0.5)
    )
    hasp_tongue = mw.box(0.036, 0.068, 0.008, material=mat_iron, bevel=0.0015, name="hasp_tongue").place(
        "top_back", at=mw.Point(0.0, body_top_y + 0.012, lid_d * 0.5 + 0.003)
    )

    lid_group = mw.group(
        "chest_lid",
        lid_skirt,
        lid_top,
        lstrap_top_l,
        lstrap_top_r,
        lstrap_fronts,
        lstrap_backs,
        hasp_top,
        hasp_tongue,
    ).hinge(at=mw.Point(0.0, body_top_y, -d * 0.5 - 0.004), about="right", max=84.0)

    return mw.asset(
        "sea_chest",
        chest_body,
        lid_group,
        palette=pal,
        budget=8000,
        detail="medium",
        style="realistic",
    )
