"""Practical tools and rime on the counter facing Nara."""

from parts import (
    R,
    V,
    X,
    Y,
    Z,
    arc,
    ball,
    box,
    brass,
    cable,
    coal,
    frost,
    ink,
    iron,
    ivory,
    pi,
    plate,
    ram,
    ring,
    rng,
    rod,
    tin,
    tube,
    wine,
)


def bottle(p, r, h, kind=20):
    shape = V([0, 0.04, 0.08, 0.66, 0.73, 0.78, 0.86, 0.96, 0.99, 1.0])
    tube(
        p + shape[:, None] * h * Y,
        [
            0.001,
            r * 0.87,
            r,
            r,
            0.96 * r,
            0.81 * r,
            0.33 * r,
            0.33 * r,
            0.37 * r,
            0.0001,
        ],
        frost,
        kind,
        N=23,
    )
    for t in [0.067, 0.69, 0.958]:
        ring(p + Y * (t * h), r * (1 if t < 0.9 else 0.369), 0.003, ivory, 20, 0, Y, 20)
    rod(p + Y * h * 0.96, p + Y * h * 1.09, 0.402 * r, coal, 1, N=18)
    for i in range(4):
        ring(p + Y * h * (1.0 + 0.024 * i), r * 0.42, 0.002, iron, 1, 0, Y, 16)
    rod(
        p + Y * h * 0.28,
        p + Y * h * 0.47,
        r * 1.02,
        rng.choice([brass, ivory, wine]),
        7,
        N=21,
    )


def icicle(p, n):
    for _ in range(n):
        x, y, z = p
        q = V([x + R(-0.11, 0.11), y, z + R(-0.018, 0.018)])
        f = R(0.035, 0.184)
        tube(
            [q, q - Y * f * 0.21, q - Y * f * 0.63, q - Y * f],
            [0.022, 0.016, 0.008, 0.0005],
            frost,
            17,
            N=7,
        )


