"""Trail signpost asset example for meshwright."""

import random

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    lower_angle = -35.0 + rng.uniform(-15.0, 15.0)

    stone = "#7a7e82"
    post_wood = "#6e4b2c"
    cap_wood = "#4d331d"
    arm_light = "#c79b5c"
    arm_warm = "#b58344"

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
    return mw.asset("signpost", structure, arms, budget=120)
