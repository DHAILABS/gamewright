from parts import (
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
    ink,
    iron,
    ivory,
    mesh,
    np,
    orange,
    ram,
    red,
    ring,
    rod,
    rz,
    sin,
    tau,
    tin,
    tube,
    unit,
    white,
    wine,
)

# The porcelain shell is cut from the courier's Meshwright facial mesh.
# A second optical axis and a hollowed socket leave room for the iris assemblies.
H = V([0, 1.86, 0])


def mask(v, ix):
    f = ix[(v[ix[:, 0], 11] == 10) & (v[ix, 1].min(1) > 1.532)]
    p = (v[:, :3] - [0, 1.6557, 0.054]) * [-1.5, 1.5, -1.5] + H
    n = v[:, 3:6] * [-1.0, 1.0, -1.0]
    x, y, z = (p[f].mean(1) - H).T
    rad = np.hypot((abs(x) - 0.051) / 1.06, y)
    keep = (z < -0.034) & (abs(x) < 0.119) & (y < 0.155) & (rad > 0.032)
    for sid, s in enumerate([-1, 1]):
        part = f[keep & (s * x >= 0)]
        used, ids = np.unique(part, return_inverse=True)
        a = p[used].copy()
        a[:, 1] = np.minimum(a[:, 1], H[1] + 0.141)
        a[:, 2] = np.minimum(a[:, 2], -0.054)
        a[:, 0] = np.minimum(s * a[:, 0], 0.125) * s
        a[:, 0] = s * np.maximum(0.00055, s * a[:, 0])
        # Seat the cut edge on a machined circular rim, including a small
        # bevel. The original face topology follows the folds of a human lid.
        delta = a - (H + [s * 0.051, 0.0, 0.0])
        r = np.linalg.norm(delta[:, :2], axis=1)
        near = r < 0.045
        a[near, :2] += (
            delta[near, :2]
            * (np.maximum(0.0, 0.0336 - r[near]) / np.maximum(0.0001, r[near]))[:, None]
        )
        a[:, 2] += np.clip((0.043 - r) / 0.009, 0.0, 1.0) * (-0.14 - a[:, 2])
        d = a - H
        u = np.stack([d[:, 0], d[:, 1]], axis=1)
        # Soft pewter lips and a charcoal perimeter around the optical ports.
        lips = np.exp(
            -(((d[:, 1] + 0.095 - 0.008 * (d[:, 0] / 0.04) ** 2) / 0.013) ** 2)
            - (d[:, 0] / 0.042) ** 4
        )
        rim = np.clip((0.044 - np.hypot(abs(d[:, 0]) - 0.051, d[:, 1])) * 110, 0, 1)
        col = (
            V([0.76, 0.77, 0.70])
            * (1 - 0.8 * lips[:, None])
            * (1 - 0.91 * rim[:, None])
        )
        mesh(a, n[used], ids, col, 3, 60 + sid, u)
        mesh(a + 0.003 * Z, -n[used], ids, ink, 0, 60 + sid, u)
        # Join both skins along the exposed border of each half.
        tr = ids.reshape(-1, 3)
        edges = np.vstack([tr[:, [0, 1]], tr[:, [1, 2]], tr[:, [2, 0]]])
        pairs, counts = np.unique(np.sort(edges, axis=1), axis=0, return_counts=True)
        for i, j in pairs[counts == 1]:
            w = unit(np.cross(a[j] - a[i], Z))
            mesh(
                [a[i], a[j], a[j] + Z * 0.003, a[i] + Z * 0.003],
                w,
                [0, 1, 2, 0, 2, 3],
                brass,
                1,
                60 + sid,
            )


