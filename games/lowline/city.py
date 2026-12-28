"""Deterministic district cook. +Y up, +Z down the market, dimensions in metres."""

from foundry import Path, Model, np, sin, cos, tau, json
from random import Random
import sys, struct

out = Path(sys.argv[1])
rng = Random(411)
R = rng.uniform
vertices = bytearray()
indices = bytearray()
vtx = struct.Struct("<15f8B")


def count():
    return len(vertices) // 68


def tri(a, b, c):
    indices.extend(struct.pack("<3I", a, b, c))


def quad(a, b, c, d):
    tri(a, b, c)
    tri(c, d, a)


def pt(p, n, uv, col, kind=0, param=0, gain=1, bone=0):
    vertices.extend(
        vtx.pack(*p, *n, *uv, *col, kind, 0, param, gain, bone, 0, 0, 0, 255, 0, 0, 0)
    )


def face(p, u, v, n, c, k=0, a=0, b=1, j=0):
    i = count()
    for x, y in ((0, 0), (1, 0), (1, 1), (0, 1)):
        pos = tuple(p[t] + (x - 0.5) * u[t] + (y - 0.5) * v[t] for t in range(3))
        pt(pos, n, (x, y), c, k, a, b, j)
    quad(i, i + 1, i + 2, i + 3)


def box(x, y, z, w, h, d, c, k=0, b=1, j=0):
    for s in [-1, 1]:
        face(
            (x, y, z + s * d * 0.5),
            (-s * w, 0, 0),
            (0, -h, 0),
            (0, 0, s),
            c,
            k,
            0,
            b,
            j,
        )
        face(
            (x + s * w * 0.5, y, z), (0, 0, s * d), (0, -h, 0), (s, 0, 0), c, k, 0, b, j
        )
        face((x, y + s * h * 0.5, z), (w, 0, 0), (0, 0, d), (0, s, 0), c, k, 0, b, j)


def pipe(points, r, c, k=0, segs=9, j=0):
    p = np.array(points)
    length = len(p)

    def unit(v):
        return v / (np.linalg.norm(v, axis=-1, keepdims=True) + 1e-10)

    t = unit(np.gradient(p, axis=0))
    u = unit(np.cross(t, np.eye(3)[np.argmin(abs(t[0]))]))
    v = np.cross(t, u)
    ang = np.arange(segs) * tau / segs
    normals = (
        u[:, None, :] * np.cos(ang)[None, :, None]
        + v[:, None, :] * np.sin(ang)[None, :, None]
    )
    positions = p[:, None, :] + normals * np.broadcast_to(r, length)[:, None, None]
    for m in range(length):
        for l in range(segs):
            n = count()
            pt(
                positions[m, l],
                normals[m, l],
                (l / segs, m / (length - 1)),
                c,
                k,
                0,
                1,
                j,
            )
            if m:
                q = n + 1 if l < segs - 1 else n - l
                quad(n, q, q - segs, n - segs)


black = (0.018, 0.021, 0.026)
iron = (0.092, 0.105, 0.134)
nickel = (0.51, 0.55, 0.58)
rust = (0.38, 0.131, 0.052)
cyan = (0.025, 0.75, 1.0)
pink = (1.0, 0.008, 0.16)
warm = (1.0, 0.257, 0.044)
ice = (0.54, 0.87, 1.0)
white = (1.0, 1.0, 1.0)


