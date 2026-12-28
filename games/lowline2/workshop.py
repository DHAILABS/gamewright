"""Cook the indexed Vesper Optics workshop and its material package."""

from android import body, head, iris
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
    cos,
    courier,
    frost,
    fs,
    ink,
    iron,
    ivory,
    materials,
    np,
    orange,
    out,
    pi,
    plate,
    ram,
    red,
    ring,
    rng,
    rod,
    ry,
    rz,
    sin,
    tau,
    tin,
    tube,
    vs,
    white,
    wine,
)
from salvage import alcove, equipment

from bench import bench


def jig():
    center = V([0, 1.635, 0.49])
    for r, h, col, k in [
        (0.91, 0.067, iron, 7),
        (0.75, 0.037, tin, 1),
        (0.683, 0.012, arc, 4),
        (0.654, 0.013, coal, 1),
        (0.821, 0.012, brass, 2),
    ]:
        ring(center, r, h, col, k, 74, N=96)
    for i in range(40):
        a = tau * i / 40
        n = V([cos(a), sin(a), 0])
        p = center + n * 0.849
        box(p, (0.163, 0.083, 0.143), iron if i % 5 else brass, 1, 74, 0.013, rz(a))
        rod(p - 0.067 * Z, p - 0.085 * Z, 0.021, tin, 2, 74, 8)
        for k in [0, 1]:
            box(
                p + n * (0.054 - k * 0.106) - 0.076 * Z,
                (0.018, 0.053, 0.01),
                arc if i % 5 else orange,
                4,
                74,
                rot=rz(a),
            )
        if i % 2 == 0:
            ring(
                center - 0.032 * Z, 0.776, 0.008, white, 4, 74, N=7, span=(a, a + 0.213)
            )
    for i in range(4):
        r = 0.72 - i * 0.105
        rod(
            [0, i * 0.048, 0.01],
            [0, 0.045 + i * 0.048, 0.01],
            r,
            iron if i % 2 else coal,
            7,
            0,
            48,
        )
        ring(
            [0, 0.035 + i * 0.048, 0.01],
            r,
            0.008,
            arc if i != 2 else orange,
            4,
            0,
            Y,
            60,
        )
    for i in range(18):
        a = i * tau / 18
        box(
            [cos(a) * 0.786, 0.042, sin(a) * 0.786],
            (0.32, 0.082, 0.222),
            iron,
            1,
            0,
            0.018,
            ry(-a),
        )
    for s in [-1, 1]:
        x = s * 1.47
        box([x, 1.7, 0.46], (0.31, 3.4, 0.62), wine, 7, bevel=0.04)
        for a in [-0.096, 0.096]:
            rod([x + a, 0.106, 0.11], [x + a, 3.32, 0.11], 0.038, tin, 2)
        for y in [1.45, 1.906]:
            box([x, y, 0.015], (0.42, 0.218, 0.39), iron, 7, bevel=0.026)
            box([x, y, -0.182], (0.31, 0.019, 0.022), orange, 4)
            for z in [0.16, 0.69]:
                ram([x, y, z], [x * 0.46, y + 0.64, z + 0.15], 0.046)
        for i in range(13):
            q = V([R(0.29, 1.36) * s, 3.78, R(0.2, 1.21)])
            p = V([x, R(0.35, 2.46), R(0.28, 0.53)])
            cable(
                [
                    p,
                    p + [s * R(0.1, 0.7), -R(0.25, 1.24), 0.24],
                    q + [s * 0.71, -1.0, 0.36],
                    q,
                ],
                R(0.009, 0.041),
                rng.choice([ink, coal, wine, brass]),
                1,
            )
        for i in range(4):
            a = V([s * (0.17 + i * 0.056), 0.13, 0.03])
            cable(
                [
                    a,
                    a + [s * 0.16, 0.16, -0.84],
                    a + [s * 0.86, -0.19, -1.28],
                    a + [s * 1.4, 0, -0.24],
                ],
                0.019,
                ink if i else wine,
                1,
            )
    box([0, 0.374, -0.53], (0.62, 0.25, 0.048), ink, 0, bevel=0.021)
    plate([0, 0.374, -0.557], 0.58, 0.18, 4)
    # Twin overhead injection units and clamps.
    for s in [-1, 1]:
        x = s * 0.26
        ram([x, 2.29, 0.24], [x, 3.75, 0.24], 0.085)
        for i in range(8):
            ring(
                [x, 2.51 + i * 0.035, 0.24],
                0.107,
                0.011,
                iron if i > 0 else arc,
                1 if i > 0 else 4,
                0,
                Y,
                20,
            )
        for i in range(4):
            j = R(-0.09, 0.09)
            cable(
                [
                    [x + j, 2.4, 0.23],
                    [x + j, 2.24, 0.04],
                    [x * 0.26 + j, 2.15, 0.032],
                    [x * 0.29, 1.98, 0.057],
                ],
                R(0.007, 0.014),
                [ink, brass, coal, ink][i],
                1,
            )
        ram([x, 2.7, 0.24], [x * 2.1, 2.73, -0.111], 0.055)
        rod([x * 2.1, 2.72, -0.111], [x * 2.1, 2.36, -0.111], 0.027, iron)
        ball([x * 2.1, 2.36, -0.111], (0.117, 0.063, 0.112), coal)
        ball([x * 2.1, 2.322, -0.111], (0.101, 0.021, 0.099), arc, 4)


