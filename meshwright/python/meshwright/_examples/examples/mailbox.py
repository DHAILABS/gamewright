"""Cartoon roadside post box on a timber post with domed top, hinged flag, mail slot, and fine rivets."""

import math
import meshwright as mw


def _domed_arch_profile(width: float, wall_h: float, arch_segs: int = 12) -> list[tuple[float, float]]:
    """2D (left, up) outline: flat bottom, vertical walls, semicircular domed top."""
    hw = width * 0.5
    pts: list[tuple[float, float]] = [(-hw, 0.0), (hw, 0.0), (hw, wall_h)]
    for i in range(1, arch_segs):
        angle = math.pi * (i / arch_segs)
        pts.append((hw * math.cos(angle), wall_h + hw * math.sin(angle)))
    pts.append((-hw, wall_h))
    return pts


def build(seed: int = 0) -> mw.Asset:
    rng = mw.Random(seed)
    flag_deg = 82.0 + rng.uniform(-6.0, 6.0)

    pal = mw.palette(
        {
            "stone": "#9aa0a8",
            "timber": "#8a5c36",
            "timber_dark": "#6b4425",
            "box_blue": "#3f7cb6",
            "box_trim": "#2b5985",
            "flag_red": "#d94236",
            "slot_dark": "#363b47",
            "brass": "#d8aa48",
            "shadow": "#3a4a6a",
            "ink": "#1d1b22",
        }
    )

    mat_stone = mw.material("sandstone", tint=pal.stone, seed=seed)
    mat_timber = mw.material("oak", tint=pal.timber, seed=seed)
    mat_timber_dark = mw.material("oak", tint=pal.timber_dark, seed=seed)
    mat_box = mw.material("steel", coating="paint", coating_tint=pal.box_blue, wear=0.1, seed=seed)
    mat_trim = mw.material("steel", coating="paint", coating_tint=pal.box_trim, wear=0.1, seed=seed)
    mat_flag = mw.material("steel", coating="paint", coating_tint=pal.flag_red, wear=0.05, seed=seed)
    mat_brass = mw.material("brass", tint=pal.brass, seed=seed)
    mat_slot = mw.material("granite", tint=pal.slot_dark, seed=seed)

    # 1. Chunky tapered stone plinth & bevelled timber post grounded at y = 0
    plinth = mw.box(
        0.30,
        0.16,
        0.30,
        material=mat_stone,
        taper=(0.82, 0.82),
        bevel=0.016,
        name="plinth",
    ).place("bottom", at=mw.ORIGIN)

    post = mw.box(
        0.13,
        0.96,
        0.13,
        material=mat_timber,
        bevel=0.014,
        name="post",
    ).place("bottom", at=plinth.at("top").move(down=0.01))

    collar = mw.box(
        0.19,
        0.055,
        0.19,
        material=mat_timber_dark,
        bevel=0.009,
        name="post_collar",
    ).place("bottom", at=plinth.at("top").move(down=0.005))

    # Cradle shelf & diagonal support brace
    shelf = mw.box(
        0.30,
        0.05,
        0.50,
        material=mat_timber_dark,
        bevel=0.008,
        name="cradle_shelf",
    ).place("bottom", at=post.at("top").move(down=0.005))

    brace_start = post.at("top_front").move(down=0.22, back=0.02)
    brace_end = shelf.at("bottom_front").move(back=0.06, up=0.01)
    brace = mw.rod(brace_start, brace_end, 0.028, sides=12, material=mat_timber, name="brace")

    # 2. Domed post box body (arched cross-section extruded front-to-back, smooth curved dome)
    box_w = 0.28
    box_wall_h = 0.14
    box_d = 0.48
    arch_outline = _domed_arch_profile(box_w, box_wall_h, arch_segs=12)
    body = (
        mw.extrude(
            arch_outline,
            box_d,
            material=mat_box,
            bevel=0.010,
            name="box_body",
        )
        .smooth()
        .place("bottom", at=shelf.at("top").move(down=0.005))
    )

    # Chunky front bezel arch framing the front face
    front_lip = (
        mw.extrude(
            _domed_arch_profile(box_w + 0.026, box_wall_h, arch_segs=12),
            0.042,
            material=mat_trim,
            bevel=0.008,
            name="front_bezel",
        )
        .smooth()
        .place("bottom_back", at=body.at("bottom_front").move(back=0.018))
    )

    # Chunky back end cap rim
    back_lip = (
        mw.extrude(
            _domed_arch_profile(box_w + 0.020, box_wall_h, arch_segs=12),
            0.032,
            material=mat_trim,
            bevel=0.006,
            name="back_cap",
        )
        .smooth()
        .place("bottom_front", at=body.at("bottom_back").move(front=0.016))
    )

    # 3. Front mail slot (bevelled brass frame + chunky dark slot bar + round brass pull knob)
    slot_y = body.at("bottom").y + 0.165
    slot_frame = mw.box(
        0.19,
        0.062,
        0.026,
        material=mat_brass,
        bevel=0.006,
        name="mail_slot_frame",
    ).place("back", at=mw.Point(0.0, slot_y, front_lip.at("front").z - 0.006))

    slot_opening = mw.box(
        0.145,
        0.026,
        0.016,
        material=mat_slot,
        bevel=0.004,
        name="mail_slot",
    ).place("back", at=slot_frame.at("front").move(back=0.008))

    pull_knob = (
        mw.lathe(
            [(0.010, 0.0), (0.010, 0.014), (0.020, 0.022), (0.018, 0.032), (0.0, 0.038)],
            sides=14,
            material=mat_brass,
            name="door_knob",
        )
        .turn(90, about="left")
        .place("back", at=mw.Point(0.0, body.at("bottom").y + 0.085, front_lip.at("front").z - 0.004))
    )

    # 4. Hinged red cartoon flag on the asset's left (+X) side
    flag_pivot = mw.Point(body.at("left").x + 0.006, body.at("bottom").y + 0.11, 0.06)
    flag_hub = (
        mw.cylinder(0.024, 0.026, sides=14, material=mat_brass, name="flag_hub")
        .turn(90, about="front")
        .place("center", at=flag_pivot)
    )
    flag_stem = mw.box(
        0.016,
        0.024,
        0.23,
        material=mat_flag,
        bevel=0.004,
        name="flag_stem",
    ).place("front", at=flag_pivot.move(left=0.012, front=0.012))
    flag_pennant = mw.box(
        0.018,
        0.082,
        0.078,
        material=mat_flag,
        bevel=0.005,
        name="flag_pennant",
    ).place("bottom_back", at=flag_stem.at("top_back").move(down=0.008))

    # Swings upward from resting horizontal (-Z) to upright (+Y) above the roof: about="left" swings -Z -> +Y
    flag_group = mw.group("flag", flag_stem, flag_pennant).hinge(
        at=flag_pivot, about="left", max=flag_deg
    )

    # 5. Decorative side straps & brass rivets tagged `fine` (omitted in toon, kept in flat)
    strap_l = mw.box(
        0.024,
        0.038,
        box_d - 0.06,
        material=mat_trim,
        bevel=0.006,
        name="side_strap_left",
    ).place("right", at=mw.Point(body.at("left").x - 0.004, body.at("bottom").y + 0.030, 0.0))
    strap_r = strap_l.mirrored("left", name="side_strap_right")

    rivet_l = (
        mw.cylinder(0.009, 0.012, sides=10, material=mat_brass, name="rivet_left")
        .turn(90, about="front")
        .place("right", at=strap_l.at("left_back").move(front=0.05, right=0.003))
    )
    rivets_left = rivet_l.repeat(4, toward="front", spacing=0.105, name="rivets_left")
    rivets_right = rivets_left.mirrored("left", name="rivets_right")
    fine_rivets = mw.group("fine_rivets", rivets_left, rivets_right).detail("fine")

    support = mw.group("support", plinth, collar, post, shelf, brace)
    housing = mw.group(
        "housing",
        body,
        front_lip,
        back_lip,
        slot_frame,
        slot_opening,
        pull_knob,
        flag_hub,
        strap_l,
        strap_r,
    )

    return mw.asset(
        "mailbox",
        support,
        housing,
        flag_group,
        fine_rivets,
        palette=pal,
        detail="medium",
        style="toon",
        toon=mw.toon(
            bands=3,
            shadow=pal.shadow,
            shadow_amount=0.35,
            rim=0.32,
            outline=0.011,
            outline_color=pal.ink,
        ),
        budget=3600,
    )