def insert(model, node, a, idx, offset=(0, 0, 0), flip=1):
    name = node["name"]
    pos = a["POSITION"].copy()
    normal = a["NORMAL"].copy()
    uv = a["TEXCOORD_0"].copy()
    pigment = a["pigment"]
    params = [0, 0, 0, 1]
    n = len(pos)
    bones = np.zeros((n, 4), np.uint8)
    weights = np.zeros((n, 4), np.uint8)
    weights[:, 0] = 255
    if "WEIGHTS_0" in a:
        bones = a["JOINTS_0"] + 1
        w = a["WEIGHTS_0"]
        w = w / np.maximum(w.sum(axis=1)[:, None], 0.00001)
        weights = np.rint(w * 255).astype(np.int32)
        weights[np.arange(n), w.argmax(axis=1)] += 255 - weights.sum(axis=1)
        params[0] = 14
        if name == "body":
            # Remove skin under the suit. Retain head, neck and hands.
            keep = (pos[:, 1] > 1.471) | (np.abs(pos[:, 0]) > 0.458)
            idx = idx[keep[idx].any(axis=1)]
            pigment = a["COLOR_0"][:, :3].copy()
            pigment[pos[:, 1] < 1.45] = (0.048, 0.038, 0.035)
            # Tinted lips, warm cheeks, and a smoked upper lid, anchored in bind space.
            x, y, z = pos.T

            def dye(px, py, pz, rx, ry, rz, col, k):
                mask = (
                    np.exp(
                        -(((abs(x) - px) / rx) ** 2)
                        - ((y - py) / ry) ** 2
                        - ((z - pz) / rz) ** 2
                    )[:, None]
                    * k
                )
                pigment[:] = pigment * (1 - mask) + np.array(col) * mask

            dye(0.009, 1.590, 0.17, 0.017, 0.009, 0.014, (0.22, 0.017, 0.032), 1.0)
            dye(0.036, 1.662, 0.151, 0.024, 0.013, 0.028, (0.025, 0.012, 0.021), 1.0)
            dye(0.047, 1.625, 0.144, 0.018, 0.022, 0.017, (0.48, 0.106, 0.068), 0.55)
            dye(0.026, 1.686, 0.161, 0.037, 0.021, 0.023, (0.15, 0.071, 0.05), 0.71)
            dye(0.009, 1.611, 0.169, 0.009, 0.005, 0.012, (0.055, 0.015, 0.012), 0.81)
            params[0] = 10
            # Lid influence precomputed in rest space for both motion samples.
            lid = np.exp(
                -(((abs(x) - 0.034) / 0.012) ** 4)
                - ((y - 1.661) / 0.006) ** 2
                - ((z - 0.148) / 0.009) ** 2
            )
            uv[:, 1] = lid
            uv[:, 0] = np.sin(pos[:, 1] * 671 + pos[:, 0] * 173)
        elif name == "nara_rig_mesh":
            if pos[:, 1].min() > 1.62:
                params[0] = 11
                uv[:, 0] = (np.abs(pos[:, 0]) - 0.03422) * 37 + 0.5
                uv[:, 1] = (pos[:, 1] - 1.65569) * 37 + 0.5
                pigment = (0.046, 0.29, 0.18)
            elif pos[:, 1].min() > 1.55:
                params[0] = 15
            elif abs(pos[:, 1].mean() - 1.341) < 0.001 and pos[:, 2].max() < -0.24:
                params = [4, 0, 0, 5]
                pigment = cyan
            else:
                params[0] = 2 if pigment[0] > 0.32 else 0
        elif name.startswith(("buckle", "band1", "trim", "zip")):
            params[0] = 2
        if params[0] == 14 and name != "nara_rig_mesh":
            # Weld coincident normals across Meshwright loft seams.
            _, inv = np.unique(pos.round(5), axis=0, return_inverse=True)
            avg = np.zeros((inv.max() + 1, 3))
            np.add.at(avg, inv.ravel(), normal)
            normal = avg[inv.ravel()]
            normal /= np.maximum(1.0e-5, np.linalg.norm(normal, axis=1, keepdims=True))
            fold = (
                0.0027
                * np.sin(pos[:, 1] * 161 + pos[:, 2] * 23)
                * np.sin(pos[:, 1] * 71 + pos[:, 0] * 34)
            )
            pos += normal * fold[:, None]
    else:
        mt = name.split("_")[0]
        params[0], pigment = {
            "paint": (16, (0.58, 0.26, 0.027)),
            "tail": (4, (8.0, 0.018, 0.015)),
            "window": (9, (0.014, 0.026, 0.038)),
            "beam": (4, (6.0, 11.0, 13.0)),
            "amber": (4, (3.9, 0.98, 0.028)),
            "iron": (1, iron),
            "chrome": (2, nickel),
            "copper": (2, rust),
            "rubber": (0, black),
            "rust": (1, iron),
            "red": (1, (0.63, 0.021, 0.01)),
        }[mt]
        pos[:, 0] *= flip
        normal[:, 0] *= flip
        pos += offset
    if model is taxi:
        bones[:, 0] = 93
    data = np.empty(
        n, dtype=[("vertex", "<f4", 15), ("bones", "u1", 4), ("weights", "u1", 4)]
    )
    data["vertex"][:, :3] = pos
    data["vertex"][:, 3:6] = normal
    data["vertex"][:, 6:8] = uv
    data["vertex"][:, 8:11] = pigment
    data["vertex"][:, 11:] = params
    data["bones"] = bones
    data["weights"] = weights
    indices.extend((idx.astype("<u4") + count()).tobytes())
    vertices.extend(data.tobytes())


