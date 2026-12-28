"""Lacquered wooden display case with clear glass sides, a brass cut-out grille panel, and an interior ceramic vessel."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "mahogany": "#5a2718",
            "velvet_burgundy": "#5c1f28",
            "jade_glaze": "#4c8a72",
        }
    )

    mat_lacquer_wood = mw.material(
        "oak",
        tint=pal.mahogany,
        coating="lacquer",
        wear=0.04,
        grime=0.04,
        seed=seed,
    )
    mat_brass = mw.material("brass", wear=0.35, grime=0.10, seed=seed)
    mat_brass_grille = mw.material(
        "brass",
        wear=0.26,
        grime=0.08,
        cutout="grille",
        scale=1.10,
        seed=seed,
    )
    mat_glass = mw.material("glass", clarity=0.92, seed=seed)
    mat_velvet = mw.material("linen", tint=pal.velvet_burgundy, wear=0.06, grime=0.04, seed=seed)
    mat_jade = mw.material("glazed_ceramic", tint=pal.jade_glaze, wear=0.05, seed=seed)

    # Outer case dimensions: 0.44 m wide x 0.44 m tall x 0.32 m deep
    case_w, case_d = 0.44, 0.32
    foot_h = 0.016
    base_h = 0.048
    post_w = 0.026
    post_h = 0.335
    top_h = 0.028
    glass_t = 0.005  # 5 mm glass (>= 2 mm minimum)

    # --- 1. Four brass corner feet grounded on y = 0 ---
    foot_fl = mw.box(0.036, foot_h, 0.036, material=mat_brass, bevel=0.003, name="foot_front_left").place(
        "bottom_front_left", at=mw.Point(case_w * 0.5 - 0.012, 0.0, case_d * 0.5 - 0.012)
    )
    foot_fr = foot_fl.mirrored("left", name="foot_front_right")
    feet_front = mw.group("feet_front", foot_fl, foot_fr)
    feet_back = feet_front.mirrored("front", name="feet_back")

    # --- 2. Lacquered mahogany base plinth & upper molding ---
    base_plinth = mw.box(
        case_w, base_h, case_d, material=mat_lacquer_wood, bevel=0.005, name="base_plinth"
    ).place("bottom", at=mw.Point(0.0, foot_h, 0.0))
    base_top_y = base_plinth.at("top").y

    inner_floor = mw.box(
        case_w - 2 * post_w,
        0.012,
        case_d - 2 * post_w,
        material=mat_velvet,
        bevel=0.002,
        name="velvet_floor",
    ).place("bottom", at=mw.Point(0.0, base_top_y, 0.0))

    # --- 3. Four lacquered corner posts + top frame rails ---
    post_x = case_w * 0.5 - post_w * 0.5 - 0.008
    post_z = case_d * 0.5 - post_w * 0.5 - 0.008
    post_fl = mw.box(
        post_w, post_h, post_w, material=mat_lacquer_wood, bevel=0.003, name="post_front_left"
    ).place("bottom", at=mw.Point(post_x, base_top_y, post_z))
    post_fr = post_fl.mirrored("left", name="post_front_right")
    posts_front = mw.group("posts_front", post_fl, post_fr)
    posts_back = posts_front.mirrored("front", name="posts_back")
    posts_top_y = post_fl.at("top").y

    # Top lacquered frame rails enclosing a recessed top glass pane
    rail_front = mw.box(
        case_w - 0.006,
        top_h,
        post_w + 0.006,
        material=mat_lacquer_wood,
        bevel=0.004,
        name="top_rail_front",
    ).place("bottom_front", at=mw.Point(0.0, posts_top_y, case_d * 0.5 - 0.003))
    rail_back = rail_front.mirrored("front", name="top_rail_back")

    side_rail_d = case_d - 2 * (post_w + 0.006)
    rail_left = mw.box(
        post_w + 0.006,
        top_h,
        side_rail_d,
        material=mat_lacquer_wood,
        bevel=0.004,
        name="top_rail_left",
    ).place("bottom_left", at=mw.Point(case_w * 0.5 - 0.003, posts_top_y, 0.0))
    rail_right = rail_left.mirrored("left", name="top_rail_right")

    # Small brass clasp plate on front plinth edge
    clasp = mw.box(0.044, 0.022, 0.008, material=mat_brass, bevel=0.002, name="front_clasp").place(
        "back", at=base_plinth.at("front")
    )

    frame_group = mw.group(
        "lacquered_frame",
        feet_front,
        feet_back,
        base_plinth,
        inner_floor,
        posts_front,
        posts_back,
        rail_front,
        rail_back,
        rail_left,
        rail_right,
        clasp,
    )

    # --- 4. Clear glass panes (front, left, right, and top) ---
    span_w = 2 * post_x - post_w + 0.004
    span_d = 2 * post_z - post_w + 0.004
    pane_h = post_h + 0.004

    glass_front = mw.box(span_w, pane_h, glass_t, material=mat_glass, name="glass_front").place(
        "bottom", at=mw.Point(0.0, base_top_y - 0.002, post_z)
    )
    glass_left = mw.box(glass_t, pane_h, span_d, material=mat_glass, name="glass_left").place(
        "bottom", at=mw.Point(post_x, base_top_y - 0.002, 0.0)
    )
    glass_right = glass_left.mirrored("left", name="glass_right")
    glass_top = mw.box(span_w, glass_t, span_d, material=mat_glass, name="glass_top").place(
        "center", at=mw.Point(0.0, posts_top_y + top_h * 0.5, 0.0)
    )

    glazing = mw.group("glazing", glass_front, glass_left, glass_right, glass_top)

    # --- 5. Brass cut-out grille panel forming the ventilated back screen ---
    brass_grille = mw.box(
        span_w, pane_h, 0.004, material=mat_brass_grille, name="brass_grille_panel"
    ).place("bottom", at=mw.Point(0.0, base_top_y - 0.002, -post_z))

    # --- 6. Small curio object held inside: glazed jade amphora with brass foot & collar ---
    riser = mw.box(0.14, 0.022, 0.14, material=mat_lacquer_wood, bevel=0.003, name="display_riser").place(
        "bottom", at=inner_floor.at("top")
    )
    riser_top_y = riser.at("top").y

    vessel_foot = (
        mw.lathe(
            [
                (0.044, 0.0),
                (0.042, 0.008),
                (0.032, 0.018),
                (0.035, 0.024),
            ],
            sides=24,
            material=mat_brass,
            name="vessel_foot",
        )
        .smooth()
        .place("bottom", at=mw.Point(0.0, riser_top_y, 0.0))
    )

    vessel_body = (
        mw.lathe(
            [
                (0.036, 0.0),
                (0.052, 0.026),
                (0.064, 0.062),
                (0.068, 0.100),
                (0.062, 0.136),
                (0.050, 0.162),
                (0.042, 0.178),
            ],
            sides=24,
            wall=0.006,
            material=mat_jade,
            name="jade_vessel",
        )
        .smooth()
        .place("bottom", at=vessel_foot.at("top").move(down=0.002))
    )

    vessel_neck = (
        mw.lathe(
            [
                (0.042, 0.0),
                (0.032, 0.016),
                (0.030, 0.034),
                (0.040, 0.050),
                (0.038, 0.056),
            ],
            sides=24,
            wall=0.005,
            material=mat_jade,
            name="jade_vessel_neck",
        )
        .smooth()
        .place("bottom", at=vessel_body.at("top").move(down=0.002))
    )

    vessel_collar = (
        vessel_neck.band(0.016, 0.032, thickness=0.004, material=mat_brass, name="vessel_collar")
        .smooth()
    )

    handle_path_l = mw.path(
        mw.Point(0.032, vessel_neck.at("bottom").y + 0.024, 0.0),
        mw.Point(0.074, vessel_neck.at("bottom").y + 0.018, 0.0),
        mw.Point(0.084, vessel_body.at("bottom").y + 0.145, 0.0),
        mw.Point(0.062, vessel_body.at("bottom").y + 0.112, 0.0),
    )
    handle_l = mw.tube(
        handle_path_l, 0.0055, sides=10, material=mat_brass, name="vessel_handle_left"
    ).smooth()
    handle_r = handle_l.mirrored("left", name="vessel_handle_right")

    curio = mw.group(
        "curio_object",
        riser,
        vessel_foot,
        vessel_body,
        vessel_neck,
        vessel_collar,
        handle_l,
        handle_r,
    )

    return mw.asset(
        "display_case",
        glazing,
        brass_grille,
        frame_group,
        curio,
        palette=pal,
        budget=4500,
        detail="medium",
        style="realistic",
    )
