# request: a chess knight, normal size for a chess set, to print on a filament printer
# purpose: print
# Sizes (mm): about 57 tall overall; round foot 32 across and 5 thick; neck 22 wide at the bottom, 14 at the top, 35 tall; head 19 tall, 29 long with the muzzle forward, 10 thick; mane 4 thick and 22 tall; two ears 6 across, 4 deep and 5 tall.
import meshwright as mw

MM = 0.001  # write every size in millimetres: 30 * MM is 30 mm

IVORY = "#e8e2d4"


def build(seed: int) -> mw.Asset:
    # The round foot, standing on the print bed.
    base = mw.cylinder(16 * MM, 5 * MM, color=IVORY, name="base")
    base = base.place("bottom", at=mw.ORIGIN)

    # The tapered neck, turned from (radius, height) points. Its bottom sinks 1 mm into the foot.
    neck = mw.lathe([(11 * MM, 0), (9 * MM, 15 * MM), (7 * MM, 35 * MM)],
                    color=IVORY, smooth=True, name="neck")
    neck = neck.place("bottom", at=(0, 4 * MM, 0))

    # The head: a side profile with the muzzle toward -x, extruded 10 mm thick, then turned
    # so the muzzle points forward (+z). Its underside sits inside the top of the neck.
    # The jaw and muzzle are kept at least 3 mm thick, with no sharp wedges.
    outline = [(8, 0), (8, 12), (2, 18), (-6, 18), (-14, 11), (-20, 7), (-22, 4),
               (-21, 0), (-14, -1), (-6, 1), (2, 3)]
    head = mw.extrude([(x * MM, y * MM) for x, y in outline], 10 * MM,
                      color=IVORY, round=1 * MM, name="head")
    head = head.turn(90, about="up")
    head = head.place("bottom", at=(0, 35 * MM, 0))

    # Two ears: small blocks sunk 1 mm into the top of the head, one on each side.
    ear = mw.box(6 * MM, 5 * MM, 4 * MM, color=IVORY, round=1 * MM, name="ear_one")
    ear = ear.place("bottom", at=(3 * MM, 53 * MM, 0))
    ear2 = ear.mirrored(across="left").named("ear_two")

    # Join the ears to the head so they print as one solid with it.
    head = head.union(ear).union(ear2).named("head")

    # The mane: a ridge down the back of the neck, sunk into it.
    mane = mw.box(4 * MM, 22 * MM, 4 * MM, color=IVORY, round=1 * MM, name="mane")
    mane = mane.place("center", at=(0, 27 * MM, -6 * MM))

    return mw.asset("model", base, neck, head, mane,
                    detail="medium", print=mw.print(process="fdm"))
