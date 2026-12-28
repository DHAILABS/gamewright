"""Square wooden table asset for meshwright."""

import random

import meshwright as mw

BOARD_SHADES = ["#8a6a45", "#7d5f3e", "#94744d"]
LEG_COLOR = "#5b4530"
RAIL_COLOR = "#49382a"


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)

    top_size = 0.86
    height = 0.75
    board_t = 0.055
    board_count = 4
    gap = 0.01
    board_d = (top_size - gap * (board_count - 1)) / board_count

    leg_w = 0.09
    leg_inset = 0.045
    leg_h = height - board_t

    rail_t = 0.045
    rail_h = 0.12
    rail_len = top_size - 2 * (leg_inset + leg_w)

    # Board shades: neighbouring boards never share a shade.
    shades = []
    for _ in range(board_count):
        choices = [c for c in BOARD_SHADES if not shades or c != shades[-1]]
        shades.append(rng.choice(choices))

    # Top: four boards running left-right, laid back to front with gaps.
    boards = []
    prev = None
    for i, shade in enumerate(shades):
        board = mw.box(top_size, board_t, board_d, color=shade, name=f"board_{i + 1}")
        if prev is None:
            board = board.place("bottom_back", at=mw.ORIGIN.move(up=leg_h))
        else:
            board = board.place("back", at=prev.at("front").move(front=gap))
        boards.append(board)
        prev = board
    top = mw.group("top", boards)

    # Legs hang from the underside of the top, inset from each edge.
    def leg(name: str, corner: str, inward: dict) -> mw.Part:
        return mw.box(leg_w, leg_h, leg_w, color=LEG_COLOR, name=name).place(
            f"top_{corner}", at=top.at(f"bottom_{corner}").move(**inward)
        )

    leg_fl = leg("leg_front_left", "front_left", {"back": leg_inset, "right": leg_inset})
    leg_fr = leg("leg_front_right", "front_right", {"back": leg_inset, "left": leg_inset})
    leg_bl = leg("leg_back_left", "back_left", {"front": leg_inset, "right": leg_inset})
    leg_br = leg("leg_back_right", "back_right", {"front": leg_inset, "left": leg_inset})

    # Rails span between legs' inner faces, centred on the legs, tops under the top.
    rail_front = mw.box(rail_len, rail_h, rail_t, color=RAIL_COLOR, name="rail_front").place(
        "top_left", at=leg_fl.at("top_right")
    )
    rail_back = mw.box(rail_len, rail_h, rail_t, color=RAIL_COLOR, name="rail_back").place(
        "top_left", at=leg_bl.at("top_right")
    )
    rail_left = mw.box(rail_t, rail_h, rail_len, color=RAIL_COLOR, name="rail_left").place(
        "top_front", at=leg_fl.at("top_back")
    )
    rail_right = mw.box(rail_t, rail_h, rail_len, color=RAIL_COLOR, name="rail_right").place(
        "top_front", at=leg_fr.at("top_back")
    )

    legs = mw.group("legs", leg_fl, leg_fr, leg_bl, leg_br)
    rails = mw.group("rails", rail_front, rail_back, rail_left, rail_right)
    table = mw.group("table", top, legs, rails).place("bottom", at=mw.ORIGIN)
    return mw.asset("table_square", table, budget=300)