def cold_bank():
    for j, x in enumerate([1.27, 1.65, 2.03, 2.41, 2.79]):
        p = V([x, 1.37, -2.54])
        for y, r, c, k in [
            (-0.32, 0.18, coal, 1),
            (-0.25, 0.162, tin, 2),
            (-0.212, 0.157, arc, 4),
            (0.216, 0.147, arc, 4),
            (0.24, 0.175, iron, 7),
            (0.29, 0.154, coal, 2),
            (0.307, 0.108, brass, 2),
        ]:
            rod(p + Y * y, p + Y * (y + 0.027), r, c, k, N=24)
        tube([p - 0.22 * Y, p + 0.23 * Y], 0.152, (0.8, 0.99, 1.0), 9, N=42)
        for x0 in [-0.138, 0.138]:
            rod(p + X * x0 - 0.29 * Y, p + X * x0 + 0.24 * Y, 0.009, brass, 2)
        # Optics sit on forks inside a chilled liquid bath.
        rod(p - Y * 0.221, p, 0.009, tin, 2)
        lens = p + V([0.008 * sin(j), 0, -0.027])
        ball(lens + 0.066 * Z, 0.087, ivory, 3, N=24)
        iris(lens, 0, 1.9, False)
        for off in [-0.084, 0.084]:
            cable(
                [
                    p + [off, 0.28, 0],
                    p + [off, 0.6, 0],
                    p + [-off, 0.3, 0.36],
                    p + [0, 1.12, 0.76],
                ],
                0.011,
                ink,
                1,
            )
        for k in range(15):
            ball(
                p + [R(-0.088, 0.094), R(-0.182, 0.195), R(-0.113, 0.03)],
                R(0.002, 0.007),
                tin,
                2,
                N=6,
            )
        for k in range(13):
            a = R(pi, tau)
            q = p + V([0.17 * cos(a), 0.236, 0.17 * sin(a)])
            tube(
                [q, q - Y * 0.027, q - Y * R(0.038, 0.152)],
                [0.018, 0.011, 0.0006],
                frost,
                17,
                N=6,
            )
        rod(p - 0.34 * Y, p - 0.28 * Y, 0.188, iron, 7)
    box([2.05, 0.52, -2.54], (2.14, 1.04, 0.71), coal, 7, bevel=0.04)
    box([2.04, 1.01, -2.54], (2.28, 0.08, 0.79), iron, 1, bevel=0.02)
    for i in range(7):
        x = 1.161 + i * 0.295
        box([x, 0.75, -2.927], (0.255, 0.34, 0.039), iron, 7, bevel=0.013)
        for k in range(4):
            box([x, 0.79 - 0.047 * k, -2.952], (0.172, 0.013, 0.012), ink, 0)
        box([x, 0.867, -2.958], (0.176, 0.009, 0.01), arc if i % 3 else orange, 4)
    plate([1.99, 0.41, -2.951], 1.55, 0.32, 2)


