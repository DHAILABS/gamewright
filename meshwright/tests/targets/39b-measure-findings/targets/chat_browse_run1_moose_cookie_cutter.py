# request: a cookie cutter shaped like a moose facing left, about 8 cm across, for a filament printer
# purpose: print
# style: flat
# Sizes (mm): about 72 across (nose to rump), 66 from the legs to the antler tips; wall 1.2 thick and 14 tall; handle ring 11 across.
import meshwright as mw

MM = 0.001  # write every size in millimetres: 30 * MM is 30 mm

# The moose outline, seen from the side: across (x) and up the picture (z).
# The nose is at negative x, so the moose faces left. Every corner is at least 90 degrees,
# and every leg and antler tine is at least 6 mm across, so the wall never thins out.
OUTLINE = [
    (-38, 30), (-38, 38), (-30, 42), (-26, 50), (-28, 62), (-18, 66), (-12, 60),
    (-6, 66), (4, 62), (4, 54), (10, 46), (18, 42), (30, 42), (34, 36), (34, 26),
    (28, 26), (28, 0), (20, 0), (20, 22), (-12, 22), (-12, 0), (-20, 0), (-20, 24),
    (-22, 26), (-32, 28),
]


def build(seed: int) -> mw.Asset:
    # The cutting edge: a 1.2 mm thick, 14 mm tall wall following the moose outline,
    # lying flat on the print bed (the outline lies in the x-z plane at height 0).
    points = [(x * MM, 0, z * MM) for x, z in OUTLINE]
    wall = mw.sweep(
        mw.rect(1.2 * MM, 14 * MM),
        mw.path(*points, smooth=False, closed=True),
        color="#c0c8d0",
        name="wall",
    )
    wall = wall.place("bottom", at=mw.ORIGIN)

    # The handle: a small upright ring over the back, 11 mm across. It lies on the back
    # edge's centre line, so its lower arc sinks into the wall and the two print as one piece.
    handle = mw.tube(
        mw.ring((24 * MM, 14 * MM, 42 * MM), 5.5 * MM, about="front"),
        1.5 * MM,
        color="#c0c8d0",
        name="handle",
    )

    return mw.asset("model", wall, handle, detail="medium",
                    print=mw.print(process="fdm"))
