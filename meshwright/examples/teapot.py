"""Ceramic teapot example: smooth hollow lathe body and lid, tapered tube spout, swept handle."""

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    belly_r = rng.jitter(0.115, 0.006)

    pal = mw.palette(
        {
            "glaze_main": "#2d6a6e",
            "glaze_lid": "#377b80",
            "glaze_trim": "#c99b56",
            "clay_foot": "#8d6b4e",
        }
    )

    # Smooth hollow teapot body (foot ring -> rounded belly -> tapered neck -> rim)
    body_profile = [
        (0.068, 0.000),
        (0.074, 0.014),
        (0.104, 0.048),
        (belly_r, 0.088),
        (belly_r, 0.112),
        (0.100, 0.150),
        (0.064, 0.178),
        (0.068, 0.190),
    ]
    body = mw.lathe(
        body_profile,
        smooth=True,
        wall=0.009,
        color=pal.glaze_main,
        name="body",
    ).place("bottom", at=mw.ORIGIN)

    # Decorative foot accent band at the base
    foot_band = mw.lathe(
        [(0.069, 0.0), (0.073, 0.012)],
        color=pal.clay_foot,
        name="foot_trim",
    ).place("bottom", at=mw.ORIGIN)

    # Smooth hollow domed lid seated onto the body's top rim, plus turned finial knob
    lid_profile = [
        (0.067, 0.000),
        (0.056, 0.016),
        (0.028, 0.028),
        (0.000, 0.032),
    ]
    lid_dome = mw.lathe(
        lid_profile,
        smooth=True,
        wall=0.007,
        color=pal.glaze_lid,
        name="lid_dome",
    ).place("bottom", at=body.at("top").move(down=0.003))

    lid_knob = mw.lathe(
        [
            (0.009, 0.000),
            (0.008, 0.008),
            (0.018, 0.018),
            (0.014, 0.027),
            (0.000, 0.031),
        ],
        smooth=True,
        color=pal.glaze_trim,
        name="lid_knob",
    ).place("bottom", at=lid_dome.at("top").move(down=0.004))

    lid = mw.group("lid", lid_dome, lid_knob)

    # Graceful S-curved tapered tube spout emerging from the front (+Z) of the belly
    spout_path = mw.path(
        (0.0, 0.072, belly_r - 0.018),
        (0.0, 0.088, belly_r + 0.032),
        (0.0, 0.135, belly_r + 0.068),
        (0.0, 0.178, belly_r + 0.088),
        (0.0, 0.194, belly_r + 0.102),
    )
    spout = mw.tube(
        spout_path,
        radius=0.023,
        end_radius=0.010,
        color=pal.glaze_main,
        name="spout",
    )

    # Swept rounded-ribbon handle arching smoothly at the back (-Z)
    handle_path = mw.path(
        (0.0, 0.158, -(0.076)),
        (0.0, 0.168, -(belly_r + 0.045)),
        (0.0, 0.118, -(belly_r + 0.078)),
        (0.0, 0.062, -(belly_r + 0.045)),
        (0.0, 0.058, -(0.088)),
    )
    handle_section = mw.rect(0.014, 0.020, round=0.005)
    handle = mw.sweep(
        handle_section,
        handle_path,
        color=pal.glaze_main,
        name="handle",
    )

    return mw.asset(
        "teapot",
        body,
        foot_band,
        lid,
        spout,
        handle,
        budget=6000,
        palette=pal,
        detail="medium",
        shading="smooth",
    )
