"""Cylindrical botanical tea tin with a wrapped printed label and lacquered lid."""

import math

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    pal = mw.palette(
        {
            "lacquer_green": "#1e4228",
            "tin_cream": "#ebe1c7",
            "brass_gold": "#c69e4a",
            "tin_steel": "#b5b8bc",
        }
    )

    mat_tin_body = mw.material(
        "steel",
        coating="enamel",
        coating_tint=pal.tin_cream,
        wear=0.06,
        grime=0.04,
        seed=seed,
    )
    mat_lacquer_lid = mw.material(
        "glazed_ceramic",
        tint=pal.lacquer_green,
        coating="lacquer",
        wear=0.06,
        grime=0.04,
        seed=seed,
    )
    mat_brass = mw.material("brass", wear=0.20, grime=0.06, seed=seed)
    mat_inner_tin = mw.material("steel", tint=pal.tin_steel, wear=0.18, grime=0.05, seed=seed)

    # Classic cylindrical tea caddy (~9.8 cm diameter x 21 cm tall, grounded at y = 0)
    r = 0.049 + rng.jitter(0.0, 0.001)
    foot_h = 0.010
    body_h = 0.146
    collar_h = 0.028
    sides = 36

    # 1. Rolled brass base foot rim (grounded at y = 0)
    foot_profile = [
        (0.0, 0.0),
        (r - 0.002, 0.0),
        (r + 0.0025, 0.0025),
        (r + 0.0025, 0.0075),
        (r, foot_h),
    ]
    foot = (
        mw.lathe(foot_profile, sides=sides, material=mat_brass, name="base_foot")
        .smooth()
        .place("bottom", at=mw.ORIGIN)
    )

    # 2. Cylindrical tin body with wrapped 360-degree printed botanical tea label
    circ = 2.0 * math.pi * r * 1.002
    label_h = body_h - 0.006
    body = (
        mw.cylinder(r, body_h, sides=sides, material=mat_tin_body, name="tin_body")
        .smooth()
        .place("bottom", at=foot.at("top"))
        .decal(
            mw.image("tea_label"),
            on="around",
            at=(0.0, 0.0),
            size=(circ, label_h),
            layer="print",
        )
    )

    # 3. Rolled brass shoulder bead and inner slip-fit collar (revealed when lid lifts)
    shoulder_y = body.at("top").y
    shoulder_profile = [
        (r - 0.001, 0.0),
        (r + 0.0028, 0.003),
        (r + 0.0022, 0.007),
        (r - 0.004, 0.010),
    ]
    shoulder = (
        mw.lathe(shoulder_profile, sides=sides, material=mat_brass, name="shoulder_bead")
        .smooth()
        .place("bottom", at=mw.Point(0.0, shoulder_y - 0.002, 0.0))
    )

    inner_collar = (
        mw.cylinder(r - 0.004, collar_h, sides=sides, material=mat_inner_tin, name="inner_collar")
        .smooth()
        .place("bottom", at=mw.Point(0.0, shoulder_y - 0.001, 0.0))
    )

    tin_base = mw.group("tin_base", foot, body, shoulder, inner_collar)

    # 4. Domed forest-green lacquered slip-on lid with rolled brass lower rim & turned brass finial
    lid_y = shoulder_y + 0.004
    lid_r = r + 0.0015
    lid_rim_profile = [
        (lid_r - 0.003, 0.0),
        (lid_r + 0.0022, 0.002),
        (lid_r + 0.0022, 0.006),
        (lid_r, 0.008),
    ]
    lid_rim = (
        mw.lathe(lid_rim_profile, sides=sides, material=mat_brass, name="lid_brass_rim")
        .smooth()
        .place("bottom", at=mw.Point(0.0, lid_y, 0.0))
    )

    lid_dome_profile = [
        (lid_r, 0.0),
        (lid_r, 0.016),
        (lid_r - 0.003, 0.021),
        (lid_r * 0.78, 0.026),
        (lid_r * 0.44, 0.029),
        (0.0, 0.030),
    ]
    lid_dome = (
        mw.lathe(lid_dome_profile, sides=sides, material=mat_lacquer_lid, name="lid_dome")
        .smooth()
        .place("bottom", at=mw.Point(0.0, lid_y + 0.007, 0.0))
    )

    knob_profile = [
        (0.011, 0.0),
        (0.009, 0.003),
        (0.0045, 0.006),
        (0.0055, 0.010),
        (0.0105, 0.015),
        (0.010, 0.020),
        (0.005, 0.0235),
        (0.0, 0.0245),
    ]
    lid_knob = (
        mw.lathe(knob_profile, sides=24, material=mat_brass, name="lid_knob")
        .smooth()
        .place("bottom", at=lid_dome.at("top").move(down=0.001))
    )

    lid = mw.group("tin_lid", lid_rim, lid_dome, lid_knob).slider("up", max=0.020)

    return mw.asset(
        "tea_tin",
        tin_base,
        lid,
        palette=pal,
        budget=4000,
        detail="high",
        style="realistic",
    )