def bench():
    # A luminous cutting mat throws light up into the glass.
    box([-1.19, 0.536, -0.923], (1.5, 1.065, 0.59), coal, 7, bevel=0.048)
    box([-1.19, 1.095, -0.923], (1.57, 0.072, 0.643), iron, 2, bevel=0.022)
    box([-1.22, 1.132, -0.92], (1.329, 0.012, 0.543), (0.145, 0.81, 0.83), 4)
    for s in [-1, 1]:
        rod(
            [-1.963, 1.12, -0.918 + s * 0.303],
            [-0.42, 1.12, -0.918 + s * 0.303],
            0.018,
            ivory,
            20,
        )
    for a in [-1.79, -1.55, -1.341, -1.12, -0.83, -0.572]:
        icicle([a, 1.133, -0.6], 8)
    for x, z, r, h, k in [
        (-1.32, -0.97, 0.096, 0.377, 20),
        (-1.115, -0.891, 0.072, 0.236, 9),
        (-1.391, -0.695, 0.071, 0.302, 8),
        (-1.61, -0.845, 0.102, 0.315, 20),
        (-0.539, -1.046, 0.069, 0.298, 20),
        (-0.663, -0.94, 0.039, 0.176, 9),
        (-0.533, -0.727, 0.065, 0.235, 8),
        (-1.82, -0.72, 0.076, 0.138, 20),
    ]:
        bottle(V([x, 1.14, z]), r, h, k)
    # Inspection microscope with a ring lamp, binocular eyepieces and focus wheels.
    o = V([-1.212, 1.134, -0.791])
    box(o + 0.023 * Y, (0.214, 0.045, 0.227), ivory, 20, bevel=0.013)
    rod(o, o + Y * 0.428, 0.028, tin, 2)
    ram(o + Y * 0.31, o + Y * 0.437 + 0.142 * X, 0.038)
    p = o + Y * 0.367 + 0.147 * X
    box(p, (0.097, 0.13, 0.089), ivory, 20, bevel=0.013)
    rod(p - 0.125 * Y, p, 0.026, coal, 2)
    ring(p - 0.12 * Y, 0.033, 0.005, arc, 4, 0, Y, 24)
    for s in [-1, 1]:
        a = p + [s * 0.027, 0.04, 0]
        rod(a, a + [s * 0.014, 0.069, -0.118], 0.024, iron, 1)
        rod(
            a + [s * 0.014, 0.069, -0.118],
            a + [s * 0.017, 0.082, -0.148],
            0.026,
            ink,
            0,
        )
        rod(p, p + s * 0.069 * X, 0.029, tin, 2)
    for i in range(4):
        cable(
            [
                o + [0, 0.22, 0.05],
                o + [0.05, 0.4, 0.13],
                o + [-0.42, 0.09, 0.21],
                o + [-0.342, 0, -0.06],
            ],
            0.007 + i * 0.001,
            [coal, brass, wine, ink][i],
            1,
        )
    # Articulated service lamp and bundled flex.
    a = V([-0.47, 1.121, -0.755])
    b = a + [0.16, 0.476, 0.15]
    c = b + [-0.183, 0.266, -0.038]
    for p, q in [(a, b), (b, c)]:
        for x in [-0.024, 0.024]:
            rod(p + x * X, q + x * X, 0.011, iron, 1)
        ball(p, 0.044, iron, 7)
        rod(p - 0.052 * Z, p + 0.052 * Z, 0.024, brass, 2)
    cable([a, b + [0.25, 0.02, 0.05], c + [0.12, 0.03, 0.06], c], 0.009, ink)
    tube(
        [c, c - 0.053 * Y, c - 0.119 * Y, c - 0.151 * Y],
        [0.028, 0.057, 0.125, 0.128],
        iron,
        7,
        N=24,
    )
    ring(c - 0.154 * Y, 0.122, 0.009, ivory, 20, 0, Y, 32)
    ball(c - 0.151 * Y, (0.106, 0.022, 0.106), arc, 4, N=24)
    # A test tube chandelier, numerical display and steel tools.
    for i in range(6):
        a = V([-0.89 + 0.05 * i, 1.148, -0.71])
        rod(a, a + Y * (0.113 + 0.043 * (i % 3)), 0.017, tin, 8)
        rod(a, a + Y * 0.088, 0.014, brass if i < 3 else arc, 4)
        ring(a + Y * 0.071, 0.021, 0.003, tin, 2, 0, Y, 14)
    for h in [1.159, 1.224]:
        box([-0.76, h, -0.71], (0.341, 0.013, 0.068), iron, 1, bevel=0.004)
    for i in range(6):
        p = V([R(-1.11, -0.76), 1.155, R(-1.12, -0.893)])
        rod(p, p + [0.117, 0.0, 0.06], 0.006, tin, 2, N=8)
    for i in range(15):
        p = V([R(-1.98, -1.44), 3.66, R(-1.47, -0.31)])
        cable(
            [
                p,
                p + [0.54, -1.57, 0.54],
                p + [0.88, -1.31, 0.17],
                p + [0.057, -2.51, 0.13],
            ],
            R(0.008, 0.019),
            rng.choice([iron, ink, coal]),
            1,
        )
    # Freeze the pipes near the cooler and build up the crowded sample rack.
    for i in range(9):
        x = 1.03 + i * 0.229
        icicle([x, 1.998, -2.744], 6)
        bottle(
            V([x, 1.994, -2.59]),
            R(0.063, 0.103),
            R(0.251, 0.499),
            rng.choice([20, 9, 8]),
        )
    box([2.04, 1.962, -2.557], (2.37, 0.074, 0.463), ivory, 20, bevel=0.012)
    for x in [1.0, 3.07]:
        rod([x, 0.1, -2.57], [x, 2.68, -2.57], 0.038, tin, 2)
    for i in range(2):
        x = -1.327 + i * 2.6
        for z in [-5.4, -3.7, -0.03]:
            icicle([x, 3.401, z], 12)

    # Return side of the airlock. A bright resonator shows through the fog.
    for n, s in enumerate([-1, 1]):
        x = -0.81 + s * 0.762
        for i in range(5):
            a = V([x + 0.098 * s * i, 3.71, -2.203 + i * 0.08])
            cable(
                [
                    a,
                    a - Y * (2.4 + i * 0.14) + X * s * 0.24,
                    a - Y * 1.65 + X * s * 1.169,
                    a + X * s * 1.36,
                ],
                0.014 + i * 0.0028,
                ink if i % 2 else iron,
                1,
            )
        p = V([x, 1.692, -3.93])
        if s < 0:
            for i in range(8):
                box(
                    p + [0.0, i * 0.122 - 0.43, 0.069],
                    (0.604, 0.062, 0.028),
                    (0.076, 1.2, 1.53),
                    4,
                )
            box(p, (0.69, 1.068, 0.097), coal, 0)
            for r in [0.199, 0.238, 0.336]:
                ring(p + Z * 0.111, r, 0.019, iron, 1, N=36)
        for i in range(6):
            box(
                [x + 0.051 * i, 2.08, -9.3], (0.026, 0.631, 0.056), (0.1, 1.63, 2.12), 4
            )
    for j in [0, 1, 2]:
        p = V([-1.556 + 0.069 * j, 1.156, -0.876])
        rod(p, p + 0.47 * Y, 0.013, ivory, 20)
        for i in range(3):
            ring(p + Y * (0.046 + i * 0.187), 0.024, 0.006, brass, 2, 0, Y, 16)
        cable(
            [
                p + 0.47 * Y,
                p + 0.83 * Y,
                p + [-0.171, 0.583, 0.01],
                p + [-0.21, 0.0, 0.056],
            ],
            0.012,
            ink,
            1,
        )
    for x in [-0.523, -1.333]:
        label = V([x, 1.293, -0.906 if x > -0.9 else -0.854])
        plate(label, 0.117, 0.043, 7 if x > -0.9 else 5, angle=pi)
    a = V([-0.507, 1.151, -0.903])
    rod(a, a + Y * 0.413, 0.012, tin, 2)
    for j in range(6):
        ring(a + Y * (0.212 + j * 0.021), 0.022, 0.008, coal, 1, 0, Y, 16)
    cable(
        [
            a + Y * 0.413,
            a + [0.134, 0.81, 0.03],
            a + [0.31, 0.16, 0.1],
            a + [0.19, 0.013, -0.06],
        ],
        0.011,
        brass,
        2,
    )
    for i in range(4):
        a = V([-0.413 + 0.051 * i, 3.44, -0.579])
        cable(
            [
                a,
                a + [-0.16, -2.18, 0.046],
                a + [0.43, -1.33, 0.12],
                a + [0.49, 0.006, 0.3],
            ],
            0.014 - i * 0.002,
            ink,
            0,
        )
