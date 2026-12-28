"""Dress the original Meshwright person in orange wool and olive waxed canvas."""

from foundry import Model
from mesh import norm, np
from scipy.spatial.transform import Rotation


def walker(scene, src):
    m = Model(src / "courier.glb")
    bank = np.fromfile(src / "motion.bin", "<f")
    count = int(bank[0])
    pivot = bank[3 : 3 + 3 * count].reshape(-1, 3)
    idle = bank[3 + 3 * count :].reshape(64, count, 7)[35]
    turns = Rotation.from_quat(idle[:, 3:]).as_matrix()
    orange = (1.0, 0.112, 0.004)
    olive = (0.064, 0.062, 0.028)
    for node, a, f in m.parts():
        name = node["name"]
        if name.startswith(("band", "trim", "zip")):
            continue
        p = a["POSITION"]
        if name == "body":
            f = f[(p[:, 1] > 1.469)[f].any(1)]
        j = a["JOINTS_0"]
        w = a["WEIGHTS_0"][:, :, None]

        def apply(x, j=j):
            return np.einsum("ijkl,ijl->ijk", turns[j], x)

        q = ((apply(p[:, None] - pivot[j]) + idle[j, :3]) * w).sum(1)
        normal = norm((apply(a["NORMAL"][:, None]) * w).sum(1))
        k = 11
        hue = olive
        if name == "body":
            hue = a["COLOR_0"][:, :3].copy()
            hue[p[:, 1] < 1.46] = (0.025, 0.02, 0.012)
            k = 13
        if name == "shell" or name == "hood_edge":
            hue = orange
            k = 12
        if name.startswith(("strap", "boot", "cuff")):
            hue = (0.029, 0.02, 0.011)
        if name == "nara_rig_mesh":
            if p[:, 1].mean() > 1.52:
                hue = (0.046, 0.022, 0.012)
                k = 8
            elif p[:, 1].mean() > 1.04:
                continue
        if name.startswith(("sleeve", "cuff")):
            joint = 6 if name.endswith("Left") else 8
            scene.add(
                q,
                normal,
                hue,
                f,
                k,
                joint,
                uv=a["TEXCOORD_0"],
                blend=(joint + 1, (1.183 - q[:, 1]) / 0.1),
            )
        else:
            scene.add(q, normal, hue, f, k, 3, uv=a["TEXCOORD_0"])
    # Ribbed watch cap, rolled cuff, and a well-used day pack.
    for y, r, w in [(1.686, 0.127, 0.132), (1.656, 0.070, 0.141)]:
        scene.globe([0.007, y, 0.065], (w, r, w * 1.023), orange, 14, 3, ns=56)
    scene.globe(
        [0, 1.243, -0.178], (0.183, 0.233, 0.108), (0.066, 0.056, 0.028), 11, 3, ns=48
    )
    scene.globe(
        [0, 1.355, -0.204], (0.190, 0.110, 0.109), (0.108, 0.081, 0.041), 11, 3, ns=48
    )
    for side in (-1, 1):
        scene.tube(
            [
                (side * 0.104, y, z)
                for y, z in [
                    (1.459, -0.19),
                    (1.425, -0.248),
                    (1.353, -0.301),
                    (1.265, -0.259),
                    (1.15, -0.257),
                    (1.072, -0.22),
                ]
            ],
            0.014,
            (0.037, 0.021, 0.009),
            11,
            3,
        )
    scene.globe(
        [0.007, 1.535, 0.013], (0.103, 0.096, 0.097), (0.074, 0.038, 0.014), 11, 3
    )

    # A pair of field binoculars held between two insulated gloves.
    for side in [-1, 1]:
        scene.globe(
            (side * 0.117, -0.03, 0.006),
            (0.052, 0.058, 0.071),
            (0.024, 0.021, 0.012),
            11,
            10,
        )
        scene.globe(
            (side * 0.082, 0.012, -0.01),
            (0.023, 0.024, 0.056),
            (0.041, 0.037, 0.022),
            11,
            10,
        )
        scene.tube(
            [
                (side * 0.044, 0, -0.088),
                (side * 0.057, 0, -0.055),
                (side * 0.067, 0, 0.106),
            ],
            [0.026, 0.043, 0.041],
            (0.013, 0.016, 0.012),
            11,
            10,
            22,
        )
        scene.globe(
            (side * 0.067, 0, 0.106),
            (0.041, 0.041, 0.007),
            (0.018, 0.037, 0.054),
            8,
            10,
        )
    scene.globe((0.0, 0.0, 0.0), (0.049, 0.028, 0.073), (0.033, 0.031, 0.018), 11, 10)
