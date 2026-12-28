# request: a cookie cutter shaped like a moose, about 80 mm across, to print on a filament printer
# purpose: print
# style: flat
# Sizes (mm): overall 81 across (tail to nose), 63 front to back, 17 tall (grip top); cutting wall 1.6 thick, 15 tall;
#             grip bar 10 across, 4 thick, 24 long, across the top of the wall.
import meshwright as mw

MM = 0.001  # write every size in millimetres: 30 * MM is 30 mm

# The moose outline seen from above, in millimetres: (across, front to back).
# Head and antlers at +across, tail at -across, legs toward the back (-front to back).
# Antler tips and the tail are blunted so no part of the wall is too thin to print.
OUTLINE = [
    (-40, 6), (-26, 8), (-18, 10), (-6, 12), (4, 14), (12, 18), (18, 24),
    (20, 30), (28, 32), (30, 26), (40, 18), (40, 12), (34, 8),
    (26, 4), (20, 0), (16, -8), (16, -30), (10, -30), (10, -12), (4, -8),
    (-10, -8), (-14, -12), (-14, -30), (-20, -30), (-20, -14), (-26, -10),
    (-40, -4),
]


def build(seed: int) -> mw.Asset:
    # The cutting wall: a 1.6 mm by 15 mm strip swept round the moose outline, lifted so its
    # centre sits at 7.5 mm, which puts its bottom on the print bed.
    points = [(x * MM, 7.5 * MM, z * MM) for x, z in OUTLINE]
    wall = mw.sweep(mw.rect(1.6 * MM, 15 * MM), mw.path(*points, smooth=False, closed=True),
                    color="#c08040", name="wall")
    wall = wall.place("bottom", at=mw.ORIGIN)

    # The grip bar: across the top of the wall at the moose's middle. Its bottom sits 2 mm into
    # the wall (the wall is 15 mm tall, the bar starts at 13 mm). Its 24 mm length carries its
    # ends slightly past the wall's front and back faces, so they join the wall solidly.
    grip = mw.box(10 * MM, 4 * MM, 24 * MM, color="#c08040", name="grip")
    grip = grip.place("bottom", at=(0, 13 * MM, 2.6 * MM))

    return mw.asset("model", wall, grip, detail="medium",
                    print=mw.print(process="fdm"))