taxi = Model(out / "taxi.glb")
runner = Model(out / "courier.glb")
for part in runner.parts():
    insert(runner, *part)
head = 7
marks = json.loads((out / "landmarks.json").read_text())
# Parted rain-dark bob with individually tapered wet locks and flyaways.
for m in range(590):
    a = R(-tau * 0.5, tau * 0.5)
    side = 1 if a > 0 else -1
    end = (
        1.35
        + min(1.0, max(0.0, (abs(a) - 0.37) * 1.68)) * R(0.99, 1.66)
        + R(-0.06, 0.06)
    )
    if m < 22:
        end += 0.37
    noise = R(0, 0.009)
    pts = []
    width = []
    shade = rng.choice(
        [
            (0.011, 0.007, 0.014),
            (0.026, 0.015, 0.024),
            (0.041, 0.025, 0.026),
            (0.012, 0.009, 0.011),
        ]
    )
    for f in np.linspace(0, 1, 12):
        t = f * end
        ang = a + side * (0.28 * f**3 + 0.038 * sin(f * 8 + m))
        radius = sin(min(t, 1.63))
        x = (0.089 + noise) * radius * sin(ang) - 0.035 * (1.0 - f) ** 3
        y = 1.671 + (0.12 + noise) * cos(min(t, 1.55)) - 0.106 * max(0, t - 1.55)
        z = 0.059 + (0.13 + noise) * radius * cos(ang) - 0.011 * f**6
        pts.append((x, y, z))
        width.append((0.0041 if m > 36 else 0.0015) * (1.0 - f**5) + 0.00013)
    pipe(pts, width, shade, 12, 5, head)
for sign, side in [(1, "l"), (-1, "r")]:

    def mark(s):
        x, y, z = marks[s + "_" + side]
        return (x, y, z + 0.0013)

    pipe(
        [mark("brow_" + t) for t in ["inner", "mid", "outer"]],
        [0.002, 0.0033, 0.0005],
        black,
        12,
        9,
        head,
    )
    pipe(
        [mark("eye_" + t) for t in ["inner", "upper_lid", "outer"]],
        [0.0004, 0.0012, 0.0003],
        black,
        12,
        8,
        head,
    )
    pipe(
        [
            (sign * 0.046, 1.643, 0.146),
            (sign * 0.054, 1.631, 0.147),
            (sign * 0.066, 1.628, 0.123),
            (sign * 0.078, 1.624, 0.077),
        ],
        0.0022,
        nickel,
        2,
        9,
        head,
    )
    pipe(
        [(sign * 0.051, 1.642, 0.145), (sign * 0.055, 1.636, 0.145)],
        0.0012,
        cyan,
        4,
        7,
        head,
    )
    for i in range(235):
        a = R(-1.25, 1.25)
        x = sign * 0.156 * cos(a)
        z = -0.012 + 0.184 * sin(a)
        pipe(
            [
                (x, 1.505, z),
                (x * 1.09, 1.529, z * 1.08),
                (x * 1.12, 1.528 + R(0, 0.012), z * 1.09),
            ],
            [0.006, 0.003, 0.0001],
            (0.052, 0.043, 0.039),
            13,
            4,
            5,
        )
# Temple communication units, sensor readout, combed flyaway fringe
for sign in [-1, 1]:
    pipe(
        [(sign * 0.092, 1.64, 0.064), (sign * 0.102, 1.64, 0.064)],
        0.036,
        black,
        0,
        28,
        head,
    )
    pipe(
        [(sign * 0.102, 1.64, 0.064), (sign * 0.106, 1.64, 0.064)],
        0.032,
        nickel,
        2,
        28,
        head,
    )
    pipe(
        [(sign * 0.106, 1.64, 0.064), (sign * 0.109, 1.64, 0.064)],
        0.024,
        cyan,
        4,
        28,
        head,
    )
    box(sign * 0.11, 1.64, 0.064, 0.006, 0.039, 0.04, black, 0, 1, head)
    pipe(
        [
            (sign * 0.107, 1.64, 0.091),
            (sign * 0.071, 1.637, 0.142),
            (sign * 0.052, 1.635, 0.151),
        ],
        0.002,
        black,
        2,
        6,
        head,
    )
    for j in range(3):
        box(
            sign * (0.049 - j * 0.0026),
            1.635,
            0.151 + j * 0.002,
            0.0015,
            0.004,
            0.002,
            cyan,
            4,
            1.4,
            head,
        )