def iris(p, j, r=1, live=True):
    # Brass leaf shutter, fibre channels and a sapphire outer lens.
    for z, w, c, k in [
        (0, 0.031, coal, 2),
        (-0.019, 0.029, tin, 2),
        (-0.023, 0.028, ink, 0),
        (-0.026, 0.023, brass, 2),
        (-0.029, 0.021, ink, 1),
        (-0.031, 0.018, iron, 2),
        (-0.032, 0.012, ink, 0),
    ]:
        rod(p + Z * (z + 0.008) * r, p + Z * z * r, w * r, c, k, j, 36)
    for z, w, th, c, k in [
        (-0.019, 0.03, 0.0015, brass, 2),
        (-0.024, 0.026, 0.0014, tin, 2),
        (-0.027, 0.0235, 0.0006, orange, 5),
        (-0.031, 0.018, 0.00084, orange, 5),
        (-0.033, 0.0097, 0.001, orange, 5),
        (-0.033, 0.0078, 0.00053, brass, 2),
    ]:
        ring(p + Z * z * r, w * r, th * r, c, k, j, N=48, segs=5)
    for i in range(48):
        a = tau * i / 48
        u = V([cos(a), sin(a), 0.0])
        col = orange if i % 4 == 0 else brass
        rod(
            p + r * (0.011 * u - Z * 0.0318),
            p + r * (0.016 * u - Z * 0.0318),
            r * 0.00045,
            col,
            5 if i % 4 == 0 else 2,
            j,
            4,
        )
    ball(p - 0.033 * r * Z, V([0.008, 0.008, 0.003]) * r, ink, 18, j, 24)
    ball(
        p + r * V([-0.003, 0.003, -0.036]),
        0.00145 * r,
        arc if live else white,
        4,
        j,
        10,
    )
    ball(p + r * V([0.003, 0.002, -0.036]), 0.00055 * r, white, 4, j, 8)


