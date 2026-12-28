"""Adult bull. The bell, shoulder hump, branching antlers and overhanging muzzle
are modeled into the silhouette. +X forward, with the head turned towards -Z."""

from mesh import Rotation, Sculpture, grid, norm, np, rng, spin
from scipy.interpolate import CubicSpline


def bull(scene, base):
    base = np.asarray(base)
    coat = Sculpture((-1.3, -0.1, -0.55), (2, 2.4, 0.55), 0.012)
    rot = lambda angle: Rotation.from_euler("z", angle).as_matrix().T
    for p, r, k, a in [
        ((-0.16, 1.30, 0), (0.96, 0.46, 0.399), 0.1, 0),
        ((-0.78, 1.32, 0), (0.429, 0.47, 0.35), 0.12, -0.06),
        ((0.46, 1.40, 0), (0.452, 0.553, 0.364), 0.136, -0.13),
        ((0.235, 1.766, 0), (0.46, 0.223, 0.22), 0.096, 0.22),
        ((0.829, 1.602, 0), (0.513, 0.348, 0.258), 0.108, 0.28),
        ((1.0, 1.60, 0), (0.30, 0.284, 0.213), 0.068, 0.64),
        ((1.21, 1.755, 0), (0.25, 0.282, 0.201), 0.068, -0.32),
        ((1.438, 1.661, 0), (0.389, 0.16, 0.135), 0.054, -0.583),
        ((1.701, 1.422, 0), (0.192, 0.163, 0.15), 0.023, -0.70),
        ((1.484, 1.404, 0), (0.30, 0.092, 0.110), 0.024, -0.455),
        ((1.107, 1.282, 0), (0.057, 0.205, 0.048), 0.04, 0.074),
        ((1.071, 1.151, 0), (0.066, 0.107, 0.048), 0.025, 0.08),
        ((-1.144, 1.436, 0), (0.079, 0.178, 0.073), 0.032, -0.32),
    ]:
        coat.lobe(p, r, k, rot(a))
    for side in (-1, 1):
        coat.lobe((1.68, 1.357, 0.083 * side), (0.149, 0.134, 0.074), 0.03, rot(-0.54))
        coat.lobe(
            (1.296, 1.836, 0.155 * side), (0.118, 0.053, 0.054), 0.041, rot(-0.30)
        )
        coat.lobe((1.244, 1.617, 0.119 * side), (0.148, 0.155, 0.062), 0.042, rot(0.13))
        z = side * 0.223
        for front in [True, False]:
            offset = side * (0.11 if front else -0.106)
            x = 0.493 if front else -0.766
            knee = x + (0.045 if front else -0.125) + offset
            toe = knee + (0.041 if front else 0.093) + offset * 0.37
            hock = knee - (0.02 if front else 0.036)
            upper = x + (-0.001 if front else 0.143)
            coat.lobe(
                (x, 1.235, z * 0.93),
                (0.26 if front else 0.293, 0.437, 0.162),
                0.085,
                rot(0.0 if front else -0.25),
            )
            coat.limb((x, 1.25, z), (upper, 0.86, z), 0.138, k=0.08)
            coat.limb((upper, 0.96, z), (knee, 0.54, z), 0.094, k=0.052)
            coat.lobe((knee, 0.534, z), (0.082, 0.096, 0.072), 0.047)
            coat.limb((knee, 0.54, z), (hock + 0.038, 0.173, z), 0.055, k=0.032)
            coat.lobe((hock + 0.038, 0.158, z), (0.065, 0.063, 0.061), 0.029)
            coat.limb((hock + 0.038, 0.167, z), (toe, 0.075, z), 0.051, k=0.024)
            for split in [-1, 1]:
                scene.globe(
                    base + [toe + 0.024, 0.057, z + split * 0.033],
                    (0.093, 0.064, 0.035),
                    (0.031, 0.026, 0.022),
                    8,
                    rot=rot(-0.18),
                )
    p, f, n = coat.surface()
    x, y, z = p.T

    def mask(t):
        return np.clip(t, 0, 1)[:, None]

    def dye(c, d, t):
        return c * (1 - t) + d * t

    c = dye(
        np.array([0.049, 0.024, 0.014]),
        np.array([0.171, 0.116, 0.073]),
        mask((-x + 0.47) * 0.62) * 0.48 + mask((y - 1.43) * 2.05) * 0.36,
    )
    c = dye(c, [0.215, 0.157, 0.098], mask((0.84 - y) * 4.6) * 0.83)
    c = dye(c, [0.021, 0.011, 0.008], mask((x - 0.33) * 2.4) * 0.53)
    c = dye(c, [0.178, 0.105, 0.06], mask((x - 1.19) * 2.2) * 0.79)
    c = dye(c, [0.049, 0.023, 0.013], mask((x - 1.67) * 9))
    c = dye(
        c, [0.24, 0.18, 0.129], mask((x - 1.159) * 4.7) * mask((1.93 - y) * 6) * 0.53
    )
    c = dye(c, [0.34, 0.282, 0.21], mask((x - 1.585) * 5) * mask((1.535 - y) * 6))
    c = dye(c, [0.13, 0.113, 0.097], mask((x - 1.35) * 6.5) * mask((y - 1.41) * 6.4))
    c = dye(c, [0.039, 0.023, 0.018], mask((x - 1.71) * 6) * mask((1.505 - y) * 6))
    c = dye(
        c,
        [0.027, 0.014, 0.01],
        mask(1.0 - ((x - 1.307) / 0.114) ** 2 - ((y - 1.78) / 0.076) ** 2),
    )
    c *= 1 + 0.05 * rng.standard_normal((len(x), 1))
    weight = np.clip((x - 0.70) * 2.27, 0, 1) * np.clip(
        (y - 1.11) * 5 + (x - 0.80) * 2.7, 0, 1
    )
    scene.add(p + base, n, c, f, 4, 1, blend=(2, weight))
    # Broken guard hairs follow the underlying muscle and lengthen at the mane.
    take = rng.choice(np.flatnonzero((y > 0.75) & (x < 1.68)), 67000)
    d = p[take]
    normal = n[take]
    m = d[:, 0]
    length = (
        0.014 + 0.061 * np.exp(-(((m - 0.39) * 2.8) ** 2)) + 0.012 * (m < 0.1)
    ) * (0.32 + 1.18 * rng.random(len(m)))
    direction = norm(
        normal * 0.54
        + np.column_stack(
            [
                np.where(m < 0.88, -0.51, 0.24),
                -np.ones_like(m) * 0.89,
                np.sin(m * 5) * 0.07,
            ]
        )
        + rng.normal(0, 0.156, d.shape)
    )
    direction[d[:, 1] > 1.80] = norm(normal[d[:, 1] > 1.80] * 0.95 + [-0.97, 0.15, 0])
    length *= np.where(m > 1.26, 0.28, 1.0)
    length *= np.where((m > 0.91) & (m < 1.20) & (d[:, 1] < 1.45), 1.84, 1.0)
    across = norm(np.cross(direction, normal)) * rng.uniform(0.0011, 0.003, (len(d), 1))
    start = d + base - normal * 0.002
    hair = np.stack(
        [start - across, start + across, start + direction * length[:, None]], 1
    )
    hair_dye = np.repeat((c[take] * rng.uniform(0.59, 1.5, (len(m), 1))), 3, axis=0)
    hair_dye[2::3] *= 1.46
    scene.add(
        hair.reshape(-1, 3),
        normal.repeat(3, axis=0),
        hair_dye,
        np.arange(len(m) * 3),
        4,
        1,
        blend=(2, weight[take].repeat(3)),
    )

    for s in (-1, 1):

        def at(x, y, z, s=s):
            return base + [x, y, z * s]

        dark = (0.009, 0.004, 0.002)
        # A glossy dark eye inside the raised orbital rim.
        scene.globe(
            at(1.323, 1.794, 0.189), (0.048, 0.026, 0.019), (0.049, 0.019, 0.009), 4, 2
        )
        scene.globe(
            at(1.328, 1.792, 0.201), (0.032, 0.018, 0.014), (0.013, 0.005, 0.002), 8, 2
        )
        scene.globe(
            at(1.337, 1.798, 0.215),
            (0.0048, 0.003, 0.003),
            (0.42, 0.53, 0.61),
            9,
            2,
            ns=12,
        )
        scene.tube(
            [at(1.291, 1.791, 0.207), at(1.322, 1.81, 0.208), at(1.358, 1.799, 0.203)],
            [0.003, 0.005, 0.0015],
            dark,
            4,
            2,
        )
        scene.globe(
            at(1.807, 1.419, 0.117),
            (0.044, 0.023, 0.013),
            (0.016, 0.008, 0.004),
            8,
            2,
            spin(0.53 * s),
        )
        scene.tube(
            [
                at(*q)
                for q in [
                    (1.747, 1.421, 0.141),
                    (1.78, 1.45, 0.14),
                    (1.821, 1.452, 0.117),
                    (1.849, 1.42, 0.093),
                ]
            ],
            [0.005, 0.014, 0.015, 0.006],
            (0.097, 0.069, 0.043),
            4,
            2,
        )
        scene.tube(
            [
                at(*q)
                for q in [
                    (1.49, 1.377, 0.092),
                    (1.55, 1.345, 0.116),
                    (1.617, 1.309, 0.144),
                    (1.694, 1.288, 0.136),
                    (1.756, 1.279, 0.103),
                    (1.79, 1.282, 0),
                ]
            ],
            [0.001, 0.004, 0.004, 0.005, 0.006, 0.003],
            dark,
            4,
            2,
        )
        for j in range(11):
            a = 1.667 + 0.153 * (j / 11)
            scene.tube(
                [at(a, 1.369, 0.134), at(a + 0.022, 1.32, 0.193 + 0.016 * np.sin(j))],
                [0.0015, 0.00024],
                (0.194, 0.149, 0.099),
                4,
                2,
                5,
            )
        t, v = np.mgrid[0:1:21j, -1:1:17j]
        shape = np.sin(t * np.pi) ** 0.78
        # Cupped, fur-lined ears.
        for surface in [-1, 1]:
            ear = np.stack(
                [
                    1.119 - 0.235 * t + (0.059 * v * v + 0.021 * surface) * shape,
                    1.825 + 0.239 * t + 0.117 * v * shape,
                    s * (0.081 + 0.351 * t - 0.066 * v * shape),
                ],
                2,
            )
            colour = (
                np.array([0.194, 0.129, 0.091]) * (1 + 0.66 * abs(v[:, :, None]))
                if surface == 1
                else np.ones_like(ear) * [0.085, 0.056, 0.039]
            )
            scene.add(
                ear.reshape(-1, 3) + base,
                norm(np.cross(*np.gradient(ear, axis=(0, 1)))).reshape(-1, 3) * surface,
                colour.reshape(-1, 3),
                grid(*t.shape),
                4,
                4 if s > 0 else 5,
            )

        # Uneven branching rack, darker at the burr and pale at the tips.
        def antler(pts, r):
            pts = np.array([at(*q) for q in pts])
            t = np.linspace(0, 1, len(pts))
            a = np.linspace(0, 1, len(t) * 5)
            dye = np.array([0.20, 0.116, 0.057]) * (0.69 + 1.31 * a[:, None] ** 2)
            scene.tube(
                CubicSpline(t, pts)(a), np.interp(a, t, r), dye.repeat(14, 0), 5, 2, 13
            )

        antler(
            [
                (1.211, 1.914, 0.09),
                (1.236, 1.980, 0.196),
                (1.224, 2.036, 0.374),
                (1.14, 2.058, 0.539),
                (0.993, 2.101, 0.674),
                (0.89, 2.205, 0.774),
                (0.81, 2.352, 0.816),
            ],
            [0.05, 0.043, 0.057, 0.047, 0.054, 0.031, 0.003],
        )
        antler(
            [
                (1.227, 2.015, 0.33),
                (1.294, 2.063, 0.387),
                (1.39, 2.172, 0.419),
                (1.421, 2.298, 0.428),
            ],
            [0.045, 0.049, 0.029, 0.002],
        )
        antler(
            [(1.36, 2.149, 0.40), (1.437, 2.181, 0.405), (1.487, 2.204, 0.38)],
            [0.023, 0.021, 0.002],
        )
        for j in range(3):
            x = 1.141 - j * 0.079
            z = 0.536 + j * 0.072
            antler(
                [
                    (x, 2.054 + 0.019 * j, z),
                    (x + 0.048, 2.132 + j * 0.015, z + 0.093),
                    (x + 0.075, 2.25 + 0.014 * j, z + 0.142),
                    (x + 0.063, 2.33 + j * 0.042 + 0.033 * s, z + 0.166),
                ],
                [0.044, 0.038, 0.023, 0.003],
            )
        antler(
            [
                (0.96, 2.138, 0.701),
                (0.967, 2.174, 0.826),
                (0.946, 2.195, 0.882),
                (0.92, 2.182, 0.949),
            ],
            [0.031, 0.023, 0.012, 0.002],
        )