for i in range(74):
    u = R(0.0, 1.0)
    pipe(
        [
            (-0.035, 1.782, 0.047),
            (-0.008, 1.775, 0.137),
            (0.025 + u * 0.032, 1.72, 0.175),
            (0.034 + u * 0.035, 1.684, 0.172),
            (0.063 + u * 0.014, 1.66 - R(0, 0.045), 0.154),
        ],
        [0.001, 0.0032, 0.0026, 0.0019, 0.00023],
        (0.022, 0.016, 0.023),
        12,
        5,
        head,
    )
# Ballistic nylon, rubber seam tape and luminous stitch line
for side in (-1, 1):
    for q in range(3):
        box(
            side * 0.068,
            1.334 + q * 0.031,
            0.191,
            0.015,
            0.018,
            0.018,
            cyan if q == 0 else black,
            4 if q == 0 else 0,
            1.61,
            4,
        )
    box(side * 0.085, 1.279, 0.191, 0.103, 0.068, 0.019, black, 0, 1, 4)
    box(side * 0.085, 1.294, 0.203, 0.083, 0.006, 0.002, warm, 4, 1, 4)
    for j in range(9):
        box(
            side * (0.047 + j * 0.009),
            1.272,
            0.203,
            0.003,
            0.014,
            0.002,
            nickel,
            2,
            1,
            4,
        )
    box(side * 0.1, 1.28, -0.25, 0.018, 0.241, 0.022, black, 0, 1, 4)
    box(side * 0.1, 1.28, -0.263, 0.009, 0.098, 0.009, nickel, 2, 1, 4)
for x in range(7):
    box((x - 3) * 0.022, 1.167, -0.249, 0.012, 0.045, 0.011, iron, 2, 1, 4)
