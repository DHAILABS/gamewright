# request: a small enclosure made of four printed parts: a U-channel base, a lid and two end caps
# purpose: print
# style: flat
# Sizes (mm): 80 long (x), 50 wide (z), 20 high to the lid seat; walls 2.5 thick; floor 3 thick; lid 3 thick.
import meshwright as mw

MM = 0.001
L = 80 * MM      # length, along x
W = 50 * MM      # width, along z
H = 20 * MM      # height of the walls and end caps (lid sits on top)
T = 2.5 * MM     # wall thickness
FLOOR = 3 * MM   # floor thickness
LID = 3 * MM     # lid thickness


def build(seed: int) -> mw.Asset:
    body = "#2f6f8f"
    cap = "#9aa3a8"

    # Base: a floor with two long side walls; the two short ends stay open for the end caps.
    floor = mw.box(L, FLOOR, W, color=body, name="floor").place("bottom", at=mw.ORIGIN)
    wall_wh = H - FLOOR
    wall_front = mw.box(L, wall_wh, T, color=body, name="wall_front").place(
        "bottom", at=(0, FLOOR, W / 2 - T / 2))
    wall_back = mw.box(L, wall_wh, T, color=body, name="wall_back").place(
        "bottom", at=(0, FLOOR, -W / 2 + T / 2))
    base = floor.union(wall_front).union(wall_back).named("base")

    # Lid: a plate resting on the top edges of the two walls.
    lid = mw.box(L, LID, W, color=body, name="lid").place("bottom", at=(0, H, 0))

    # Two end caps that close the open ends between the walls.
    cap_w = W - 2 * T
    cap_h = H - FLOOR
    cap_left = mw.box(T, cap_h, cap_w, color=cap, name="cap_left").place(
        "bottom", at=(-L / 2 + T / 2, FLOOR, 0))
    cap_right = mw.box(T, cap_h, cap_w, color=cap, name="cap_right").place(
        "bottom", at=(L / 2 - T / 2, FLOOR, 0))

    return mw.asset("enclosure", base, lid, cap_left, cap_right, detail="medium",
                    print=mw.print(format="3mf", process="fdm", separate=True))