def head(v, ix):
    mask(v, ix)
    ball(H + [0, 0.015, 0.028], (0.124, 0.159, 0.111), coal, 2, 59, 40)
    ball(H + [0, -0.065, -0.013], (0.09, 0.097, 0.069), ink, 1, 59, 30)
    for i in range(13):
        y = (i - 6) * 0.018
        ring(
            H + [0, y + 0.04, 0.018],
            0.109 - 0.0006 * (i - 5) ** 2,
            0.006,
            iron if i % 3 else brass,
            1,
            59,
            Y,
            26,
        )
    for side, s in enumerate([-1, 1]):
        A = V([0.051 * s, 0, -0.118]) + H
        toward = s * X
        rod(A + 0.1 * Z, A + 0.021 * Z, 0.041, iron, 1, 59, 20)
        for t in range(8):
            ring(
                A + (0.015 + t * 0.009) * Z,
                0.037,
                0.003,
                brass if t % 3 == 0 else tin,
                2,
                59,
                N=22,
            )
        ring(A + 0.012 * Z, 0.032, 0.002, red, 4, 59, N=28)
        iris(A, 62 + side)
        ring(A - Z * 0.026, 0.034, 0.0034, coal, 2, 60 + side, N=56)
        ring(A - Z * 0.028, 0.034, 0.00087, brass, 2, 60 + side, N=56)
        for i in range(12):
            a = tau * i / 12
            ball(
                A - Z * 0.03 + 0.034 * V([cos(a), sin(a), 0]),
                0.00145,
                tin,
                2,
                60 + side,
                8,
            )
        # Welding styluses approach each clavicle along a diagonal rail.
        tip = V([s * 0.303, 1.464, -0.093])
        b = tip + [s * 0.17, 0.322, -0.064]
        rod(tip, tip + (b - tip) * 0.23, 0.006, tin, 2, 77 + side)
        ram(tip + (b - tip) * 0.198, b, 0.019, 77 + side)
        rod(b, b + (b - tip) * 2.8, 0.012, iron, 1, 77 + side)
        for j in range(2):
            cable(
                [
                    b,
                    b + [s * 0.083, 0.22, 0.06],
                    b + [s * 0.126, 0.16, 0.24],
                    b + [s * 0.35, 0.657, 0.12],
                ],
                0.006 + j * 0.002,
                wine if j else ink,
                1,
                77 + side,
            )

        for i in range(4):
            a = tau * i / 4 + 0.79
            arm = V([cos(a), sin(a), 0])
            tube(
                [
                    A + 0.032 * arm - 0.012 * Z,
                    A + 0.034 * arm - 0.025 * Z,
                    A + 0.025 * arm - 0.048 * Z,
                    A - 0.091 * Z,
                ],
                0.004,
                tin,
                2,
                64 + side,
            )
            ball(A + 0.034 * arm - 0.026 * Z, 0.0057, brass, 2, 64 + side)
        ram(A - 0.072 * Z, A - 0.446 * Z, 0.022, 64 + side)
        rod(A - 0.43 * Z, A - 1.32 * Z, 0.012, tin, 2, 64 + side)
        for i in range(3):
            y = -0.108 + i * 0.021
            rod(
                H + [s * 0.018, y, -0.087],
                H + [s * 0.095, y + 0.049, -0.05],
                0.009,
                tin,
                2,
                59,
            )
        for w, r, c in [
            (0.122, 0.064, coal),
            (0.142, 0.055, tin),
            (0.146, 0.052, ink),
            (0.15, 0.035, brass),
            (0.154, 0.026, iron),
            (0.156, 0.009, arc),
        ]:
            rod(
                H + toward * (w - 0.016),
                H + toward * w,
                r,
                c,
                4 if c == arc else 2,
                59,
                26,
            )
        for radius in [0.042, 0.054]:
            ring(
                H + toward * 0.148,
                radius,
                0.0018,
                orange if radius < 0.05 else tin,
                5 if radius < 0.05 else 2,
                59,
                X,
                30,
            )
        for i in range(10):
            a = tau * i / 10
            ball(
                H + toward * 0.146 + 0.048 * V([0, sin(a), cos(a)]),
                0.003,
                tin,
                2,
                59,
                8,
            )
        for i in range(7):
            cable(
                [
                    H + [s * (0.061 + 0.009 * i), 0.103, 0.01],
                    H + [s * (0.15 + 0.018 * i), 0.34, 0.19],
                    H + [s * (0.17 + 0.016 * i), 0.27, 0.42],
                    H + [s * (0.05 + 0.032 * i), 0.58, 0.46],
                ],
                0.005 + i * 0.00046,
                [ink, coal, brass, wine][i % 4],
                1,
                59 + 0,
            )
        # Lateral carriers keep hold of the moving plates until their catches close.
        p = H + V([s * 0.109, 0.046, -0.095])
        for i in [-1, 1]:
            rod(p + Y * i * 0.022, p + toward * 0.053, 0.007, tin, 2, 72 + side)
            ball(p + Y * i * 0.022, 0.01, coal, 1, 72 + side)
        ram(p + toward * 0.046, p + toward * 0.442, 0.027, 72 + side)
        rod(p + toward * 0.39, p + toward * 1.08, 0.019, tin, 2, 72 + side)
        for k in range(3):
            cable(
                [
                    p + toward * 0.26,
                    p + toward * 0.38 + Y * (0.22 + k * 0.025),
                    p + toward * 0.53 + Y * (0.24 + k * 0.025),
                    p + toward * 0.57,
                ],
                0.006,
                ink if k != 1 else wine,
                0,
                72 + side,
            )
        for j in range(5):
            x = 0.03 * j - 0.065
            cable(
                [
                    H + [s * 0.109, x, 0],
                    H + [s * (0.126 + 0.012 * j), x - 0.05, 0.085],
                    H + [s * 0.16, -0.25, 0.16],
                    H + [s * 0.08, -0.29, 0.076],
                ],
                0.006,
                [brass, iron, wine][j % 3],
                2,
                59,
            )
    for i in range(11):
        box(
            H + [0, 0.112 - i * 0.022, -0.093],
            (0.068, 0.012, 0.013),
            iron,
            1,
            59,
            0.003,
        )
        for s in [-1, 1]:
            ball(H + [s * 0.024, 0.111 - i * 0.022, -0.102], 0.004, brass, 2, 59, 8)


