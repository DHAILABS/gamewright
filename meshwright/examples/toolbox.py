"""Steel toolbox with worn red paint, brass latches, and leather handle on a weathered oak crate."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "toolbox_red": "#9e2b24",
            "crate_wood": "#877c6e",
            "leather_brown": "#6c4126",
        }
    )

    # Layered physically based materials
    mat_crate = mw.material("weathered_wood", tint=pal.crate_wood, wear=0.30, grime=0.45, seed=seed)
    mat_crate_iron = mw.material("cast_iron", coating="rust", wear=0.35, grime=0.40, seed=seed)
    mat_red_steel = mw.material(
        "steel",
        coating="paint",
        coating_tint=pal.toolbox_red,
        wear=0.45,
        grime=0.22,
        seed=seed,
    )
    mat_steel_bare = mw.material("steel", wear=0.40, grime=0.18, seed=seed)
    mat_brass = mw.material("brass", wear=0.60, grime=0.15, seed=seed)
    mat_leather = mw.material("leather", tint=pal.leather_brown, wear=0.38, grime=0.18, seed=seed)

    # --- 1. Weathered oak crate (0.72 x 0.36 x 0.44 m), grounded at y = 0 ---
    cw, ch, cd = 0.72, 0.36, 0.44
    post_t = 0.044
    slat_t = 0.018
    slat_h = 0.095
    slat_gap = 0.014

    # Four corner posts (mirrored so all 4 share atlas charts)
    post_fl = mw.box(post_t, ch, post_t, material=mat_crate, bevel=0.003, name="post_front_left").place(
        "bottom_front_left", at=mw.Point(cw * 0.5 - slat_t, 0.0, cd * 0.5 - slat_t)
    )
    post_fr = post_fl.mirrored("left", name="post_front_right")
    posts_front = mw.group("posts_front", post_fl, post_fr)
    posts_back = posts_front.mirrored("front", name="posts_back")

    # Bottom and top solid deck planks
    deck_bottom = mw.box(cw - 2 * slat_t, 0.022, cd - 2 * slat_t, material=mat_crate, name="crate_bottom").place(
        "bottom", at=mw.ORIGIN
    )
    top_plank_w = (cd - 0.016) / 3.0
    top_plank = mw.box(cw, 0.022, top_plank_w, material=mat_crate, bevel=0.002, name="crate_top_plank").place(
        "bottom_back", at=mw.Point(0.0, ch - 0.022, -cd * 0.5)
    )
    crate_top = top_plank.repeat(3, toward="front", spacing=top_plank_w + 0.008, name="crate_top")

    # Horizontal side slats (front, back, left, right)
    front_slat = mw.box(cw, slat_h, slat_t, material=mat_crate, bevel=0.002, name="front_slat").place(
        "bottom_front", at=mw.Point(0.0, 0.012, cd * 0.5)
    )
    front_slats = front_slat.repeat(3, toward="up", spacing=slat_h + slat_gap, name="front_slats")
    back_slats = front_slats.mirrored("front", name="back_slats")

    left_slat = mw.box(slat_t, slat_h, cd - 2 * slat_t, material=mat_crate, bevel=0.002, name="left_slat").place(
        "bottom_left", at=mw.Point(cw * 0.5, 0.012, 0.0)
    )
    left_slats = left_slat.repeat(3, toward="up", spacing=slat_h + slat_gap, name="left_slats")
    right_slats = left_slats.mirrored("left", name="right_slats")

    # Corner iron straps reinforcing the crate
    strap_h = 0.030
    strap_t = 0.005
    strap_fl = mw.box(0.09, strap_h, strap_t, material=mat_crate_iron, name="strap_front_left").place(
        "top_front_left", at=mw.Point(cw * 0.5, ch - 0.002, cd * 0.5 + strap_t)
    )
    strap_fr = strap_fl.mirrored("left", name="strap_front_right")
    straps_front = mw.group("straps_front", strap_fl, strap_fr)
    straps_back = straps_front.mirrored("front", name="straps_back")

    crate = mw.group(
        "crate",
        posts_front,
        posts_back,
        deck_bottom,
        crate_top,
        front_slats,
        back_slats,
        left_slats,
        right_slats,
        straps_front,
        straps_back,
    )

    # --- 2. Steel toolbox resting squarely on the crate (0.48 x 0.22 x 0.23 m) ---
    tw, th_body, th_lid, td = 0.48, 0.145, 0.068, 0.23
    crate_top_y = crate.at("top").y
    yaw_deg = rng.jitter(6.0, 4.0)

    # Lower steel chest body (bevelled box)
    tb_body = mw.box(tw, th_body, td, material=mat_red_steel, bevel=0.006, name="toolbox_body").place(
        "bottom", at=mw.Point(0.0, crate_top_y, 0.0)
    )

    # Rim flange lip around top of body
    rim_front = mw.box(tw + 0.010, 0.014, 0.010, material=mat_red_steel, bevel=0.002, name="rim_front").place(
        "top_front", at=tb_body.at("top_front").move(front=0.005)
    )
    rim_back = rim_front.mirrored("front", at=tb_body.at("center"), name="rim_back")
    rim_left = mw.box(0.010, 0.014, td, material=mat_red_steel, bevel=0.002, name="rim_left").place(
        "top_left", at=tb_body.at("top_left").move(left=0.005)
    )
    rim_right = rim_left.mirrored("left", at=tb_body.at("center"), name="rim_right")

    # Side recessed steel carrying loops (mirrored)
    side_plate_l = mw.box(0.006, 0.042, 0.066, material=mat_steel_bare, bevel=0.001, name="side_plate_left").place(
        "right", at=tb_body.at("left").move(up=0.01)
    )
    side_plate_r = side_plate_l.mirrored("left", at=tb_body.at("center"), name="side_plate_right")

    # Tapered bevelled hinged lid
    lid_shell = mw.box(
        tw + 0.008,
        th_lid,
        td + 0.008,
        material=mat_red_steel,
        taper=(0.90, 0.80),
        bevel=0.004,
        name="lid_shell",
    ).place("bottom", at=tb_body.at("top"))

    # Brass latches on front (two mirrored latches spanning body & lid seam)
    latch_x = 0.145
    latch_base_l = mw.box(0.036, 0.046, 0.010, material=mat_brass, bevel=0.002, name="latch_base_left").place(
        "back", at=mw.Point(latch_x, tb_body.at("top").y - 0.016, td * 0.5)
    )
    latch_clasp_l = mw.box(0.024, 0.030, 0.012, material=mat_brass, bevel=0.002, name="latch_clasp_left").place(
        "back", at=latch_base_l.at("front").move(up=0.008)
    )
    latch_l = mw.group("latch_left", latch_base_l, latch_clasp_l)
    latch_r = latch_l.mirrored("left", at=tb_body.at("center"), name="latch_right")

    # Brass lid-side latch keepers (move with the hinged lid!)
    keeper_l = mw.box(0.032, 0.020, 0.009, material=mat_brass, bevel=0.002, name="keeper_left").place(
        "back", at=mw.Point(latch_x, lid_shell.at("bottom").y + 0.014, td * 0.5 + 0.002)
    )
    keeper_r = keeper_l.mirrored("left", at=tb_body.at("center"), name="keeper_right")

    # Brass rear hinge barrels (two mirrored barrels along back seam)
    hinge_l = (
        mw.cylinder(0.007, 0.048, sides=12, material=mat_brass, name="hinge_left")
        .smooth()
        .turn(90, about="front")
        .place("front", at=mw.Point(0.14, tb_body.at("top").y, -td * 0.5 - 0.002))
    )
    hinge_r = hinge_l.mirrored("left", at=tb_body.at("center"), name="hinge_right")

    # Brass handle mounts & stitched leather top handle (attached to lid)
    lid_top = lid_shell.at("top")
    bracket_l = mw.box(0.026, 0.022, 0.034, material=mat_brass, bevel=0.003, name="handle_bracket_left").place(
        "bottom", at=lid_top.move(left=0.095, down=0.002)
    )
    bracket_r = bracket_l.mirrored("left", at=lid_top, name="handle_bracket_right")
    pin_l = (
        mw.cylinder(0.005, 0.038, sides=10, material=mat_brass, name="handle_pin_left")
        .smooth()
        .turn(90, about="left")
        .place("center", at=bracket_l.at("top").move(down=0.006))
    )
    pin_r = pin_l.mirrored("left", at=lid_top, name="handle_pin_right")

    # Curved leather strap handle swept along a smooth arch between the two brass brackets
    handle_path = mw.path(
        bracket_l.at("top").move(down=0.006),
        bracket_l.at("top").move(up=0.032, right=0.018),
        lid_top.move(up=0.052),
        bracket_r.at("top").move(up=0.032, left=0.018),
        bracket_r.at("top").move(down=0.006),
    )
    leather_handle = mw.sweep(
        mw.rect(0.026, 0.011, round=0.004),
        handle_path,
        material=mat_leather,
        name="leather_handle",
    ).smooth()

    # Brass metal ferrules clamping the leather strap ends
    ferrule_l = mw.box(0.016, 0.018, 0.030, material=mat_brass, bevel=0.002, name="ferrule_left").place(
        "bottom", at=bracket_l.at("top").move(down=0.004)
    )
    ferrule_r = ferrule_l.mirrored("left", at=lid_top, name="ferrule_right")

    lid_group = mw.group(
        "toolbox_lid",
        lid_shell,
        keeper_l,
        keeper_r,
        bracket_l,
        bracket_r,
        pin_l,
        pin_r,
        ferrule_l,
        ferrule_r,
        leather_handle,
    ).hinge(at=tb_body.at("top_back"), about="right", max=92.0)

    toolbox = mw.group(
        "toolbox",
        tb_body,
        rim_front,
        rim_back,
        rim_left,
        rim_right,
        side_plate_l,
        side_plate_r,
        latch_l,
        latch_r,
        hinge_l,
        hinge_r,
        lid_group,
    ).turn(yaw_deg, about="up", around=tb_body.at("bottom"))

    return mw.asset(
        "toolbox",
        crate,
        toolbox,
        palette=pal,
        budget=6000,
        detail="medium",
        style="realistic",
    )
