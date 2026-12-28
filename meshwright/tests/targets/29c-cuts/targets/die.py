# request: a six-sided die with real sunken pips, printable
# purpose: print
# style: realistic
"""Slice 29c, target 2: a 16 mm die, its edges rounded, with 21 sphere pips cut into its faces
(opposite faces add to seven). Every cut must stay closed; the pips are one `cut` with a list.

    uv run meshwright build tests/targets/29c-cuts/targets/die.py --render "front left, top" --process resin
"""

import math

import meshwright as mw

SIZE = 0.016
PIP = 0.0016  # pip radius
STEP = 0.0045  # pip spacing on a face
SINK = 0.45  # how far the pip's centre sits outside the face, as a share of its radius

# Pip places on a 3 x 3 grid, (column, row) from -1 to 1, as each face is seen.
FACES = {
    1: [(0, 0)],
    2: [(-1, 1), (1, -1)],
    3: [(-1, 1), (0, 0), (1, -1)],
    4: [(-1, 1), (1, 1), (-1, -1), (1, -1)],
    5: [(-1, 1), (1, 1), (0, 0), (-1, -1), (1, -1)],
    6: [(-1, 1), (1, 1), (-1, 0), (1, 0), (-1, -1), (1, -1)],
}

# Which face shows which number, and that face's (outward, right, up) axes in (x, y, z): front +Z,
# the die's own left +X, so the front's "right" as seen from the front is -X.
SIDES = {
    1: ((0, 0, 1), (-1, 0, 0), (0, 1, 0)),  # front
    6: ((0, 0, -1), (1, 0, 0), (0, 1, 0)),  # back
    2: ((0, 1, 0), (-1, 0, 0), (0, 0, -1)),  # top
    5: ((0, -1, 0), (-1, 0, 0), (0, 0, 1)),  # bottom
    3: ((1, 0, 0), (0, 0, 1), (0, 1, 0)),  # left
    4: ((-1, 0, 0), (0, 0, -1), (0, 1, 0)),  # right
}


def pip(centre: tuple[float, float, float]) -> mw.Part:
    n = 10
    prof = [(PIP * math.sin(math.pi * k / n), -PIP * math.cos(math.pi * k / n)) for k in range(n + 1)]
    ball = mw.lathe(prof, sides=20, smooth=True, color="#1a1a1a", name="pip")
    return ball.move(left=centre[0], up=centre[1], front=centre[2])


def build(seed: int = 0) -> mw.Asset:
    body = mw.box(SIZE, SIZE, SIZE, bevel=0.0018, color="#f2efe6", name="die").move(up=SIZE / 2)
    pips = []
    for number, places in FACES.items():
        out, right, up = SIDES[number]
        face = SIZE / 2 + PIP * SINK
        for col, row in places:
            c = [out[k] * face + right[k] * col * STEP + up[k] * row * STEP for k in range(3)]
            c[1] += SIZE / 2
            pips.append(pip((c[0], c[1], c[2])))
    die = body.cut(pips, cap_color="#1a1a1a")
    return mw.asset("die", die, print=mw.print(process="resin"))
