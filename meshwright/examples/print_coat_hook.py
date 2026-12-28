# request: a coat hook to print on a filament printer
# purpose: print
# style: flat
# Sizes (mm): back plate 30 wide, 60 tall, 5 thick; arm 7 thick, reaching 28 forward; knob 12 across.
import meshwright as mw

MM = 0.001  # write every size in millimetres: 30 * MM is 30 mm


def build(seed: int) -> mw.Asset:
    # The back plate: an arched outline (across, up) extruded 5 mm deep, standing on the ground.
    outline = [(-15, 0), (15, 0), (15, 48), (11, 56), (0, 60), (-11, 56), (-15, 48)]
    plate = mw.extrude([(x * MM, y * MM) for x, y in outline], 5 * MM,
                       color="#2f6f8f", round=1.5 * MM, name="plate")
    plate = plate.place("bottom_back", at=mw.ORIGIN)

    # The arm: a tube that starts inside the plate (so the two join) and curves up at the end.
    front = plate.at("front").z
    arm_path = mw.path((0, 22 * MM, front - 2 * MM), (0, 21 * MM, front + 14 * MM),
                       (0, 26 * MM, front + 24 * MM), (0, 34 * MM, front + 27 * MM))
    arm = mw.tube(arm_path, 3.5 * MM, color="#2f6f8f", name="arm")

    # A round knob on the arm's tip, sunk 2 mm into it so they print as one piece.
    tip = arm_path.at(1.0)
    knob = mw.cylinder(6 * MM, 5 * MM, color="#e0a030", name="knob")
    knob = knob.place("bottom", at=(tip.x, tip.y - 2 * MM, tip.z))

    return mw.asset("model", plate, arm, knob, detail="medium",
                    print=mw.print(process="fdm"))
