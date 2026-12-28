# request: a chess knight at normal chess-set size, to print on a filament printer
# purpose: print
# style: flat
# Sizes (mm): overall 60 tall and 32 across; base 32 across and 6 thick; collar 20 across; neck 18 across; head 16 wide, 20 tall, 28 long; muzzle 10 across; ears 4 across and 8 tall; mane 6 wide.
import meshwright as mw

MM = 0.001  # write every size in millimetres: 30 * MM is 30 mm

IVORY = "#e8dcc0"
DARK = "#3a2a20"


def build(seed: int) -> mw.Asset:
    # The foot: a round base 32 mm across and 6 mm thick, standing on the print bed.
    base = mw.cylinder(16 * MM, 6 * MM, color=DARK, name="base")
    base = base.place("bottom", at=mw.ORIGIN)

    # The collar: a wider ring at the foot of the neck, sunk 1 mm into the base.
    collar = mw.cylinder(10 * MM, 8 * MM, color=IVORY, name="collar")
    collar = collar.place("bottom", at=(0, 5 * MM, 0))

    # The neck: an 18 mm thick tube that starts inside the base and curves toward the head.
    neck_path = mw.path(
        (0, 4 * MM, 0),
        (0, 18 * MM, 0),
        (0, 30 * MM, 4 * MM),
        (0, 40 * MM, 12 * MM),
    )
    neck = mw.tube(neck_path, 9 * MM, color=IVORY, name="neck")

    # The head: a block on top of the neck, with only light rounding on its edges.
    head = mw.box(16 * MM, 20 * MM, 28 * MM, color=IVORY, round=1 * MM, name="head")
    head = head.place("center", at=(0, 44 * MM, 10 * MM))

    # The muzzle: sunk into the front of the head.
    muzzle = mw.box(10 * MM, 10 * MM, 12 * MM, color=IVORY, round=1 * MM, name="muzzle")
    muzzle = muzzle.place("center", at=(0, 40 * MM, 26 * MM))

    # Two ears on top of the head, sunk 2 mm into it.
    ear_left = mw.box(4 * MM, 8 * MM, 4 * MM, color=IVORY, round=1 * MM, name="ear_left")
    ear_left = ear_left.place("center", at=(-4 * MM, 56 * MM, 4 * MM))
    ear_right = mw.box(4 * MM, 8 * MM, 4 * MM, color=IVORY, round=1 * MM, name="ear_right")
    ear_right = ear_right.place("center", at=(4 * MM, 56 * MM, 4 * MM))

    # The mane: a ridge along the back of the neck, sunk into it.
    mane = mw.box(6 * MM, 20 * MM, 8 * MM, color=DARK, round=1 * MM, name="mane")
    mane = mane.place("center", at=(0, 28 * MM, -7 * MM))

    return mw.asset(
        "model",
        base, collar, neck, head, muzzle, ear_left, ear_right, mane,
        detail="medium",
        print=mw.print(process="fdm"),
    )
