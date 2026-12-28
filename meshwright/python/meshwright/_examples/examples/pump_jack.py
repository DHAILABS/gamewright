"""Nodding oil pump jack with fixed steel A-frame and a looping keyframed rocking beam clip."""

import random

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    rock_deg = 12.0 + rng.uniform(-1.5, 1.5)

    pal = mw.palette(
        {
            "concrete": "#9c9a94",
            "frame": "#363c42",
            "beam": "#c89028",
            "iron": "#282c30",
            "accent": "#a6382b",
        }
    )

    # Fixed unskinned base pad, A-frame Samson post, gearbox, and wellhead.
    pad = mw.box(0.86, 0.14, 2.20, color=pal.concrete, name="pad").place("bottom", at=mw.ORIGIN)

    pivot_y = 1.72
    saddle = mw.box(0.32, 0.16, 0.28, color=pal.frame, name="saddle").place(
        "center", at=(0.0, pivot_y - 0.04, 0.0)
    )
    axle = (
        mw.cylinder(0.055, 0.40, sides=8, color=pal.iron, name="axle")
        .turn(90, about="front")
        .place("center", at=(0.0, pivot_y, 0.0))
    )

    leg_fl = mw.rod(
        (0.28, 0.12, 0.36), (0.12, pivot_y - 0.06, 0.04), 0.042, sides=4, color=pal.frame, name="post_fl"
    )
    leg_fr = mw.rod(
        (-0.28, 0.12, 0.36), (-0.12, pivot_y - 0.06, 0.04), 0.042, sides=4, color=pal.frame, name="post_fr"
    )
    leg_bl = mw.rod(
        (0.28, 0.12, -0.36), (0.12, pivot_y - 0.06, -0.04), 0.042, sides=4, color=pal.frame, name="post_bl"
    )
    leg_br = mw.rod(
        (-0.28, 0.12, -0.36), (-0.12, pivot_y - 0.06, -0.04), 0.042, sides=4, color=pal.frame, name="post_br"
    )
    cross_l = mw.rod(
        (0.20, 0.90, 0.20), (0.20, 0.90, -0.20), 0.028, sides=4, color=pal.frame, name="cross_l"
    )
    cross_r = mw.rod(
        (-0.20, 0.90, 0.20), (-0.20, 0.90, -0.20), 0.028, sides=4, color=pal.frame, name="cross_r"
    )

    gearbox = mw.box(0.44, 0.52, 0.42, color=pal.frame, name="gearbox").place(
        "bottom", at=(0.0, 0.14, -0.78)
    )
    motor = (
        mw.cylinder(0.14, 0.30, sides=8, color=pal.iron, name="motor")
        .turn(90, about="front")
        .place("bottom", at=(0.0, 0.14, -0.44))
    )
    well_flange = mw.cylinder(0.16, 0.06, sides=8, color=pal.iron, name="well_flange").place(
        "bottom", at=(0.0, 0.14, 0.92)
    )
    well_pipe = mw.cylinder(0.065, 0.56, sides=8, color=pal.iron, name="well_pipe").place(
        "bottom", at=well_flange.at("top")
    )

    # Single-bone skeleton pivoting at the Samson post saddle axle.
    beam_bone = mw.bone("beam", (0.0, pivot_y, 0.0), (0.0, pivot_y, 0.92))
    rig = mw.skeleton("pump_rig", beam_bone, root=beam_bone)

    # Moving walking beam assembly rigidly attached to `beam_bone`.
    walking_beam = (
        mw.box(0.22, 0.22, 1.88, color=pal.beam, name="walking_beam")
        .place("center", at=(0.0, pivot_y + 0.04, 0.0))
        .on(beam_bone)
    )
    beam_cap = (
        mw.box(0.25, 0.045, 0.36, color=pal.accent, name="beam_cap")
        .place("bottom", at=walking_beam.at("top"))
        .on(beam_bone)
    )

    # Curved front nodding head profile at the front end of the walking beam.
    head_outline = [
        (0.00, 0.24),
        (0.22, 0.22),
        (0.32, 0.08),
        (0.34, -0.10),
        (0.26, -0.26),
        (0.14, -0.34),
        (0.00, -0.22),
    ]
    pump_head = (
        mw.extrude(head_outline, 0.24, color=pal.iron, name="pump_head")
        .turn(-90, about="up")
        .place("back", at=walking_beam.at("front").move(back=0.06, down=0.05))
        .on(beam_bone)
    )
    counterweight = (
        mw.box(0.36, 0.30, 0.28, color=pal.iron, name="counterweight")
        .place("center", at=(0.0, pivot_y + 0.02, -0.88))
        .on(beam_bone)
    )
    cw_stripe = (
        mw.box(0.38, 0.06, 0.24, color=pal.accent, name="cw_stripe")
        .place("center", at=counterweight.at("center"))
        .on(beam_bone)
    )

    pump_clip = mw.clip(
        "pump",
        2.0,
        {
            0.0: mw.pose(beam=("left", -rock_deg)),
            0.5: mw.pose(beam=("left", 0.0)),
            1.0: mw.pose(beam=("left", rock_deg)),
            1.5: mw.pose(beam=("left", 0.0)),
        },
        loop=True,
    )

    return mw.asset(
        "pump_jack",
        rig,
        mw.group(
            "structure",
            pad,
            saddle,
            axle,
            leg_fl,
            leg_fr,
            leg_bl,
            leg_br,
            cross_l,
            cross_r,
            gearbox,
            motor,
            well_flange,
            well_pipe,
        ),
        mw.group("rocker", walking_beam, beam_cap, pump_head, counterweight, cw_stripe),
        budget=500,
        palette=pal,
        clips=[pump_clip],
    )
