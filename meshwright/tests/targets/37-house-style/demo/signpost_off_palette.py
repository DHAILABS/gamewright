"""The signpost with one colour of its own (a blue arm): house_style_drift catches it."""

import random

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    lower_angle = -35.0 + rng.uniform(-15.0, 15.0)

    stone = mw.house("stone")
    post_wood = mw.house("wood")
    cap_wood = mw.house("wood_dark")
    arm_light = mw.house("wood_light")
    arm_warm = "#3a7bd5"  # off the palette

    plinth = mw.box(0.32, 0.14, 0.32, color=stone, name="plinth").place(
        "bottom", at=mw.ORIGIN
    )
    post = mw.box(0.12, 2.00, 0.12, color=post_wood, name="post").place(
        "bottom", at=plinth.at("top")
    )
    cap = mw.box(0.16, 0.05, 0.16, color=cap_wood, name="cap").place(
        "bottom", at=post.at("top")
    )

    arm_upper = mw.box(0.75, 0.16, 0.035, color=arm_light, name="arm_upper").place(
        "right_back", at=post.at("top_front").move(down=0.22)
    )
    arm_lower = (
        mw.box(0.68, 0.16, 0.035, color=arm_warm, name="arm_lower")
        .place("left_back", at=post.at("top_front").move(down=0.48))
        .turn(lower_angle, about="up", around=post.at("center"))
    )

    structure = mw.group("structure", plinth, post, cap)
    arms = mw.group("arms", arm_upper, arm_lower)
    return mw.asset("signpost", structure, arms, budget=120, outline_budget=400)
