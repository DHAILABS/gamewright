from math import sin, cos, tau
import numpy as np


def dress(
    box,
    face,
    pipe,
    pt,
    quad,
    count,
    rng,
    black,
    iron,
    nickel,
    warm,
    pink,
    cyan,
    tag_wind,
):
    R = rng.uniform
    # Scaffolding, surface runs, shop shutters, bundled wiring and street life
    box(0, 7, -10, 28, 24, 0.6, iron, 6)
    for j in range(5):
        box(0, 1 + j * 1.3, -9.5, 12, 0.12, 0.12, iron, 2)
    face((0.1, 3.8, -9.46), (-6.6, 0, 0), (0, -1.5, 0), (0, 0, 1), cyan, 3, 12, 2.7)
    for s in [-1, 1]:
        for i in range(8):
            z = i * 6 - 4
            # Above-window wire runs at different heights, splice boxes and riser pipes
            for k in range(4):
                x = s * (4.06 + k * 0.051)
                y = R(4.36, 4.81)
                pipe(
                    [
                        (x, y - 0.42 * sin(t * tau * 0.5), z - 3.0 + 6.0 * t)
                        for t in np.linspace(0, 1, 13)
                    ],
                    R(0.011, 0.026),
                    black,
                    0,
                    5,
                )
            x = s * 4.02
            for k in range(3):
                x += s * 0.095
                y = R(3.3, 4.1)
                pipe(
                    [
                        (x, 0, z + 2.37),
                        (x, y - 0.21, z + 2.37),
                        (x, y, z + 2.45),
                        (x, y + 0.062, z + 2.64),
                        (x, y + 0.062, z + 3.01),
                    ],
                    0.043,
                    iron if k else nickel,
                    1 if k else 2,
                    10,
                )
                for h in (0.37, 1.42, 2.73):
                    box(x, h, z + 2.37, 0.12, 0.035, 0.125, iron, 2)
            box(s * 4.03, 1.73, z + 2.23, 0.35, 0.67, 0.495, iron, 1)
            for k in range(7):
                box(s * 3.84, 1.68 + 0.031 * k, z + 2.21, 0.019, 0.013, 0.29, black)
            for k in range(3):
                box(
                    s * 3.84,
                    1.54,
                    z + 2.27 - 0.076 * k,
                    0.02,
                    0.021,
                    0.04,
                    warm if k == 0 else black,
                    4 if k == 0 else 0,
                )
            if (i + int(s)) % 3 != 0:
                for q in range(21):
                    box(
                        s * 4.78,
                        0.24 + 0.13 * q,
                        z,
                        0.16,
                        0.123,
                        4.14,
                        (0.07, 0.082, 0.091),
                        1,
                    )
                    box(s * 4.683, 0.24 + 0.13 * q, z, 0.043, 0.018, 4.14, iron)
                for d in [-1, 1]:
                    box(s * 4.64, 1.535, z + d * 2.02, 0.18, 2.73, 0.12, iron, 1)
            else:
                # Open, warm food counter with a slatted apron, shelving and bottles
                box(s * 4.34, 0.638, z, 1.09, 1.15, 4.13, black)
                box(s * 4.29, 1.21, z, 1.23, 0.079, 4.31, iron, 2)
                for q in range(24):
                    box(
                        s * 3.76,
                        0.664,
                        z - 1.89 + q * 0.162,
                        0.066,
                        1.02,
                        0.136,
                        (0.095, 0.044, 0.019),
                        1,
                    )
                for y in [1.27, 1.83, 2.39]:
                    box(s * 4.58, y, z, 0.45, 0.049, 4.14, iron)
                    box(s * 4.63, y + 0.10, z, 0.08, 0.15, 4.1, warm, 4, 1.67)
                    for q in range(12):
                        x = s * 4.35
                        zz = z - 1.81 + q * 0.31
                        h = R(0.2, 0.44)
                        pipe(
                            [
                                (x, y, zz),
                                (x, y + h * 0.55, zz),
                                (x, y + h * 0.78, zz),
                                (x, y + h, zz),
                            ],
                            [0.051, 0.051, 0.018, 0.018],
                            rng.choice([black, iron, (0.067, 0.123, 0.054)]),
                            9,
                            8,
                        )
                for k in range(5):
                    zz = z - 1.49 + k * 0.74
                    box(s * 3.91, 2.289, zz, 0.021, 0.69, 0.714, black, 14)
                    face(
                        (s * 3.892, 2.29, zz),
                        (0, 0, -s * 0.53),
                        (0, -0.51, 0),
                        (-s, 0, 0),
                        warm,
                        3,
                        [9, 13, 8, 13, 9][k],
                        0.93,
                    )
            # pole feet, ceramic bands and alternating delineators
            if (i + int(s)) % 2 == 0:
                for zz in [z - 1.1, z + 0.63]:
                    x = s * 3.14
                    pipe(
                        [
                            (x, 0.012, zz),
                            (x, 0.061, zz),
                            (x, 0.14, zz),
                            (x, 0.8, zz),
                            (x, 0.842, zz),
                        ],
                        [0.146, 0.14, 0.069, 0.069, 0.034],
                        iron,
                        2,
                        12,
                    )
                    for y in [0.64, 0.71]:
                        pipe([(x, y, zz), (x, y + 0.049, zz)], 0.072, warm, 4, 12)
        for k in range(9):
            z = R(-4, 39)
            x = R(3.26, 4.55) * s
            for j in range(3):
                y = 1.1 + j * 0.18
                pipe(
                    [
                        (x, y + 4, z),
                        (x - 0.18 * s, y + 3.3, z),
                        (x - 0.22 * s, y + 2.7, z + 0.43),
                        (x, y + 2.3, z + 2.2),
                        (x, y + 3.8, z + 3.72),
                    ],
                    0.017,
                    black,
                    0,
                    6,
                )
    # Portal hazard strip and moving screen
    for s in [-1, 1]:
        for j in range(16):
            box(
                s * 2.41,
                0.2 + j * 0.43,
                37.7,
                0.31,
                0.24,
                0.12,
                warm if j % 2 else iron,
                4 if j % 2 else 1,
                1.8,
                92,
            )
        box(s * 3, 3.5, 37.67, 0.052, 6.97, 0.05, pink, 4, 4.0, 92)
    # Side alley passers-by, backs to camera, under multilayer rain umbrellas
    for who, (x, z) in enumerate(
        [(-2.62, 10.98), (2.5, 13.1), (-2.52, 20.7), (2.64, 30.05), (-2.14, 33.45)]
    ):
        start = count()
        suit = rng.choice(
            [(0.028, 0.019, 0.026), (0.016, 0.023, 0.039), (0.058, 0.049, 0.045)]
        )
        for s in [-1, 1]:
            pipe(
                [
                    (x + s * 0.114, 0.035, z + 0.13 * s),
                    (x + s * 0.105, 0.44, z + 0.07 * s),
                    (x + s * 0.09, 0.91, z),
                ],
                [0.057, 0.084, 0.113],
                suit,
                0,
                13,
            )
            box(x + s * 0.114, 0.061, z + 0.13 * s + 0.039, 0.124, 0.122, 0.249, black)
            pipe(
                [
                    (x + s * 0.18, 1.42, z),
                    (x + s * 0.258, 1.127, z),
                    (x + s * 0.236, 0.92, z + 0.109),
                ],
                [0.103, 0.078, 0.058],
                suit,
                0,
                12,
            )
        pipe(
            [(x, 0.49, z), (x, 1.04, z), (x, 1.41, z), (x, 1.54, z), (x, 1.72, z)],
            [0.292, 0.19, 0.262, 0.109, 0.098],
            suit,
            0,
            20,
        )
        pipe([(x + 0.16, 1.0, z), (x + 0.16, 2.17, z)], 0.013, nickel, 2)
        hood = [black, (0.21, 0.021, 0.032), (0.064, 0.073, 0.083)][who % 3]
        for i in range(10):
            prev = None
            for f in np.linspace(0, 1, 7):
                a = (i + f) * tau / 10
                px, pz = sin(a), cos(a)
                y = 1.821 + sin(f * tau * 0.5) * 0.061
                n = count()
                for r, h in [(0, 2.12), (0.25, 2.097), (0.46, 2.03), (0.71, y)]:
                    pt(
                        (x + 0.16 + r * px, h, z + r * pz),
                        (r * px, 1, r * pz),
                        (f, r),
                        hood,
                        9,
                    )
                if prev is not None:
                    for j in range(3):
                        quad(n + j, n + j + 1, prev + j + 1, prev + j)
                prev = n
        tag_wind(start, who)
    # The east service block. Stacked freight, coolant drums with rolled rims and
    # a shutter-side pallet cage. Keep the lane clear for the maintenance runner.
    for s, z in [(-1, -0.9), (1, 4.4), (-1, 15.1), (1, 20.8), (-1, 26.2), (1, 34.7)]:
        for row in range(3):
            x = s * (3.44 + 0.33 * (row % 2))
            zz = z + row * 0.65
            for level in range([2, 3, 1][row]):
                y = 0.348 + level * 0.498
                box(x, y, zz, 0.59, 0.484, 0.617, black)
                paint = rng.choice(
                    [(0.22, 0.13, 0.052), (0.063, 0.11, 0.142), (0.079, 0.077, 0.068)]
                )
                box(x, y, zz, 0.574, 0.474, 0.63, paint, 1)
                for y1 in [y - 0.204, y + 0.204]:
                    box(x, y1, zz, 0.623, 0.067, 0.643, iron, 1)
                for k in range(7):
                    box(
                        x - s * 0.296,
                        y,
                        zz - 0.266 + k * 0.087,
                        0.028,
                        0.387,
                        0.039,
                        paint,
                        1,
                    )
                for dx in [-0.195, 0.19]:
                    box(x + dx, y, zz, 0.041, 0.493, 0.66, iron, 2)
                face(
                    (x - s * 0.316, y + 0.067, zz),
                    (0, 0, -s * 0.229),
                    (0, -0.144, 0),
                    (-s, 0, 0),
                    warm,
                    17,
                    14,
                )
        for i in range(2):
            zz = z - 1.3 + i * 0.59
            x = s * (3.45 + i * 0.13)
            pipe(
                [(x, 0.1, zz), (x, 0.95, zz), (x, 0.96, zz)],
                [0.267, 0.267, 0.002],
                (0.119, 0.132, 0.145),
                1,
                24,
            )
            for y in [0.129, 0.39, 0.682, 0.938]:
                pipe([(x, y - 0.02, zz), (x, y + 0.02, zz)], 0.28, iron, 2, 24)
            pipe([(x, 0.47, zz), (x, 0.561, zz)], 0.269, (0.6, 0.27, 0.032), 0, 24)
        # Pasted over, torn and discoloured adverts on shutters.
        for _ in range(11):
            h = R(0.21, 0.67)
            face(
                (4.64 * s - s * R(0.01, 0.036), R(0.79, 2.06), z + R(-0.46, 1.17)),
                (0, R(-0.07, 0.071), -s * h * 0.71),
                (0, -h, R(-0.045, 0.045)),
                (-s, 0, 0),
                rng.choice([warm, cyan, (0.86, 0.82, 0.77)]),
                17,
                rng.choice([6, 14, 12, 13, 0, 2]),
            )
    # Pressure cabinets, louvres, cables, service ladders and rooftop condensers
    for i, (s, z) in enumerate([(-1, 7.0), (1, 17.0), (-1, 28.0)]):
        for q in range(3):
            x = s * (3.9 + 0.18 * q)
            pipe(
                [
                    (x, 0.14, z - 0.38),
                    (x, 1.3, z - 0.389),
                    (x, 1.62, z - 0.46),
                    (x, 1.74, z - 0.57),
                    (x, 1.77, z - 1.44),
                ],
                0.079,
                iron,
                1,
                17,
            )
        box(s * 3.78, 1.56, z - 1.13, 0.57, 2.84, 1.04, (0.07, 0.09, 0.081), 1)
        box(s * 3.47, 1.79, z - 1.13, 0.064, 1.21, 0.981, black)
        face(
            (s * 3.431, 1.79, z - 1.13),
            (0, 0, -s * 0.74),
            (0, -0.78, 0),
            (-s, 0, 0),
            cyan,
            8,
            13,
            z,
        )
        for k in range(9):
            box(s * 3.43, 0.48 + 0.06 * k, z - 1.13, 0.06, 0.039, 0.81, iron)
        for j in range(4):
            box(
                s * 3.42,
                2.5,
                z - 0.86 - j * 0.175,
                0.091,
                0.066,
                0.118,
                warm if j == 1 else black,
                4 if j == 1 else 0,
                1.87,
            )
        for k in range(3):
            pipe(
                [
                    (s * 3.87, 2.82, z - 1.12 + 0.11 * k),
                    (s * 3.86, 3.52, z - 1.1 + 0.11 * k),
                    (s * 3.93, 3.87, z - 1.29 + 0.106 * k),
                    (s * 4.09, 4.67, z - 1.2 + 0.11 * k),
                ],
                0.043,
                nickel,
                2,
                9,
            )
        for dz in [-0.38, 0.38]:
            pipe(
                [(s * 3.917, 0.15, z + 1.26 + dz), (s * 3.917, 11.5, z + 1.26 + dz)],
                0.039,
                iron,
                1,
            )
        for step in range(31):
            y = 0.3 + step * 0.35
            box(s * 3.912, y, z + 1.26, 0.063, 0.058, 0.78, iron, 2)
        for y in (6.0, 8.72, 11.62):
            box(s * 4.124, y, z + 1.13, 1.6, 0.22, 3.26, iron, 1)
            for dz in (-0.37, 0.38, 1.28, 2.03, 2.7):
                box(s * 3.37, y + 0.63, z + dz, 0.057, 1.32, 0.057, iron)
            for h in (0.48, 1.23):
                box(s * 3.37, y + h, z + 1.13, 0.057, 0.07, 3.24, iron)
    # Loose foil, packaging, road grit and discarded cans along the gutters
    for i in range(320):
        z = R(-4, 37)
        x = rng.choice([-1, 1]) * (2.29 + R(0, 0.93) ** 0.5)
        k = R(0.017, 0.199)
        a = R(0, tau)
        y = R(0.002, 0.017)
        face(
            (x, y, z),
            (k * cos(a), 0, k * sin(a)),
            (-0.67 * k * sin(a), 0.009, 0.67 * k * cos(a)),
            (0, 1, 0),
            rng.choice([iron, black, (0.28, 0.213, 0.124), (0.34, 0.335, 0.305)]),
            1,
        )
        if i % 16 == 0:
            pipe([(x, 0.049, z), (x + 0.13, 0.054, z + 0.06)], 0.043, nickel, 2, 9)
    # Storm drains, bolted covers and chipped warnings
    for z in [2, 11, 21, 32]:
        x = R(-2.21, 2.26)
        pipe(
            [(x, 0.002, z), (x, 0.008, z), (x, 0.0081, z)],
            [0.477, 0.477, 0.001],
            black,
            1,
            48,
        )
        for j in range(-5, 6):
            box(
                x,
                0.014,
                z + j * 0.069,
                (0.207 - (j * 0.069) ** 2) ** 0.5 * 2,
                0.019,
                0.041,
                iron,
                1,
            )
        for j in range(12):
            angle = j * tau / 12
            box(
                x + 0.424 * cos(angle),
                0.021,
                z + 0.424 * sin(angle),
                0.034,
                0.02,
                0.034,
                nickel,
                2,
            )
    # Second skyline beyond the tracks. Slits of light against the blue haze.
    for j in range(37):
        x = rng.choice([-1, 1]) * R(7.9, 35.0)
        z = R(-11.0, 52.0)
        height = R(29, 114)
        box(x, height * 0.5, z, 4.0, height, 6.0, black, 6)
        for k in range(3):
            box(x + k * 0.55, height + 2.14, z, 0.142, 4.48, 0.13, iron)
            box(x + k * 0.55, height + 4.42, z, 0.159, 0.159, 0.159, pink, 4, 2.7)
