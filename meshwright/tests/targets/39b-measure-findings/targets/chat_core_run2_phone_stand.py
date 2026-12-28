# request: a simple stand to hold my phone on my desk, to print on a filament printer
# purpose: print
# style: flat
# Sizes (mm): overall 100 wide, about 66 tall, 80 deep. Base plate 100 x 80 x 6. Back support 84 wide, 62 tall, 8 thick, leaning back 20 degrees. Two side cheeks 8 thick, 84 mm apart inside, 62 tall. Ledge 84 wide, 6 tall, 12 deep.
import meshwright as mw

MM = 0.001  # write every size in millimetres: 30 * MM is 30 mm


def build(seed: int) -> mw.Asset:
    col = "#3a6f8f"

    # The base plate lies flat on the desk (the print bed).
    base = mw.box(100 * MM, 6 * MM, 80 * MM, color=col, round=2 * MM, name="base")
    base = base.place("bottom", at=mw.ORIGIN)

    # One side cheek: its side outline has a square foot and a flat top, so no corner is a sliver.
    # Outline points are (front-back, up) in mm.
    cheek_outline = [(-44, 0), (24, 0), (24, 6), (-36, 62), (-44, 62)]
    cheek = mw.extrude([(x * MM, y * MM) for x, y in cheek_outline], 8 * MM,
                       color=col, round=2 * MM, name="cheek_left")
    cheek = cheek.turn(90, about="up")  # stand the outline in the side plane
    # The foot sits 2 mm into the base, 46 mm to the left of centre.
    cheek_left = cheek.place("bottom", at=(46 * MM, 4 * MM, 0)).named("cheek_left")
    cheek_right = cheek_left.mirrored(across="left").named("cheek_right")

    # The back support: an upright plate between the cheeks, leaning back 20 degrees.
    support = mw.box(84 * MM, 62 * MM, 8 * MM, color=col, round=2 * MM, name="support")
    support = support.turn(-20, about="left")  # top tips backward (away from the phone)
    support = support.place("bottom", at=(0, 2 * MM, -20 * MM))  # bottom sunk into the base

    # The ledge: a small lip at the foot of the support that holds the phone's bottom edge.
    ledge = mw.box(84 * MM, 6 * MM, 12 * MM, color=col, round=2 * MM, name="ledge")
    ledge = ledge.place("bottom", at=(0, 4 * MM, -14 * MM))  # 2 mm sunk into the base

    return mw.asset("model", base, cheek_left, cheek_right, support, ledge,
                    detail="medium", print=mw.print(process="fdm"))