print("courier", count(), len(indices) // 12)
for part in taxi.parts():
    insert(taxi, *part)
pump = Model(out / "pump.glb")
for z, s in [(7, -1), (17, 1), (28, -1)]:
    for part in pump.parts():
        insert(pump, *part, (s * 3.42, 0, z), -s)
    box(s * 3.44, 3.39, z, 0.57, 0.23, 0.57, iron, 1)
    box(s * 3.42, 0.08, z, 0.7, 0.16, 0.69, iron, 1)
    pipe(
        [
            (s * 3.42, 3.32, z),
            (s * 3.42, 3.72, z),
            (s * 3.53, 3.9, z),
            (s * 3.72, 4, z),
            (s * 4.82, 4, z),
        ],
        0.193,
        nickel,
        2,
        28,
    )
    face(
        (s * 3.14, 2.25, z - 0.08),
        (-s * 0.34, 0, 0.1),
        (0, -0.34, 0),
        (-s, 0, 0),
        warm,
        8,
        13,
        z,
    )
# Asphalt, drain channels, patched curbs and tile skirting
face((0, 0, 18), (16, 0, 0), (0, 0, 78), (0, 1, 0), iron, 5)
for s in [-1, 1]:
    for i in range(-4, 21):
        z = 2 * i
        box(4.36 * s, 0.054, z, 2.08, 0.108, 1.986, iron, 1)
        box(s * 3.34, 0.068, z, 0.135, 0.135, 1.98, (0.26, 0.245, 0.171), 1)
        if i % 3 == 0:
            box(s * 3.04, 0.002, z, 0.29, 0.004, 1.0, black)
            for q in range(13):
                box(s * 3.04, 0.008, z - 0.46 + q * 0.075, 0.27, 0.01, 0.018, iron, 2)
    for i in range(8):
        z = -4 + i * 6
        base = 4.99 + R(0, 0.26)
        glass = rng.choice(
            [(0.014, 0.034, 0.053), (0.071, 0.038, 0.015), (0.017, 0.023, 0.031)]
        )
        box(s * (base + 2.0), 2.7, z, 4, 5.55, 6.0, (0.082, 0.079, 0.088), 1)
        box(s * base, 1.73, z, 0.125, 2.92, 5.4, glass, 9)
        for q in range(9):
            box(s * (base - 0.12), 1.64, z - 2.7 + 0.675 * q, 0.11, 3.2, 0.053, iron, 2)
        hue = [pink, cyan, warm, ice][(i + int(s)) % 4]
        shade = 1.0 if (i + int(s)) % 3 == 0 else 0.075
        for y in [0.47, 2.72, 3.33, 4.7]:
            box(s * (base - 0.13), y, z, 0.19, 0.12, 5.86, iron, 1)
        box(s * (base - 0.61), 3.14, z, 1.45, 0.18, 5.92, black, 1)
        box(s * (base - 1.34), 3.13, z, 0.066, 0.043, 5.71, hue, 4, 3.3 * shade)
        box(s * (base - 0.41), 2.98, z, 0.05, 0.07, 5.44, warm, 4, 1.9 * shade)
        box(s * (base - 0.48), 3.84, z, 0.33, 1.03, 5.65, black)
        face(
            (s * (base - 0.663), 3.84, z),
            (0, 0, -s * 5.5),
            (0, -0.98, 0),
            (-s, 0, 0),
            hue,
            3,
            7 + (i + (s + 1)) % 6,
            3.9 * shade,
        )
        for q in [0, 1]:
            x = s * (4.68 - 0.25 * q)
            box(x, 1.4, z - 2.57, 0.25, 2.8, 0.22, iron, 1)
            pipe(
                [(x - 0.14 * s, 0.1, z - 2.57), (x - 0.14 * s, 3.08, z - 2.57)],
                0.066,
                nickel,
                2,
                16,
            )
        # projecting twin-sided light boxes
        a = rng.randint(0, 5)
        h = R(2.55, 5.25)
        b = R(0.74, 1.31)
        y = 3.52 + h * 0.54 + R(0, 1.4)
        x = s * R(3.03, 3.68)
        zz = z + R(-1.5, 1.1)
        box(x, y, zz, b + 0.12, h + 0.13, 0.24, iron, 1)
        hue = [pink, cyan, warm, pink, ice][(i + int(s)) % 5]
        for side in [-1, 1]:
            face(
                (x, y, zz + 0.128 * side),
                (-side * b, 0, 0),
                (0, -h, 0),
                (0, 0, side),
                hue,
                3,
                a,
                5.6,
            )
        for v in [-1, 1]:
            box(s * 4.26, y + v * h * 0.36, zz, 2.24, 0.09, 0.09, iron, 1)
            box(x + v * b * 0.5, y, zz - 0.136, 0.019, h, 0.034, hue, 4, 2.85)
        # air conditioners, service grilles and vending machines
        for y, zz in [(5.45, z + 1.2), (6.33, z + 1.19), (8.69, z - 1.13)]:
            box(s * 4.84, y, zz, 1.05, 0.82, 1.55, (0.21, 0.204, 0.19), 1)
            for a in range(9):
                box(s * 4.283, y - 0.31 + a * 0.078, zz, 0.046, 0.039, 1.37, black)
        if i % 3 == int(s) + 1:
            box(s * 4.13, 1.132, z + 0.98, 0.75, 2.04, 1.31, (0.24, 0.017, 0.009), 1)
            face(
                (s * 3.747, 1.383, z + 0.98),
                (0, 0, -s * 1.119),
                (0, -1.24, 0),
                (-s, 0, 0),
                white,
                3,
                15,
                2.42,
            )
            box(s * 3.74, 0.451, z + 0.98, 0.052, 0.213, 0.78, black)
        elif (i + int(s)) % 3 == 0:
            for q in range(6):
                zz = z - 1.92 + q * 0.72
                pipe(
                    [
                        (s * 3.91, 2.23, zz),
                        (s * 3.91, 2.27, zz),
                        (s * 3.91, 2.39, zz),
                        (s * 3.91, 2.62, zz),
                        (s * 3.91, 2.77, zz),
                        (s * 3.91, 2.8, zz),
                    ],
                    [0.065, 0.112, 0.164, 0.161, 0.128, 0.06],
                    warm,
                    4,
                    16,
                )
                box(s * 3.91, 2.9, zz, 0.04, 0.28, 0.04, iron)
                for y in [2.26, 2.78]:
                    box(s * 3.91, y, zz, 0.21, 0.05, 0.21, black)
        for q in range(4):
            y = 4.9 + 0.192 * q
            pipe([(s * 4.63, y, z - 3), (s * 4.63, y, z + 3)], 0.079, iron, 1)
        for q in range(9):
            xx = s * R(3.5, 4.5)
            zz = z + R(-1.8, 1.8)
            if q % 3 == 0:
                box(xx, 0.29, zz, 0.45, 0.38, 0.47, (0.101, 0.077, 0.062), 1)
        if i % 2 == 0:
            for q in range(32):
                x = s * R(2.86, 3.35)
                zz = z + R(-0.44, 0.44)
                face(
                    (x, 0.21, zz),
                    (0.07, 0, 0.05),
                    (R(-0.32, 0.32), -0.41, R(-0.3, 0.3)),
                    (0.5, 0.5, -0.5),
                    (0.046, 0.19, 0.075),
                    7,
                )
    for i in range(-2, 14):
        z = i * 4.7
        for j in range(3):
            h = R(12, 38) + j * 14
            x = s * (8.4 + j * 5 + R(-0.35, 0.65))
            box(x, 5.47 + h * 0.5, z, 6.0, h, 4.58, iron, 6)
            for u in range(4):
                box(
                    x - s * 3.05,
                    5.42 + h * 0.5,
                    z - 2.2 + u * 1.35,
                    0.26,
                    h,
                    0.139,
                    iron,
                    1,
                )
            if rng.random() < 0.45:
                box(x - s * 3.21, h * 0.5 + 5.4, z + 1.82, 0.05, h, 0.05, cyan, 4, 1.7)
        if i % 2:
            continue
        for q in range(4):
            sag = R(0.4, 2.2)
            y = R(6, 12)
            pipe(
                [
                    (t * 5.46, y - sag * (1 - t * t), z + q * 0.16 + 0.4 * t)
                    for t in np.linspace(-1, 1, 15)
                ],
                R(0.013, 0.039),
                black,
                0,
                5,
            )
# Transit line and illuminated carriage
for z in (14.0, 33.0):
    for y in (6.54, 6.82):
        box(0, y, z, 19.0, 0.24, 2.4, iron, 1)
        box(0, y, z - 1.22, 18.0, 0.043, 0.037, cyan, 4, 1.43)
    for x in range(-7, 8):
        box(x, 6.34, z, 0.21, 0.32, 2.4, iron, 1)
    for x in (-4.24, 4.24):
        box(x, 7.56, z, 0.26, 1.7, 2.42, iron, 1)
    for y in (7.24, 7.67):
        box(0, y, z - 1.18, 14, 0.053, 0.031, iron, 2)
for i in range(-3, 4):
    x = i * 5.37
    box(x, 8.17, 14, 5.26, 2.41, 1.92, iron, 2, 1, 91)
    box(x, 7.41, 12.99, 5.16, 0.115, 0.05, pink, 4, 3.38, 91)
    for j in range(5):
        box(x - 2.04 + j * 1.01, 8.39, 13.006, 0.81, 0.886, 0.08, ice, 4, 1.44, 91)
# End of the line, gateway and stacked blocks
for i in range(64):
    x = R(-32, 32)
    z = R(51, 111)
    h = R(22, 107)
    box(x, h * 0.5, z, R(4, 10), h, R(4, 10), iron, 6)
for z, s in [(10, 1), (27, -1)]:
    x = s * 4.41
    box(x, 11.28, z, 4.36, 6.46, 0.28, black)
    face(
        (x, 11.28, z - 0.16), (4.24, 0, 0), (0, -6.34, 0), (0, 0, -1), white, 3, 6, 2.5
    )
box(0, 3.47, 38, 10.6, 7.0, 0.4, black, 0, 1, 92)
face((0, 3.45, 37.78), (2.41, 0, 0), (0, -2.48, 0), (0, 0, -1), pink, 3, 14, 1.72, 92)
box(0, 7.36, 38, 12, 0.85, 2, iron, 1)
face((0, 7.36, 36.96), (6.22, 0, 0), (0, -0.74, 0), (0, 0, -1), cyan, 3, 7, 4.2)
box(0, 11.4, 46, 10.0, 24.0, 0.4, black)
face((0, 8.8, 45.78), (9.8, 0, 0), (0, -18.8, 0), (0, 0, -1), white, 8, 6, 42.0)


def tag_wind(start, seed):
    for i in range(start, count()):
        struct.pack_into("<ff", vertices, i * 68 + 48, 18.0, seed * 2.13)


from details import dress

dress(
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
)
(out / "vertices.bin").write_bytes(vertices)
(out / "indices.bin").write_bytes(indices)
print("district", count(), "vertices", len(indices) // 12, "triangles")