def body():
    # Diamond-section pelvis, articulated spine, pressure manifolds.
    rod([0, 0.45, 0.03], [0, 1.83, 0.03], 0.069, coal, 1, 0, 24)
    for i in range(32):
        y = 0.53 + i * 0.038
        r = 0.106 + 0.022 * sin(i * 0.6) if y < 1.51 else 0.067
        rod([0, y, 0.03], [0, y + 0.026, 0.03], r, iron if i % 4 else brass, 2, 0, 20)
        ring([0, y, 0.03], r, 0.005, tin, 2, 0, Y, 20)
    box([0, 0.68, 0.021], (0.365, 0.215, 0.25), iron, 2, 0, 0.065)
    for i in range(8):
        box([0, 0.62 + i * 0.026, -0.122], (0.109, 0.014, 0.02), coal, 1, 0, 0.005)
    for side, s in enumerate([-1, 1]):
        U = s * X
        shoulder = V([s * 0.352, 1.438, 0.013])
        elbow = V([s * 0.506, 1.03, -0.03])
        wrist = V([s * 0.503, 0.693, -0.114])
        socket = V([s * 0.187, 1.378, 0.034])
        joint = 66 + side
        for i in range(5):
            y = 1.095 + 0.064 * i
            a = V([s * 0.065, y, 0.045])
            b = V([s * (0.18 + 0.023 * i), y + 0.092, -0.064])
            ram(a, b, 0.032)
            cable(
                [a - 0.12 * Z, a + U * 0.17 - 0.268 * Z, b - 0.06 * Z, b],
                0.018,
                brass if i % 2 else tin,
                2,
            )
            cable(
                [a - 0.09 * Z, a + U * 0.17 - 0.212 * Z, b, b + 0.1 * Z], 0.014, coal, 1
            )
        for i in range(7):
            a = V([s * (0.055 + i * 0.009), 0.64, -0.061])
            b = V([s * (0.034 + i * 0.018), 1.35, -0.074])
            cable(
                [a, a + U * 0.105 + Y * 0.22 - Z * 0.137, b - Y * 0.26 + Z * 0.021, b],
                0.012,
                [coal, brass, iron, wine, ink][i % 5],
                1,
            )
        ram([s * 0.112, 0.651, 0.025], [s * 0.235, 1.315, 0.018], 0.045)
        ram([s * 0.044, 1.672, 0.011], socket, 0.031)
        rod(socket, shoulder, 0.056, iron, 1)
        for i in range(5):
            ring(
                socket + U * (0.032 + 0.019 * i),
                0.073,
                0.007,
                brass if i == 4 else iron,
                2,
                0,
                X,
                20,
            )
        # Paired sculpted rib shields slide into the sternum.
        for i in range(3):
            a = V([s * (0.139 + i * 0.018), 1.21 + i * 0.075, -0.137])
            box(
                a,
                (0.152 + i * 0.018, 0.066, 0.096),
                ivory,
                3,
                70 + side,
                0.021,
                rz(s * 0.335),
            )
            box(
                a + [s * 0.038, 0.013, -0.05],
                (0.043, 0.009, 0.003),
                coal,
                0,
                70 + side,
                rot=rz(s * 0.335),
            )
            for stud in [-1, 1]:
                ball(
                    a + [s * 0.055 * stud, stud * 0.014, -0.047],
                    0.006,
                    brass,
                    2,
                    70 + side,
                    8,
                )
        for p, r in [(shoulder, 0.097), (elbow, 0.067), (wrist, 0.042)]:
            ball(p, r, coal, 2, joint, 20)
            for w, co in [
                (1, iron),
                (0.86, tin),
                (0.76, coal),
                (0.55, brass),
                (0.4, ink),
                (0.23, orange),
            ]:
                rod(
                    p - 0.58 * r * Z,
                    p - Z * r * (1.3 - w * 0.4),
                    w * r * 0.76,
                    co,
                    5 if w == 0.23 else 2,
                    joint,
                    18,
                )
        for m, (a, b) in enumerate([(shoulder, elbow), (elbow, wrist)]):
            ram(a, b, 0.066 if not m else 0.052, joint, brass if m else iron)
            for off in [s * 0.047, -s * 0.047]:
                ram(a + [off, 0, -0.014], b + [off, 0, -0.019], 0.017, joint)
            cable([a, a + U * 0.17, b + U * 0.128, b], 0.013, coal, 0, joint)
            box(
                (a + b) * 0.5 - Z * 0.062,
                (0.099, 0.193, 0.046),
                ivory,
                3,
                joint,
                0.016,
                rz(s * 0.36 * (1 - m)),
            )
            for i in range(6):
                t = 0.61 + 0.036 * i
                ring(
                    a * (1 - t) + b * t,
                    0.056 - 0.009 * m,
                    0.004,
                    brass if i % 2 else ink,
                    2,
                    joint,
                    Y,
                    14,
                )
        ball(wrist + [0, -0.069, 0], (0.057, 0.079, 0.043), iron, 2, joint, 14)
        for i in range(5):
            a = wrist + V([s * (i - 2) * 0.024, -0.103, -0.005])
            for segment in range(3):
                b = a + V(
                    [
                        s * (i - 2) * 0.003,
                        -0.037 * (1 - abs(i - 2) * 0.09),
                        -0.004 - 0.012 * segment,
                    ]
                )
                rod(a, b, 0.009, tin, 2, joint, 8)
                ball(a, 0.012, coal, 1, joint, 8)
                a = b
            ball(a, 0.008, ivory, 3, joint, 8)
        arm = shoulder + U * 0.086
        ram(arm, arm + U * 0.53, 0.051, 68 + side)
        rod(arm + U * 0.5, arm + U * 1.79, 0.023, tin, 2, 68 + side)
        for i in range(3):
            box(
                arm + U * (0.32 + 0.073 * i),
                (0.04, 0.14, 0.14),
                wine,
                7,
                68 + side,
                0.012,
            )
        # The lower chassis is still on the transfer pallet.
        ram([s * 0.14, 0.17, 0.06], [s * 0.13, 0.62, 0.05], 0.088)
        for i in range(3):
            cable(
                [
                    [s * 0.136, 0.61, 0.06],
                    [s * 0.307, 0.44, 0.02],
                    [s * 0.35, 0.21, 0.05],
                    [s * 0.27, 0.12, 0.02],
                ],
                0.013 + i * 0.003,
                iron,
                1,
            )
    p = V([0, 1.321, -0.198])
    for w, z, c, k in [
        (0.116, 0.032, coal, 1),
        (0.103, 0.016, tin, 2),
        (0.096, 0.013, brass, 2),
        (0.091, 0.009, ink, 0),
        (0.066, 0.005, arc, 5),
        (0.057, 0.002, iron, 2),
        (0.042, 0.0, ink, 1),
    ]:
        rod(p + Z * (z + 0.045), p + Z * z, w, c, k, 0, 36)
    for i in range(18):
        a = i * tau / 18
        box(
            p + V([cos(a), sin(a), 0]) * 0.08,
            (0.016, 0.007, 0.013),
            arc if i % 3 else brass,
            5 if i % 3 else 2,
            0,
            rot=rz(a),
        )
    ball(p, (0.034, 0.034, 0.018), arc, 5, 0, 24)
    ring(p, 0.033, 0.002, white, 5)
