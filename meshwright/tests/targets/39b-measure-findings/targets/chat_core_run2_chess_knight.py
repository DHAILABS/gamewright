# request: a chess knight, normal set size, to print on a filament printer
# purpose: print
# style: flat
# Sizes (mm): overall 64 tall; round base 30 across, 6 thick; neck 16 thick; head 18 wide, 18 tall, 26 long; muzzle 12 wide; two ears 6 tall; mane 8 wide.
import meshwright as mw

MM = 0.001  # write every size in millimetres: 30 * MM is 30 mm


def build(seed: int) -> mw.Asset:
    # The round foot, standing on the print bed.
    base = mw.cylinder(15 * MM, 6 * MM, color="#c8b89a", name="base")
    base = base.place("bottom", at=mw.ORIGIN)

    # The neck: a thick tube rising from the foot and leaning forward. Its ends sink into the foot and the head.
    neck_path = mw.path((0, 4 * MM, 0), (0, 30 * MM, 6 * MM), (0, 46 * MM, 14 * MM))
    neck = mw.tube(neck_path, 8 * MM, color="#e8e0c8", name="neck")

    # The mane: a thicker ridge on the back of the neck, sunk into it so it prints as one piece.
    mane_path = mw.path((0, 12 * MM, -5.5 * MM), (0, 32 * MM, -0.5 * MM), (0, 44 * MM, 5.5 * MM))
    mane = mw.tube(mane_path, 4 * MM, color="#e8e0c8", name="mane")

    # The head: a rounded block, sunk 1 mm into the top of the neck.
    head = mw.box(18 * MM, 18 * MM, 26 * MM, color="#e8e0c8", round=2 * MM, name="head")
    head = head.place("center", at=(0, 50 * MM, 22 * MM))

    # The muzzle: a block at the front of the head, sunk 1.5 mm into it.
    muzzle = mw.box(12 * MM, 11 * MM, 12 * MM, color="#e8e0c8", round=2 * MM, name="muzzle")
    muzzle = muzzle.place("center", at=(0, 45 * MM, 39.5 * MM))

    # Neck, mane, head and muzzle joined into one solid body, so no seams are left between them.
    body = mw.merge("body", neck, mane, head, muzzle)

    # Two small pointed ears on top of the head, each sunk 1 mm into it.
    ear_left = mw.lathe([(3 * MM, 0), (1 * MM, 6 * MM)], color="#e8e0c8", name="ear_left")
    ear_left = ear_left.place("bottom", at=(-4 * MM, 58 * MM, 17 * MM))
    ear_right = mw.lathe([(3 * MM, 0), (1 * MM, 6 * MM)], color="#e8e0c8", name="ear_right")
    ear_right = ear_right.place("bottom", at=(4 * MM, 58 * MM, 17 * MM))

    return mw.asset("model", base, body, ear_left, ear_right,
                    detail="medium", print=mw.print(process="fdm"))