def room():
    box([0, -0.094, -3], (7, 0.152, 16), ink, 0)
    for i in range(-4, 4):
        for j in range(-12, 4):
            box(
                [0.88 * (i + 0.5), -0.02, 0.94 * (j + 0.5)],
                (0.875, 0.04, 0.935),
                (0.056, 0.066, 0.072),
                16,
            )
    for s in [-1, 1]:
        x = 3.48 * s
        box([x, 1.99, -3], (0.16, 4.0, 16), ink, 0)
        for i in range(14):
            z = -10 + i * 0.96
            box([x - 0.12 * s, 1.916, z], (0.28, 3.832, 0.137), iron, 7)
            box([x - 0.09 * s, 1.794, z + 0.46], (0.11, 3.4, 0.86), coal, 7)
            for a in range(4):
                box(
                    [x - 0.17 * s, 0.47 + a * 0.829, z + 0.464],
                    (0.063, 0.626, 0.707),
                    iron,
                    7,
                    bevel=0.024,
                )
            for a in range(3):
                y = R(0.39, 3.15)
                box(
                    [x - 0.209 * s, y, z + 0.446],
                    (0.039, 0.025, R(0.27, 0.72)),
                    rng.choice([orange, red, arc]),
                    4,
                )
        for k in range(6):
            y = 0.33 + 0.135 * k
            x0 = s * (3.16 - 0.27 * (k % 2))
            rod([x0, y, 3.4], [x0, y, -10.6], 0.061, iron if k % 3 else brass, 7)
            for z in range(-10, 4):
                rod([x0, y, z], [x0, y, z + 0.066], 0.085, tin, 1, N=10)
        for z in [-8, -5.3, -1.63, 1.03, 2.75]:
            a = V([s * 2.44, 0, z])
            rod(a, a + Y * 3.79, 0.19, iron, 7, N=19)
            for y in [0.1, 0.23, 1.0, 2.3, 2.74, 2.85, 3.44]:
                ring(a + Y * y, 0.205, 0.033, brass if y == 2.74 else tin, 1, 0, Y, 18)
            for f in [-0.175, 0.175]:
                rod(
                    a + [f, 0.3, -0.16],
                    a + [f, 2.82, -0.16],
                    0.025,
                    arc if z > -6 else red,
                    4,
                )
            for i in range(5):
                p = a + V([R(-0.13, 0.13), 3.69, R(-0.19, 0.18)])
                cable(
                    [
                        p,
                        p + [-s * 1.2, -2.0, -0.18],
                        a + [s * 0.38, 1.3, 0.1],
                        a + [s * 0.11, 0.55, 0.2],
                    ],
                    R(0.009, 0.033),
                    rng.choice([ink, wine, iron]),
                    1,
                )
        for k in range(3):
            x = s * (1.58 + k * 0.108)
            rod([x, 3.48, -10.1], [x, 3.48, 3.1], 0.052, iron, 1)
            for i in range(5):
                z = -9 + i * 2.4 + R(0, 0.4)
                y = R(-0.5, -1.5)
                q = V([x, 3.46, z])
                cable(
                    [
                        q,
                        q + [s * 0.2, y, 0.38],
                        q + [s * 0.1, y + 0.08, 1.9],
                        q + Z * 2.5,
                    ],
                    0.012,
                    rng.choice([iron, ink, brass]),
                    1,
                )
        for i in range(21):
            box([s * 1.27, 0.012, -9.2 + i * 0.51], (0.106, 0.025, 0.47), iron, 7)
            box(
                [s * 1.27, 0.028, -9.2 + i * 0.51],
                (0.021, 0.006, 0.34),
                arc if i > 6 else orange,
                4,
            )
    box([0, 3.936, -3], (7, 0.142, 16), coal, 0)
    for i in range(14):
        z = 3.0 - i * 0.948
        box([0, 3.727, z], (6.93, 0.24, 0.19), iron, 7)
        if i % 2 == 0:
            for k in [-1, 0, 1]:
                rod(
                    [-0.75, 3.56, z + 0.074 * k],
                    [0.75, 3.56, z + 0.074 * k],
                    0.025,
                    arc if z > -5.8 else orange,
                    4,
                )
    for i in range(17):
        x = -3.2 + 0.4 * i
        rod([x, 0, 3.11], [x, 3.95, 3.11], 0.153, iron, 7)
        for y in [0.25, 1.6, 3.1]:
            ring([x, y, 3.11], 0.158, 0.029, tin, 1, 0, Y, 14)
        if i % 4 != 0:
            box([x + 0.18, 2.091, 2.967], (0.106, 2.81, 0.12), V(arc) * 0.53, 4)
    for y in np.arange(0.46, 3.61, 0.11):
        box([0, y, 2.82], (6.54, 0.045, 0.158), coal, 1)
    box([0, 1.95, 3.45], (7.2, 4.1, 0.19), ink, 0)
    box([0, 1.95, -10.9], (7.2, 4.1, 0.19), ink, 0)
    # Pressure bulkhead. Both leaves retract into the flanking walls.
    for i, s in enumerate([-1, 1]):
        box([s * 2.437, 1.94, -6.18], (2.12, 3.88, 0.35), iron, 7)
        box([s * 1.367, 1.49, -6.315], (0.184, 2.98, 0.264), coal, 1, bevel=0.035)
        box([s * 1.367, 1.49, -6.456], (0.037, 2.81, 0.035), red, 4)
        x = s * 0.711
        box([x, 1.337, -6.18], (1.42, 2.674, 0.13), iron, 7, 75 + i, 0.034)
        for k in range(4):
            box(
                [x, 0.355 + k * 0.653, -6.282],
                (1.21, 0.581, 0.083),
                coal,
                7,
                75 + i,
                0.036,
            )
        for t in range(12):
            box(
                [x - 0.551 + 0.1 * t, 0.3, -6.335],
                (0.044, 0.17, 0.02),
                brass,
                1,
                75 + i,
                rot=rz(-0.38),
            )
        box([s * 0.059, 1.33, -6.36], (0.022, 2.61, 0.03), orange, 4, 75 + i)
        plate([x, 1.656, -6.332], 1.18, 0.35, 3 if i else 1, 75 + i)
        plate([s * 1.96, 1.94, -6.383], 0.86, 0.28, 5)
        for k in range(6):
            box([s * 1.91, 0.92 + k * 0.124, -6.383], (0.74, 0.066, 0.03), ink, 0)
    box([0, 3.3, -6.18], (3.21, 1.26, 0.33), ink, 0)
    plate([0, 3.02, -6.37], 2.59, 0.663, 0)
    for s in [-1, 1]:
        plate([s * 2.09, 2.77, 0.71], 1.38, 0.41, 3 if s > 0 else 7)
        box([s * 2.09, 2.77, 0.78], (1.46, 0.46, 0.1), ink, 0)
    # Banks of salvaged hardware, gauge faces and specimen tanks.
    for z in [-4.89, -3.01, -0.8, 1.58]:
        for s in [-1, 1]:
            if s > 0 and z in (-3.01, -0.8):
                continue
            p = V([s * 2.25, 0.557, z])
            box(p, (1.245, 1.114, 1.27), iron, 7, bevel=0.046)
            plate(p + [0, 0.126, -0.647], 0.94, 0.28, 6 if z > 0 else 7)
            for i in range(3):
                a = p + [i * 0.37 - 0.37, 0.61, 0]
                h = R(0.51, 1.33)
                rod(a, a + h * Y, 0.166, coal, 1)
                for y in [0, h * 0.71, h]:
                    ring(a + y * Y, 0.162, 0.026, brass, 1, 0, Y, 16)
                for f in [-0.08, 0, 0.08]:
                    rod(
                        a + [f, 0.04, -0.159],
                        a + [f, h * 0.66, -0.159],
                        0.009,
                        arc if i != 1 else red,
                        4,
                        N=6,
                    )
                cable(
                    [a + h * Y, a + Y * (h + 1), a + [s, 1.9, 0.06], a + [s, 0.38, 0]],
                    0.029,
                    ink,
                    1,
                )
    cold_bank()
    bench()
    alcove()
    equipment()
    jig()


if __name__ == "__main__":
    materials()
    head(*courier())
    body()
    room()
    a = np.concatenate(vs)
    f = np.concatenate(fs)
    assert np.isfinite(a["v"]).all() and f.max() < len(a)
    a.tofile(out / "vertices.bin")
    f.tofile(out / "indices.bin")
    print(len(a), "vertices", len(f), "triangles")
