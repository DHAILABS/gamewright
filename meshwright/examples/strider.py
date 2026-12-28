"""Two-legged mechanical strider with skinned loft body, rigid bone parts, walk and stand clips."""

import random

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    stride = 0.56 + rng.uniform(-0.02, 0.02)

    pal = mw.palette(
        {
            "hull": "#4e6d7a",
            "armor": "#3a515c",
            "chassis": "#30353b",
            "joint": "#636b73",
            "foot_pad": "#24272b",
            "visor": "#d89228",
        }
    )

    # Rest-pose skeleton (pelvis root -> short spine -> cab; symmetric 2-bone legs + feet).
    pelvis = mw.bone("pelvis", (0.0, 0.88, -0.04), (0.0, 1.08, 0.00))
    spine = mw.bone("spine", pelvis.tail, (0.0, 1.32, 0.04), parent=pelvis)
    cab = mw.bone("cab", spine.tail, (0.0, 1.58, 0.08), parent=spine)

    hip_x = 0.25
    thigh_l = mw.bone("thigh_l", (hip_x, 0.88, 0.00), (hip_x, 0.48, 0.14), parent=pelvis)
    shin_l = mw.bone("shin_l", thigh_l.tail, (hip_x, 0.10, 0.00), parent=thigh_l)
    foot_l = mw.bone("foot_l", shin_l.tail, (hip_x, 0.10, 0.22), parent=shin_l)

    thigh_r = mw.bone("thigh_r", (-hip_x, 0.88, 0.00), (-hip_x, 0.48, 0.14), parent=pelvis)
    shin_r = mw.bone("shin_r", thigh_r.tail, (-hip_x, 0.10, 0.00), parent=thigh_r)
    foot_r = mw.bone("foot_r", shin_r.tail, (-hip_x, 0.10, 0.22), parent=shin_r)

    rig = mw.skeleton(
        "strider_rig",
        pelvis,
        spine,
        cab,
        thigh_l,
        shin_l,
        foot_l,
        thigh_r,
        shin_r,
        foot_r,
        root=pelvis,
    )

    # Smooth lofted body skinned along the pelvis -> spine -> cab chain.
    body = mw.loft(
        [
            mw.section((0.0, 0.82, -0.05), 0.30, 0.24, round=0.35),
            mw.section(pelvis.at(0.5), 0.38, 0.32, round=0.45),
            mw.section(spine.at(0.25), 0.46, 0.40, round=0.50),
            mw.section(spine.at(0.85), 0.54, 0.48, round=0.45),
            mw.section(cab.at(0.55), 0.50, 0.44, round=0.35),
            mw.section((0.0, 1.62, 0.09), 0.34, 0.28, round=0.25),
        ],
        sides=10,
        color=pal.hull,
        caps=True,
        name="body",
    ).skin(pelvis, spine, cab, blend=0.14)

    # Rigid parts carried by pelvis and cab bones.
    hip_axle = (
        mw.cylinder(0.065, hip_x * 2.0 + 0.04, sides=8, color=pal.chassis, name="hip_axle")
        .turn(90, about="front")
        .place("center", at=(0.0, 0.88, 0.00))
        .on(pelvis)
    )
    visor = (
        mw.box(0.32, 0.12, 0.09, color=pal.visor, name="visor")
        .place("center", at=(0.0, 1.46, 0.27))
        .on(cab)
    )
    brow = (
        mw.box(0.36, 0.05, 0.16, color=pal.armor, name="brow")
        .place("bottom", at=visor.at("top").move(back=0.04))
        .on(cab)
    )
    beacon_mast = (
        mw.cylinder(0.018, 0.14, sides=6, color=pal.chassis, name="beacon_mast")
        .place("bottom", at=(0.0, 1.59, 0.04))
        .on(cab)
    )
    beacon = (
        mw.cylinder(0.032, 0.04, sides=8, color=pal.visor, name="beacon")
        .place("bottom", at=beacon_mast.at("top"))
        .on(cab)
    )
    backpack = (
        mw.box(0.30, 0.28, 0.16, color=pal.armor, name="backpack")
        .place("center", at=(0.0, 1.36, -0.18))
        .on(spine)
    )

    def build_leg_parts(side: str, thigh: mw.Bone, shin: mw.Bone, foot: mw.Bone) -> mw.Group:
        hip_drum = (
            mw.cylinder(0.075, 0.09, sides=8, color=pal.joint, name=f"hip_drum_{side}")
            .turn(90, about="front")
            .place("center", at=thigh.head)
            .on(thigh)
        )
        thigh_strut = mw.rod(
            thigh.head, thigh.tail, 0.048, sides=8, color=pal.chassis, name=f"thigh_strut_{side}"
        ).on(thigh)
        thigh_plate = (
            mw.box(0.11, 0.22, 0.11, color=pal.armor, name=f"thigh_plate_{side}")
            .place("center", at=thigh.at(0.48))
            .on(thigh)
        )
        knee_drum = (
            mw.cylinder(0.062, 0.11, sides=8, color=pal.joint, name=f"knee_drum_{side}")
            .turn(90, about="front")
            .place("center", at=shin.head)
            .on(thigh)
        )
        shin_strut = mw.rod(
            shin.head, shin.tail, 0.042, sides=8, color=pal.chassis, name=f"shin_strut_{side}"
        ).on(shin)
        ankle_drum = (
            mw.cylinder(0.052, 0.10, sides=8, color=pal.joint, name=f"ankle_drum_{side}")
            .turn(90, about="front")
            .place("center", at=foot.head)
            .on(shin)
        )
        sole = (
            mw.box(0.17, 0.06, 0.30, color=pal.foot_pad, name=f"sole_{side}")
            .place("bottom", at=(foot.head.x, 0.0, foot.head.z + 0.06))
            .on(foot)
        )
        instep = (
            mw.box(0.12, 0.07, 0.16, color=pal.armor, taper=0.82, name=f"instep_{side}")
            .place("bottom", at=(foot.head.x, 0.055, foot.head.z + 0.02))
            .on(foot)
        )
        toe_guard = (
            mw.box(0.14, 0.045, 0.09, color=pal.hull, taper=0.75, name=f"toe_guard_{side}")
            .place("bottom_front", at=sole.at("top_front").move(down=0.005, back=0.01))
            .on(foot)
        )
        return mw.group(
            f"leg_{side}",
            hip_drum,
            thigh_strut,
            thigh_plate,
            knee_drum,
            shin_strut,
            ankle_drum,
            sole,
            instep,
            toe_guard,
        )

    leg_parts_l = build_leg_parts("l", thigh_l, shin_l, foot_l)
    leg_parts_r = build_leg_parts("r", thigh_r, shin_r, foot_r)

    walk_clip = mw.walk(
        rig,
        legs=[mw.leg(thigh_l, shin_l, foot_l), mw.leg(thigh_r, shin_r, foot_r)],
        seconds=1.2,
        stride=stride,
        lift=0.12,
        lands={"thigh_l": 0.0, "thigh_r": 0.5},
        down=0.60,
        body_bob=0.025,
        body_roll=2.5,
        name="walk",
    )

    stand_clip = mw.clip(
        "stand",
        1.2,
        {
            0.0: mw.pose(),
            0.6: mw.pose(spine=("right", 2.0), cab=("right", -1.5)),
        },
        loop=True,
    )

    return mw.asset(
        "strider",
        rig,
        body,
        mw.group("upper", hip_axle, visor, brow, beacon_mast, beacon, backpack),
        leg_parts_l,
        leg_parts_r,
        budget=1200,
        palette=pal,
        clips=[walk_clip, stand_clip],
    )
