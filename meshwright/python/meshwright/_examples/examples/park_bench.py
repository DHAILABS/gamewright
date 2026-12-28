"""Park bench: weathered oak slats on cast-iron ends with crevice rust, ground grime, and a brass plaque."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "aged_oak": "#867b6c",
        }
    )

    mat_iron = mw.material("cast_iron", coating="rust", wear=0.35, grime=0.60, seed=seed)
    mat_oak = mw.material("weathered_wood", tint=pal.aged_oak, wear=0.32, grime=0.28, seed=seed)
    mat_brass = mw.material("brass", wear=0.55, grime=0.14, seed=seed)

    bench_w = 1.50
    frame_x = 0.62  # iron ends sit slightly inset under the 1.50 m slats
    seat_h = 0.43
    back_top_h = 0.84

    # --- 1. Cast-iron left end frame (mirrored to form right end, sharing atlas charts) ---
    # Foot pads grounded cleanly on y = 0
    foot_front = mw.box(0.056, 0.018, 0.082, material=mat_iron, bevel=0.004, name="foot_front_left").place(
        "bottom", at=mw.Point(frame_x, 0.0, 0.22)
    )
    foot_back = mw.box(0.056, 0.018, 0.082, material=mat_iron, bevel=0.004, name="foot_back_left").place(
        "bottom", at=mw.Point(frame_x, 0.0, -0.25)
    )

    # Front leg rising into an armrest curve
    front_leg_path = mw.path(
        mw.Point(frame_x, 0.012, 0.22),
        mw.Point(frame_x, 0.21, 0.20),
        mw.Point(frame_x, seat_h, 0.19),
        mw.Point(frame_x, 0.60, 0.19),
        mw.Point(frame_x, 0.635, 0.13),
        mw.Point(frame_x, 0.635, -0.14),
        mw.Point(frame_x, 0.615, -0.215),
    )
    front_leg_arm = mw.sweep(
        mw.rect(0.034, 0.036, round=0.008),
        front_leg_path,
        material=mat_iron,
        name="front_leg_arm_left",
    ).smooth()

    # Back leg sweeping upward into angled backrest support
    back_leg_path = mw.path(
        mw.Point(frame_x, 0.012, -0.25),
        mw.Point(frame_x, 0.22, -0.20),
        mw.Point(frame_x, seat_h, -0.175),
        mw.Point(frame_x, 0.62, -0.215),
        mw.Point(frame_x, back_top_h, -0.265),
    )
    back_leg_post = mw.sweep(
        mw.rect(0.034, 0.038, round=0.008),
        back_leg_path,
        material=mat_iron,
        name="back_leg_post_left",
    ).smooth()

    # Seat cradle bar joining front leg and back leg
    seat_rail_path = mw.path(
        mw.Point(frame_x, seat_h - 0.015, 0.235),
        mw.Point(frame_x, seat_h - 0.004, 0.08),
        mw.Point(frame_x, seat_h - 0.018, -0.06),
        mw.Point(frame_x, seat_h - 0.010, -0.18),
    )
    seat_rail = mw.sweep(
        mw.rect(0.034, 0.032, round=0.006),
        seat_rail_path,
        material=mat_iron,
        name="seat_rail_left",
    ).smooth()

    # Lower iron tie bar & decorative cast medallion ring between the legs
    lower_tie = mw.rod(
        mw.Point(frame_x, 0.16, 0.20),
        mw.Point(frame_x, 0.16, -0.21),
        0.014,
        sides=12,
        material=mat_iron,
        name="lower_tie_left",
    ).smooth()
    medallion_ring = mw.tube(
        mw.ring(mw.Point(frame_x, 0.288, 0.0), 0.122, about="left"),
        0.013,
        sides=10,
        material=mat_iron,
        name="medallion_ring_left",
    ).smooth()
    # Decorative horizontal iron crossbar spanning the medallion ring between front and back legs
    ring_crossbar = mw.rod(
        mw.Point(frame_x, 0.288, 0.195),
        mw.Point(frame_x, 0.288, -0.190),
        0.012,
        sides=10,
        material=mat_iron,
        name="ring_crossbar_left",
    ).smooth()

    end_left = mw.group(
        "end_frame_left",
        foot_front,
        foot_back,
        front_leg_arm,
        back_leg_post,
        seat_rail,
        lower_tie,
        medallion_ring,
        ring_crossbar,
    )
    end_right = end_left.mirrored("left", name="end_frame_right")

    # Under-seat cast-iron cross-brace rods tying the two end frames together
    under_brace_l = mw.rod(
        mw.Point(frame_x, 0.16, -0.12),
        mw.Point(0.0, seat_h - 0.012, -0.02),
        0.011,
        sides=10,
        material=mat_iron,
        name="under_brace_left",
    ).smooth()
    under_brace_r = under_brace_l.mirrored("left", name="under_brace_right")
    center_strap = mw.box(0.030, 0.016, 0.39, material=mat_iron, bevel=0.003, name="center_strap").place(
        "top", at=mw.Point(0.0, seat_h + 0.004, 0.02)
    )

    # --- 2. Weathered oak seat slats (5 slats) & backrest slats (3 slats) ---
    seat_slat_specs = [
        (0.215, seat_h + 0.002, -8.0),
        (0.125, seat_h + 0.010, -2.0),
        (0.035, seat_h + 0.006, 2.0),
        (-0.055, seat_h + 0.000, 4.0),
        (-0.145, seat_h + 0.003, 5.0),
    ]
    seat_slats = []
    for i, (z_pos, y_pos, tilt) in enumerate(seat_slat_specs, start=1):
        slat = (
            mw.box(bench_w, 0.026, 0.074, material=mat_oak, bevel=0.005, name=f"seat_slat_{i}")
            .turn(tilt, about="left")
            .place("bottom", at=mw.Point(0.0, y_pos - 0.012, z_pos))
        )
        seat_slats.append(slat)

    # Backrest slats angled along the back posts (~13 deg recline)
    back_slat_specs = [
        (0.555, -0.195),
        (0.675, -0.222),
        (0.795, -0.248),
    ]
    back_slats = []
    for i, (y_pos, z_pos) in enumerate(back_slat_specs, start=1):
        slat = (
            mw.box(bench_w, 0.092, 0.026, material=mat_oak, bevel=0.005, name=f"back_slat_{i}")
            .turn(-13.0, about="left")
            .place("center", at=mw.Point(0.0, y_pos, z_pos))
        )
        back_slats.append(slat)

    # Carriage bolt heads where slats fasten to the iron end frames (mirrored pairs)
    bolts = []
    for i, (z_pos, y_pos, _) in enumerate(seat_slat_specs, start=1):
        b_l = mw.cylinder(0.008, 0.008, sides=10, material=mat_iron, name=f"seat_bolt_{i}_left").smooth().place(
            "bottom", at=mw.Point(frame_x, y_pos + 0.013, z_pos)
        )
        b_r = b_l.mirrored("left", name=f"seat_bolt_{i}_right")
        bolts.extend([b_l, b_r])
    for i, (y_pos, z_pos) in enumerate(back_slat_specs, start=1):
        b_l = (
            mw.cylinder(0.008, 0.008, sides=10, material=mat_iron, name=f"back_bolt_{i}_left")
            .smooth()
            .turn(77.0, about="left")
            .place("center", at=mw.Point(frame_x, y_pos, z_pos + 0.014))
        )
        b_r = b_l.mirrored("left", name=f"back_bolt_{i}_right")
        bolts.extend([b_l, b_r])

    # --- 3. Brass dedication plaque on the top backrest rail ---
    top_rail = back_slats[-1]
    plaque_plate = (
        mw.box(0.24, 0.062, 0.009, material=mat_brass, bevel=0.002, name="brass_plaque")
        .turn(-13.0, about="left")
        .place("center", at=top_rail.at("center").move(front=0.015, up=0.003))
    )
    # Four brass rivets slightly embedded into the tilted plaque so they touch cleanly & catch highlights
    rivet_fl = (
        mw.cylinder(0.0045, 0.008, sides=8, material=mat_brass, name="plaque_rivet_top_left")
        .smooth()
        .turn(77.0, about="left")
        .place("center", at=plaque_plate.at("center").move(left=0.102, up=0.019, back=0.001))
    )
    rivet_fr = rivet_fl.mirrored("left", name="plaque_rivet_top_right")
    rivet_bl = (
        mw.cylinder(0.0045, 0.008, sides=8, material=mat_brass, name="plaque_rivet_bot_left")
        .smooth()
        .turn(77.0, about="left")
        .place("center", at=plaque_plate.at("center").move(left=0.102, down=0.019, front=0.007))
    )
    rivet_br = rivet_bl.mirrored("left", name="plaque_rivet_bot_right")
    plaque = mw.group("plaque", plaque_plate, rivet_fl, rivet_fr, rivet_bl, rivet_br)

    return mw.asset(
        "park_bench",
        end_left,
        end_right,
        mw.group("bracing", under_brace_l, under_brace_r, center_strap),
        mw.group("seat_slats", seat_slats),
        mw.group("back_slats", back_slats),
        mw.group("fasteners", bolts),
        plaque,
        palette=pal,
        budget=8000,
        detail="medium",
        style="realistic",
    )
