"""The second moon. All meshes are cooked in metres and skinned for Cinema."""

import sys
from pathlib import Path

sys.path.extend(
    [str(Path(__file__).resolve().parents[1] / n) for n in ("lowline", "lowline2")]
)
import meshwright as mw
from foundry import Model, export
from parts import (
    R,
    V,
    X,
    Y,
    Z,
    ball,
    box,
    cable,
    cos,
    dt,
    fs,
    grid,
    json,
    np,
    out,
    pi,
    put,
    ring,
    rng,
    rod,
    ry,
    rz,
    sin,
    tau,
    tube,
    unit,
    vs,
)
from PIL import Image, ImageDraw, ImageFont

oak = (0.21, 0.074, 0.024)
ebony = (0.039, 0.019, 0.012)
parchment = (0.93, 0.71, 0.39)
skin = (0.52, 0.22, 0.115)
gold = (0.93, 0.51, 0.12)
brass = (0.54, 0.26, 0.055)
iron = (0.08, 0.063, 0.047)
moss = (0.026, 0.154, 0.144)
ivory = (0.74, 0.68, 0.54)
ink = (0.011, 0.009, 0.006)
robe = (0.037, 0.066, 0.11)
wine = (0.235, 0.025, 0.023)
blue = (0.025, 0.52, 0.73)
flame = (6.0, 1.57, 0.19)
moon = (0.56, 1.55, 2.64)


def rx(a):
    return V([[1, 0, 0], [0, cos(a), -sin(a)], [0, sin(a), cos(a)]])


def tint(c, f):
    return V(c) * f


def dye(c, x=0.72, y=1.14):
    return tint(c, R(x, y))


def surface(p, c, k, j):
    grid(p, unit(np.cross(np.gradient(p, axis=0), np.gradient(p, axis=1))), c, k, j)


def weave(points, width, color, k, j, folds=9, depth=0.1, N=42):
    q = V(points)
    d = unit(np.gradient(q, axis=0))
    u = unit(np.cross(d, np.eye(3)[abs(d).max(axis=0).argmin()]))
    v = unit(np.cross(d, u))
    a = np.linspace(0, tau, N + 1)[None, :, None]
    t = np.linspace(0, 1, len(points))[:, None, None]
    r = V(width).reshape(-1, 1, 1) * (
        1
        + depth * np.cos(a * folds + t * 2) * np.sin(a * 2 + t * 0.9)
        + depth * 0.38 * np.sin(t * 27 + a * 2)
    )
    p = q[:, None, :] + r * (u[:, None, :] * np.cos(a) + v[:, None, :] * np.sin(a))
    surface(p, color, k, j)
    vs[-1]["v"][:, 3:6] *= -1


def post(p, r, h, c, k=1, N=16, j=0):
    rod(p - Y * h * 0.5, p + Y * h * 0.5, r, c, k, j, N)


def star(p, r, k=2, j=0, side=Z):
    u, v = (X, Y) if side[2] else (X, Z)
    a = np.arange(6) * tau * 0.4
    tube(
        p + r * (np.sin(a)[:, None] * u + np.cos(a)[:, None] * v),
        r * 0.041,
        gold,
        k,
        j,
        5,
    )


def wizard():
    config = {
        "age": 90,
        "height": 3.02,
        "head": -0.18,
        "weight": -0.48,
        "muscle": 0.038,
        "frame": -0.75,
        "legs": -0.43,
        "hunch": 1.42,
        "anatomy": False,
        "detail": "high",
        "expressions": None,
        "name": "torvald",
        "regions": {
            "torso": {"length": 1.25, "width": 0.61, "depth": 0.69},
            "neck": {"length": 1.32, "width": 0.74},
            "arms": {"length": 1.14, "width": 0.73, "depth": 0.72},
            "legs": {"width": 0.7, "depth": 0.72},
            "hands": {"size": 0.82},
            "fingers": {"length": 1.23},
            "head": {"size": 0.73},
            "nose": {"length": 1.12, "depth": 1.18},
            "nose_tip": {"move": [0, -0.008, 0.006]},
            "ears": {"size": 1.24},
            "cheekbones": {"depth": 1.18},
        },
    }
    guy = mw.person("male", **config)
    # Local frame of the glasses and facial ornaments, from the fitted lids.
    old_eye = V([0, 1.858, 0.37])
    new_eye = V([0, 2.831, 0.584])
    fit = V([1.04, 1.28, 1.14])
    export(mw.asset("torvald", guy, style="neutral"), out / "torvald")
    model = Model(out / "torvald.glb")
    rest = mw._core._pose_world(guy.rig, mw.pose())
    bones = model.g["skins"][0]["joints"]
    names = [model.g["nodes"][i]["name"] for i in bones]
    assert len(names) == 56 and names[10] == "LeftHand"
    parents = {
        c: i for i, n in enumerate(model.g["nodes"]) for c in n.get("children", [])
    }
    par = [
        max(0, bones.index(parents[i]) - 1)
        if i in parents and parents[i] in bones
        else 0
        for i in bones[1:]
    ]
    pos = V([rest[n][0] for n in names])
    rig = {
        "names": names[1:],
        "parents": par,
        "rest": [
            {"offset": list(p - pos[par[i] + 1] if i else p), "spin": [0, 0, 0, 1]}
            for i, p in enumerate(pos[1:])
        ],
        "roles": [
            names[i] for i in (1, 2, 6, 26, 27, 28, 49, 50, 51, 8, 9, 10, 31, 32, 33)
        ],
    }
    np.save(out / "pivots.npy", pos)
    for i, (_, a, idx) in enumerate(model.parts()):
        if 0 < i < 7:
            continue
        p = a["POSITION"]
        data = np.zeros(len(p), dtype=dt)
        data["v"][:, :3] = p
        data["v"][:, 3:6] = a["NORMAL"]
        data["v"][:, 6:8] = a["TEXCOORD_0"]
        data["v"][:, 8:11] = a.get("COLOR_0", a["pigment"])[..., :3]
        data["v"][:, 11] = 5 if 0 < i < 7 else 4
        data["b"] = a["JOINTS_0"]
        w = np.rint(a["WEIGHTS_0"] * 255).astype(int)
        w[np.arange(len(w)), w.argmax(1)] += 255 - w.sum(1)
        data["w"] = w
        if i == 0:
            # Precompute local shadow in hollows and creases on the face.
            x, y, z = ((p - new_eye) / fit + old_eye).T
            socket = np.exp(
                -(((abs(x) - 0.039) / 0.027) ** 2) - ((y - 1.86) / 0.018) ** 2
            )
            brow = np.exp(-(((y - 1.941) / 0.046) ** 2))
            side = np.clip((abs(x) - 0.046) / 0.036, 0, 1) * np.clip(
                (y - 1.715) * 12, 0, 1
            )
            crease = np.exp(
                -(((abs(x) - 0.027 - (1.818 - y) * 0.4) / 0.003) ** 2)
                - ((y - 1.804) / 0.034) ** 2
            )
            age = 0.04 * np.cos(x * 564 + y * 633 + np.sin(y * 110)) + 0.03 * np.cos(
                x * 329 - y * 351
            )
            val = (1 - 0.87 * socket) * (1 - 0.63 * brow) * (1 - 0.46 * side) * (
                1 - 0.52 * crease
            ) + age
            data["v"][:, 8:11] *= np.clip(val[:, None], 0.08, 1.0)
            # The doublet replaces the torso. Keep the neck, head and full hands.
            head = (p[:, 1] > 2.583) & (abs(p[:, 0]) < 0.119)
            fingers = (abs(p[:, 0]) > 0.692) & (p[:, 2] > 0.44)
            # Use the full skinned MW body as the fitted dark linen underlayer.
            cloth = ~(head | fingers)
            data["v"][cloth, 11] = 3
            data["v"][cloth, 8:11] = tint(robe, 0.43)
            data["v"][fingers, 8:11] = [0.51, 0.225, 0.123]
        put(data, idx)

    # Long coat and mantle bound to the curved spine. Each ring blends the
    # neighbouring frames so the silhouette stays smooth when he inhales.
    def mantle(start, end, width, depth, c, segment=64):
        a, t = np.meshgrid(np.linspace(0, tau, segment), np.linspace(start, end, 64))
        n = np.minimum(t.astype(int), 4)
        frac = t - n
        center = pos[n] + frac[:, :, None] * (pos[n + 1] - pos[n])
        pleat = (
            1
            + 0.033 * np.sin(17 * a + 2 * t)
            + 0.021 * np.cos(11 * a - t * 6)
            + 0.023 * np.cos(9 * t + 3 * a)
        )
        p = (
            center
            + X * (np.interp(t, range(1, 6), width) * np.cos(a) * pleat)[:, :, None]
            + Z * (np.interp(t, range(1, 6), depth) * np.sin(a) * pleat)[:, :, None]
        )
        surface(p, c, 3, 1)
        vs[-1]["b"][:, 0] = n.flatten()
        vs[-1]["b"][:, 1] = 1 + n.flatten()
        vs[-1]["w"][:, 1] = np.rint(255 * frac.flatten())
        vs[-1]["w"][:, 0] = 255 - vs[-1]["w"][:, 1]

    mantle(
        1,
        5,
        [0.147, 0.11, 0.117, 0.176, 0.092],
        [0.109, 0.093, 0.105, 0.141, 0.088],
        robe,
    )
    mantle(
        3.48,
        4.91,
        [0.13, 0.12, 0.148, 0.189, 0.108],
        [0.1, 0.101, 0.13, 0.174, 0.097],
        wine,
    )
    for k in [1, 2, 3, 4]:
        for t in np.linspace(0.01, 0.95, 7):
            p = pos[k] + t * (pos[k + 1] - pos[k])
            ang = pi * 1.5 + 0.22 * sin(t * pi * 2)
            slope = 0.116 if k < 3 else 0.174
            q = p + V([cos(ang), 0, sin(ang)]) * slope
            ball(q, [0.005, 0.006, 0.006], gold, 2, k, 8)
    # Split tails follow the hips. The high hem exposes the long shins.
    a, t = np.meshgrid(np.linspace(-0.53, pi + 0.53, 52), np.linspace(0, 1, 42))
    r = 0.173 + 0.11 * t + 0.011 * np.sin(19 * a + t)
    p = pos[1] + np.stack(
        [
            r * np.cos(a),
            0.093 - 1.01 * t * (0.76 + 0.24 * np.sin(a)),
            -r * np.sin(a) - 0.304 * t**2,
        ],
        axis=2,
    )
    surface(p, robe, 3, 1)
    for edge in [p[:, 0], p[:, -1], p[-1]]:
        tube(edge, 0.005, brass, 2, 1, 7)
    for s in [-1, 1]:
        b = 26 if s == 1 else 49
        hip, knee, ankle, toe = pos[b : b + 4]
        for k, (u, v, r0, r1) in enumerate(
            [(hip + Y * 0.069, knee, 0.085, 0.058), (knee, ankle, 0.065, 0.045)]
        ):
            t = np.linspace(-0.045, 1.041, 27)
            weave(
                u + (v - u) * t[:, None],
                r0 + (r1 - r0) * t + 0.004 * np.cos(31 * t),
                robe if k == 0 else ebony,
                3,
                b + k,
                13,
                0.096,
                35,
            )
        ball(knee, [0.066, 0.074, 0.065], robe, 3, b + 1, 18)
        for y in [0.179, 0.22, 0.502, 0.544]:
            p = ankle + (knee - ankle) * y
            post(p, 0.067, 0.016, brass, 2, 20, b + 1)
        ball(ankle + 0.075 * Z - Y * 0.026, [0.073, 0.097, 0.168], ebony, 1, b + 2, 22)
        tube(
            [
                toe - 0.13 * Z + Y * 0.03,
                toe + Y * 0.022,
                toe + Z * 0.164 + Y * 0.014,
                toe + Z * 0.221 + Y * 0.103,
            ],
            [0.072, 0.062, 0.03, 0.002],
            ebony,
            1,
            b + 2,
            20,
        )
        ball(toe + Z * 0.22 + Y * 0.102, [0.014] * 3, gold, 2, b + 2)
    for h, w, r, c in [
        (-0.047, 0.087, 0.178, ebony),
        (-0.022, 0.009, 0.18, brass),
        (-0.079, 0.009, 0.18, brass),
    ]:
        post(pos[1] + Y * h, r, w, c, 1, 36, 1)
    for s in [-1, 1]:
        ball(pos[1] + X * 0.141 * s - Y * 0.14, [0.068, 0.139, 0.092], ebony, 1, 1)
        ring(pos[1] + X * 0.171 * s - Y * 0.094, 0.062, 0.004, brass, 2, 1, axis=X)
    accessory_start = len(vs)
    for s in [-1, 1]:
        first = 8 if s == 1 else 31
        for n in [first, first + 1]:
            u, v = pos[n : n + 2]
            t = np.linspace(-0.14, 1.02, 24)
            r = (
                0.074 - 0.025 * t if n == first else 0.058 - 0.011 * t
            ) + 0.006 * np.sin(26 * t)
            weave(u + (v - u) * t[:, None], r, robe, 3, n, 13, 0.14)
            for f, w, c in [
                (0.11, 0.004, brass),
                (0.82, 0.006, gold),
                (0.90, 0.009, wine),
                (0.95, 0.003, gold),
            ]:
                base = u + (v - u) * f
                radius = (
                    0.074 - 0.025 * f if n == first else 0.058 - 0.011 * f
                ) + 0.005
                tube(
                    [base - unit(v - u) * w, base + unit(v - u) * w],
                    radius,
                    c,
                    2 if c != wine else 3,
                    n,
                    38,
                )
        ball(pos[first], (0.081, 0.092, 0.089), robe, 3, first, 26)
        ball(pos[first + 1], (0.059, 0.061, 0.06), robe, 3, first + 1, 22)
        # Reinforced gauntlets, gathered inner sleeve and lining beneath the folds.
        # Wrist guards leave the joint itself free to flex.
        cuff = pos[first + 2]
        tube(
            [cuff - Y * 0.004 + Z * 0.007, cuff - Y * 0.015 + Z * 0.021],
            [0.045, 0.043],
            wine,
            3,
            first + 2,
            28,
        )
        tube(
            [cuff - Y * 0.012 + Z * 0.018, cuff - Y * 0.015 + Z * 0.022],
            [0.045, 0.044],
            brass,
            2,
            first + 2,
            28,
        )
        u, v = pos[first + 1 : first + 3]
        tube(
            [u, u * 0.83 + v * 0.17, u * 0.24 + v * 0.76, v, v + 0.011 * unit(v - u)],
            [0.045, 0.048, 0.047, 0.046, 0.029],
            ebony,
            3,
            first + 1,
            34,
        )
        for i in range(6):
            a = 0.72 + i * 0.04
            base = u + (v - u) * a
            tube(
                [base, base + 0.004 * unit(v - u)],
                0.058 - a * 0.007,
                gold if i % 3 == 0 else wine,
                2 if i % 3 == 0 else 3,
                first + 1,
                32,
            )
        # Fine radial strokes, corneal bulge and an upper lid with a blink track.
        eye = V([s * 0.039, 1.858, 0.37])
        globe = 53 if s == 1 else 54
        ball(eye, [0.017, 0.011, 0.011], (0.29, 0.195, 0.115), 5, 6, 32)
        for depth, w, pig in [
            (0.0104, 0.0083, ink),
            (0.0116, 0.0068, (0.045, 0.094, 0.073)),
            (0.0125, 0.0046, ink),
        ]:
            ball(eye + Z * depth, [w, w, 0.0015], pig, 5, globe, 24)
        ball(
            eye + Z * 0.014 + X * 0.002 + Y * 0.0027,
            [0.00125] * 3,
            (1.21, 0.653, 0.29),
            8,
            globe,
            10,
        )
        for sign in [-1, 1]:
            u, v = np.meshgrid(np.linspace(-1, 1, 22), np.linspace(0, 1, 7))
            arc = 1 - u * u
            lid = (
                eye
                + X * u[:, :, None] * 0.023
                + Y * (sign * (0.0062 * arc + v * 0.012) - 0.002)[:, :, None]
                + Z * (0.014 - 0.011 * u**2 - 0.011 * v**2 + 0.002 * sign)[:, :, None]
            )
            surface(lid, tint(skin, 0.54), 4, 6)
            vs[-1]["v"][:, 3:6] = Z
            if sign > 0:
                vs[-1]["v"][:, 12] = (1 - v.flatten()) * arc.flatten()
            tube(
                lid[0],
                0.00069,
                (0.055, 0.012, 0.004) if sign > 0 else tint(skin, 0.28),
                3,
                6,
                7,
            )
        for k in range(4):
            a = np.linspace(-1, 1, 16)
            tube(
                eye
                + X * a[:, None] * 0.019
                + Y * (-0.013 - 0.003 * k + 0.004 * a[:, None] ** 2)
                - Z * (0.002 + k * 0.003 + 0.007 * a[:, None] ** 2),
                0.00079,
                tint(skin, 0.29),
                0,
                6,
                5,
            )
        for i in range(4):
            a = np.linspace(-1, 1, 22)
            tube(
                V([0, 1.9 + i * 0.008, 0.397])
                + X * a[:, None] * 0.053
                + Y * 0.0015 * np.sin(4 * a[:, None] + i)
                + Z * (-0.019 * a[:, None] ** 2),
                0.00063,
                tint(skin, 0.27),
                0,
                6,
                5,
            )
        # Layers of side hair, flyaways, streaks and forked beard tips.
        for i in range(146):
            a = R(-0.95, 0.77)
            x = s * (0.079 * cos(a) + R(0.004, 0.022))
            L = R(0.12, 0.365)
            z = 0.277 + a * 0.113
            root = V([x, 1.955 + R(-0.028, 0.026), z])
            t = np.linspace(0, 1, 11)
            q = (
                root
                - t[:, None] * Y * L
                + np.sin(t[:, None] * 4.8) * 0.026 * X * s
                + t[:, None] ** 2 * Z * R(-0.047, 0.044)
            )
            tube(q, R(0.001, 0.0053) * (1 - t * 0.98), dye(ivory, 0.11, 0.61), 6, 6, 5)
        for i in range(237):
            a = R(0, 1)
            x = s * a * 0.078
            root = V(
                [
                    x,
                    1.758 + a * 0.058 + R(-0.016, 0.003),
                    0.36 - 0.056 * a * a + R(-0.017, 0.018),
                ]
            )
            t = np.linspace(0, 1, 11)
            L = R(0.197, 0.39) - a * 0.1
            q = (
                root
                - Y * t[:, None] * L
                + Z * (np.sin(t[:, None] * 1.68) * R(0.113, 0.168))
                + X
                * (
                    s * t[:, None] * R(-0.046, 0.023)
                    + 0.008 * np.sin(t[:, None] * 8 + a * 12)
                )
            )
            tube(
                q,
                R(0.00069, 0.0042) * (1 - t**2 * 0.99),
                dye(ivory, 0.125, 0.634),
                6,
                6,
                5,
            )
        for i in range(63):
            a = R(0.0, 0.048)
            root = V([s * a, R(1.733, 1.761), 0.373 - 0.27 * a + R(-0.009, 0.006)])
            t = np.linspace(0, 1, 10)[:, None]
            q = (
                root
                + Z * t * R(0.042, 0.09)
                - Y * t * R(0.064, 0.131)
                + X * np.sin(5 * t + 2 * a) * R(-0.009, 0.007)
            )
            tube(q, np.linspace(0.0025, 0.0001, 10), dye(ivory, 0.18, 0.66), 6, 6, 5)
        for i in range(46):
            x = R(0.002, 0.014)
            cable(
                [
                    [x * s, 1.794 + R(-0.007, 0.007), 0.371],
                    [s * 0.034, 1.79, 0.395],
                    [s * 0.056, 1.765, 0.36],
                    [s * R(0.053, 0.092), R(1.721, 1.788), 0.351],
                ],
                [*np.linspace(R(0.001, 0.004), 0.00015, 12)],
                dye(ivory, 0.34, 0.88),
                6,
                6,
                12,
            )
            cable(
                [
                    [s * R(0.008, 0.019), 1.882 + R(-0.006, 0.008), 0.387],
                    [s * 0.045, 1.907, 0.402],
                    [s * 0.073, 1.89, 0.362],
                    [s * R(0.073, 0.10), R(1.867, 1.91), 0.322],
                ],
                np.linspace(0.0023, 0.0001, 9),
                dye(ivory, 0.24, 0.92),
                6,
                6,
                9,
            )
        # Hammered spectacles and a hinge rivet.
        center = V([s * 0.041, 1.848, 0.395])
        for j in [0, 0.003]:
            ring(center - Z * j, 0.034, 0.00165, brass, 2, 6, N=40)
        ball(center + X * 0.035 * s, 0.0035 * V([1, 1, 1]), gold, 2, 6)
        rod(center + X * 0.035 * s, [s * 0.102, 1.84, 0.26], 0.0017, brass, 2, 6)
        for i in range(8):
            a = 0.25 + i * 0.71
            ball(
                [s * 0.071, 1.842 - 0.009 * i, 0.341 - 0.005 * i],
                (0.0017, 0.0021, 0.0018),
                dye(skin, 0.15, 0.47),
                4,
                6,
                6,
            )
    cable(
        [
            [-0.009, 1.856, 0.395],
            [-0.006, 1.872, 0.405],
            [0.006, 1.872, 0.405],
            [0.009, 1.856, 0.395],
        ],
        0.0016,
        gold,
        2,
        6,
    )
    # Sagging travelling cap with a rolled band, moon pin and feather.
    a, t = np.meshgrid(np.linspace(0, tau, 80), np.linspace(0, 1, 36))
    h = 1.954 + 0.27 * t - 0.08 * t**4 + 0.014 * np.sin(a * 3 + 2 * t)
    r = (0.126 + 0.04 * np.sin(5 * t)) * (1 - t**1.7) + 0.008 * np.cos(
        14 * a + t * 3
    ) * (1 - t)
    p = np.stack(
        [r * np.cos(a) + 0.236 * t**2, h, 0.289 + r * np.sin(a) - 0.079 * t], axis=2
    )
    surface(p, robe, 3, 6)
    for i in range(12):
        a = np.linspace(0, tau, 92)
        p = np.stack(
            [
                0.129 * np.cos(a),
                1.94 + i * 0.006 + 0.009 * np.cos(a * 3),
                0.284 + 0.13 * np.sin(a),
            ],
            axis=1,
        )
        tube(
            p, 0.0068, gold if i in [1, 9] else dye(wine), 2 if i in [1, 9] else 3, 6, 6
        )
    ball([0.009, 1.974, 0.422], (0.026, 0.029, 0.009), brass, 2, 6, 22)
    star(V([0.009, 1.974, 0.434]), 0.022, 2, 6)
    for i in range(28):
        a = R(-1, 1)
        cable(
            [
                [0.082, 1.986, 0.383],
                [0.14, 2.038, 0.34],
                [0.17 + a * 0.033, 2.16, 0.34],
                [0.14 + a * 0.05, 2.228 + a * 0.077, 0.29],
            ],
            np.linspace(0.0027, 0.0002, 10),
            dye(moss, 0.6, 2.0),
            6,
            6,
            10,
        )
    for part in vs[accessory_start:]:
        if int(part["b"][0, 0]) in (6, 53, 54):
            part["v"][:, :3] = new_eye + fit * (part["v"][:, :3] - old_eye)
            part["v"][:, 3:6] = unit(part["v"][:, 3:6] / fit)
    return rig


def maps():
    # One illuminated manuscript drives both the atlas and the concertina page.
    page = Image.new("RGB", (1536, 1024), "#f7dea2")
    d = ImageDraw.Draw(page)

    def font(n):
        return ImageFont.truetype(
            "/usr/share/fonts/opentype/urw-base35/URWBookman-LightItalic.otf", n
        )

    for k, title in enumerate(["De Luna Alterâ", "Ars Nocturna"]):
        x = 768 * k
        for b in [32, 38, 51, 66]:
            d.rectangle(
                (x + b, b, x + 767 - b, 1023 - b),
                outline="#874329",
                width=2 if b != 51 else 6,
            )
        d.text((x + 384, 136), title, anchor="mm", font=font(68), fill="#8e2010")
        for y in [76, 945]:
            for i in range(30):
                u = x + 80 + 21 * i
                d.line((u, y, u + 10, y + 6, u + 19, y - 4), fill="#423117", width=3)
        for r in [25, 35, 61, 87, 111, 138, 173, 192, 202]:
            d.ellipse(
                (x + 384 - r, 408 - r, x + 384 + r, 408 + r),
                outline="#80442b",
                width=4 if r % 2 else 2,
            )
        for i in range(96):
            a = i * tau / 96

            def polar(r, t, x=x):
                return (x + 384 + cos(t) * r, 408 + sin(t) * r)

            d.line(
                [polar(172, a), polar(191 if i % 3 == 0 else 183, a)],
                fill="#4a3522",
                width=3,
            )
            if i % 12 == 0:
                d.line(
                    [polar(170, a), polar(170, a + tau * 0.375)],
                    fill="#a22313",
                    width=4,
                )
                d.text(
                    polar(153, a),
                    "ᚠᛉᚦᚨᚱᛗᛏᛃ"[i // 12],
                    font=ImageFont.truetype(
                        "/usr/share/fonts/truetype/noto/NotoSansRunic-Regular.ttf", 29
                    ),
                    anchor="mm",
                    fill="#3d1a0c",
                )
        for i, line in enumerate(
            [
                "Ad lucem in tenebris, ex pulvere",
                "stellarum.  Unum circulum ducas,",
                "in medio scribe nomen.  Lux fugit",
                "per annos, per maria, per umbras.",
                "Luna altera surgat in aethere.",
                "Aperi alas.   Vola, parva stella.",
            ]
        ):
            d.text(
                (x + 92, 630 + 50 * i),
                line,
                font=font(33),
                fill="#29140c" if i % 3 else "#a31c0b",
            )
    page.save(out / "folio.png")
    random = np.random.default_rng(144)
    field = 0
    for i, n in enumerate([12, 27, 50, 122, 300, 1024]):
        layer = Image.fromarray(random.uniform(0, 255, (n, n)).astype("uint8"))
        field = field + np.asarray(
            layer.resize((1024, 1024), Image.Resampling.BICUBIC), float
        )
    grain = np.clip(128 + (field / 6 - 128) * 1.7, 0, 255).astype("uint8")
    Image.fromarray(np.repeat(grain[:, :, None], 3, axis=2)).save(out / "grain.png")
    doc = {"materials": {}, "graphs": {}, "slots": [], "particles": 3500}
    for name, rough, metal, model in [
        ("stone", 0.9, 0, "standard"),
        ("wood", 0.63, 0.02, "standard"),
        ("brass", 0.32, 0.82, "standard"),
        ("wool", 0.79, 0, "cloth"),
        ("face", 0.57, 0, "skin"),
        ("cornea", 0.18, 0, "eye"),
        ("silk", 0.58, 0, "hair"),
        ("folio", 0.89, 0, "standard"),
        ("ember", 0.5, 0, "standard"),
        ("rune", 0.55, 0.45, "standard"),
        ("aether", 0.23, 0.4, "standard"),
        ("wear", 0.62, 0.1, "standard"),
        ("ceramic", 0.26, 0.23, "standard"),
        ("window", 0.3, 0.2, "standard"),
    ]:
        node = {
            "op": "gltf_pbr",
            "type": "surfaceshader",
            "base_color": [1.0, 1.0, 1.0],
            "metallic": metal,
            "roughness": rough,
        }
        nodes = {"s": node}
        if name in ("folio", "wear"):
            nodes["map"] = {
                "op": "image",
                "type": "color3",
                "file": "folio.png" if name == "folio" else "grain.png",
            }
            node["base_color"] = "@map"
        doc["materials"][name] = {"base": {"graph": name}, "model": model}
        doc["graphs"][name] = {"nodes": nodes}
        doc["slots"].append(name)
    (out / "surfaces.json").write_text(json.dumps(doc))


def candle(p, h, r=0.033):
    post(p + 0.014 * Y, r * 1.89, 0.028, brass, 2)
    post(p + 0.5 * h * Y, r, h, parchment, 0, 22)
    for i in range(8):
        a = R(0, tau)
        n = p + r * (X * sin(a) + Z * cos(a))
        j = R(0.019, h * 0.81)
        rod(n + Y * (h - j), n + Y * h, 0.005, dye(parchment), 0, N=6)
    rod(p + h * Y, p + (h + 0.04) * Y, 0.003, ink, 0)
    weave(
        [p + (h + t) * Y + X * t * t * 2.2 for t in [0.012, 0.021, 0.035, 0.054, 0.08]],
        [0.004, 0.013, 0.014, 0.009, 0.0003],
        flame,
        8,
        0,
        5,
        0,
        12,
    )


def vial(p, h, c):
    r = h * R(0.133, 0.23)
    q = [
        p + h * f * Y
        for f in [0, 0.04, 0.32, 0.52, 0.68, 0.75, 0.82, 0.94, 0.947, 0.974, 0.99, 1]
    ]
    tube(
        q,
        np.array([0.02, 0.89, 1, 0.97, 0.82, 0.54, 0.33, 0.35, 0.48, 0.48, 0.32, 0.01])
        * r,
        c,
        12,
        0,
        14,
    )
    post(p + h * Y, r * 0.29, h * 0.135, oak, 1, 9)
    for f in [0.093, 0.24, 0.84]:
        post(p + Y * f * h, r * (0.99 if f < 0.5 else 0.36), h * 0.041, brass, 2, 14)


def shelves(x, y, z, n):
    for row in range(n):
        base = V([x, y + row * 0.418, z])
        box(base, [1.54, 0.049, 0.36], dye(oak), 1, bevel=0.009)
        if row % 3 == 2:
            for k in range(10):
                vial(
                    base + [R(-0.65, 0.65), 0.026, R(-0.081, 0.101)],
                    R(0.11, 0.34),
                    rng.choice([wine, moss, brass, ivory]),
                )
            continue
        left = -0.68
        while left < 0.64:
            w = R(0.033, 0.104)
            h = R(0.212, 0.36)
            z1 = R(0.19, 0.27)
            p = base + V([left + w * 0.5, 0.024 + h * 0.5, R(-0.02, 0.032)])
            c = dye(rng.choice([oak, wine, moss, ebony, robe]))
            box(p, [w, h, z1], c, 1, bevel=0.006)
            for t in [-0.4, -0.32, 0.12, 0.34]:
                box(
                    p + Y * (t * h) + Z * (z1 * 0.5),
                    [w * 0.96, 0.0055, 0.006],
                    brass,
                    2,
                )
            box(
                p + Y * (h * 0.22) + Z * (z1 * 0.5),
                [w * 0.67, 0.028, 0.003],
                dye(parchment, 0.15, 0.38),
                1,
            )
            left += w + 0.004
    for s in [-1, 1]:
        post(
            V([x + 0.737 * s, y + 0.205 * (n - 1), z + 0.135]), 0.053, 0.422 * n, ebony
        )
        for i in range(n):
            post(V([x + 0.737 * s, y + 0.418 * i, z + 0.135]), 0.068, 0.036, brass, 2)


def chamber():
    # Circular stone tower, ribs and a rose window cut through the north side.
    for i in range(17):
        y = i * 0.299 + 0.143
        for j in range(32):
            a = tau * (j + (i % 2) * 0.5) / 32
            u = V([sin(a), 0, cos(a)])
            if u[2] < 0 and (3 * u[0] + 0.05) ** 2 + (y - 2.032) ** 2 < 1.36**2:
                continue
            box(
                u * 3 + Y * y,
                [0.568, R(0.278, 0.298), R(0.25, 0.299)],
                dye((0.23, 0.21, 0.17), 0.42, 1.1),
                0,
                bevel=0.017,
                rot=ry(a),
            )
    for i in range(12):
        a = tau * i / 12
        u = V([sin(a), 0, cos(a)])
        if abs(a - pi) < 0.1:
            continue
        post(u * 2.83 + Y * 2.4, 0.144, 4.8, ebony)
        for y in [0.3, 1.04, 2.67, 3.53, 3.62]:
            post(u * 2.83 + Y * y, 0.16, 0.073, brass, 2)
        rod(u * 2.831 + 3.17 * Y, 4.93 * Y, 0.127, oak)
    for i in range(21):
        box([(i - 10) * 0.31, -0.069, 0], [0.305, 0.137, 6.4], dye(oak), 1, bevel=0.006)
    c = V([0, 2.032, -2.89])
    rod(c - Z * 0.155, c - Z * 0.098, 1.47, moon, 13, N=84)
    for r, w in [
        (0.145, 0.026),
        (0.28, 0.012),
        (0.89, 0.032),
        (0.961, 0.017),
        (1.08, 0.128),
        (1.197, 0.027),
    ]:
        ring(c, r, w, brass if w < 0.03 else ebony, 2 if w < 0.03 else 1, N=78)
    for i in range(16):
        a = i * tau / 16
        v = X * cos(a) + Y * sin(a)
        rod(c + v * 0.146, c + v * 1.02, 0.023, ebony, 1, N=8)
        ring(c + v * 0.724, 0.135, 0.012, brass, 2, N=26)
        ball(c + v * 0.919 + Z * 0.022, [0.035] * 3, gold, 2, N=8)
    star(c + Z * 0.02, 0.23, 2)
    for x in [-1.692, 1.692]:
        shelves(x, 0.25, -1.55, 8)
    for x in [-1.731]:
        shelves(x, 0.19, -0.571, 4)
        candle(V([x, 1.47, -0.431]), 0.234)
    # Worktable with split planks, pegged corners and an inlaid measuring edge.
    for i in range(8):
        box(
            [0, 1.014, 0.297 + i * 0.149],
            [3.22, 0.131, 0.146],
            dye(oak),
            1,
            bevel=0.004,
        )
    for x in [-1.4, 1.4]:
        for z in [0.39, 1.24]:
            post(V([x, 0.495, z]), 0.112, 0.99, ebony, 1)
            post(V([x, 1.08, z]), 0.019, 0.009, brass, 2)
    box([0, 1.082, 1.38], [3.15, 0.005, 0.036], brass, 2)
    for i in range(130):
        box(
            [(i - 65) * 0.024, 1.085, 1.38],
            [0.002, 0.003, 0.028 if i % 5 == 0 else 0.013],
            ink,
            1,
        )
    for x, z in [(-0.823, 0.654), (0.863, 0.735)]:
        for k in range(3):
            candle(V([x + (k - 1) * 0.092, 1.08, z + R(-0.095, 0.11)]), R(0.135, 0.39))
    for s in [-1, 1]:
        for i in range(14):
            vial(
                V([s * R(0.941, 1.53), 1.08, R(0.358, 1.245)]),
                R(0.108, 0.373),
                dye(rng.choice([moss, wine, brass, ivory])),
            )
        for i in range(12):
            a = R(-0.42, 0.42)
            p = V([s * R(0.832, 1.417), 1.082, R(1.126, 1.323)])
            box(p, [0.344, 0.001, 0.136], dye(parchment, 0.33, 0.85), 0, rot=ry(a))
    # Inkwell, turned dip nib, cut feather, loose copper and stacked codices.
    inkpot = V([-0.568, 1.08, 0.521])
    for h, r, l, c, k in [
        (0.015, 0.074, 0.027, brass, 2),
        (0.064, 0.062, 0.082, moss, 12),
        (0.109, 0.047, 0.021, gold, 2),
        (0.118, 0.038, 0.01, ink, 1),
    ]:
        post(inkpot + Y * h, r, l, c, k, 26)
    start = inkpot + Y * 0.081
    end = start + V([-0.128, 0.423, -0.068])
    axis = unit(end - start)
    rod(start, end, 0.0029, parchment, 0, N=7)
    for i in range(84):
        u = R(0.33, 1.0)
        p = start + (end - start) * u
        s = (-1) ** i
        w = 0.048 * sin((u - 0.33) / 0.67 * pi) ** 0.83
        rod(
            p,
            p + X * s * w + axis * R(0.031, 0.067),
            R(0.0012, 0.0033),
            dye(ivory),
            0,
            N=5,
        )
    for i in range(36):
        p = V([R(-0.793, -0.452), 1.091 + R(0.0, 0.009), R(0.884, 1.229)])
        post(p, 0.022, 0.0037, dye(brass), 2, N=12)
        ring(p + 0.002 * Y, 0.018, 0.0013, gold, 2, axis=Y, N=16, segs=4)
    for i, c in enumerate([moss, wine, ebony]):
        p = V([0.822, 1.111 + 0.058 * i, 1.127])
        rot = ry(i * 0.34 - 0.35)
        box(
            p,
            [0.283, 0.049, 0.236],
            dye(parchment, 0.61, 0.79),
            0,
            bevel=0.003,
            rot=rot,
        )
        for s in [-1, 1]:
            box(p + Y * s * 0.025, [0.294, 0.008, 0.243], c, 1, bevel=0.003, rot=rot)
            for t in [-1, 1]:
                box(
                    p + rot @ V([s * 0.138, 0.032, t * 0.11]),
                    [0.026, 0.005, 0.021],
                    brass,
                    2,
                    rot=rot,
                )
        box(
            p + rot @ V([0.144, 0, 0]), [0.017, 0.056, 0.24], c, 1, bevel=0.007, rot=rot
        )
        for t in [-0.09, -0.077, 0.062, 0.089]:
            box(p + rot @ V([0.146, 0, t]), [0.017, 0.059, 0.006], brass, 2, rot=rot)
    # Brass orrery and a suspended sphere turning over the monitor's shoulder.
    p = V([-0.962, 1.736, 0.174])
    post(p - 0.36 * Y, 0.032, 0.72, brass, 2)
    for r in [0.198, 0.237, 0.284, 0.328]:
        a = np.linspace(0, tau, 80)
        rot = ry(r * 18) @ rx(r * 8)
        tube(
            p + r * (np.cos(a)[:, None] * X + np.sin(a)[:, None] * Y) @ rot.T,
            0.0061,
            gold,
            2,
        )
    ball(p, [0.129] * 3, moss, 12, N=34)
    for i in range(28):
        a = i * tau / 28
        ball(
            p + 0.233 * (X * cos(a) + Z * sin(a)),
            [R(0.007, 0.03)] * 3,
            dye(gold),
            2,
            N=8,
        )
    for i in range(21):
        a = R(0, tau)
        q = V([2.21 * cos(a), R(2.24, 3.9), 2.21 * sin(a)])
        rod(q, q + Y * 2, 0.0033, iron, 2, N=6)
        ball(q, [0.026] * 3, gold, 2, N=10)
        candle(q, 0.104, 0.022)


seal = V([-0.164, 1.099, 0.801])


def path(t):
    # A single continuous line, including the return to the top of the star.
    q = t * 2
    if q <= 1:
        a = q * tau
        return seal + 0.15 * (sin(a) * X + cos(a) * Z)
    p = (q - 1) * 5
    n = int(p)

    def vertex(i):
        return seal + 0.15 * (sin(tau * 0.4 * i) * X + cos(tau * 0.4 * i) * Z)

    return vertex(n) + (p - n) * (vertex(n + 1) - vertex(n))


def study():
    # Book block with a flexible spine and individual curled leaves.
    base = V([0.415, 1.09, 0.826])
    box(base, [0.53, 0.018, 0.379], wine, 1, bevel=0.006)
    for s in [-1, 1]:
        box(
            base + s * X * 0.121 + Y * 0.028,
            [0.238, 0.055, 0.342],
            dye(parchment),
            0,
            bevel=0.008,
        )
        for i in range(8):
            u, v = np.meshgrid(np.linspace(0, 1, 26), np.linspace(0, 1, 19))
            z = (0.5 - v) * 0.341
            y = (
                0.061
                + 0.026 * np.sin((u + 0.05) * pi)
                + 0.0019 * i
                + 0.0018 * np.sin(v * 12 + u * 5)
                + 0.004 * np.cos(v * 4) * u**4
            )
            p = (
                base
                + X * ((0.25 - i * 0.001) * s * u)[:, :, None]
                + Y * y[:, :, None]
                + Z * z[:, :, None]
            )
            surface(p, ivory if i == 7 else dye(parchment), 7 if i == 7 else 0, 0)
            vs[-1]["v"][:, 6] = (0.5 + 0.5 * u * s).flatten()
        for k in [-1, 1]:
            box(
                base + X * s * 0.25 + k * Z * 0.169,
                [0.026, 0.032, 0.037],
                brass,
                2,
                bevel=0.004,
            )
    cable(
        [
            base + Y * 0.07,
            base + Y * 0.145 - Z * 0.139,
            base - Z * 0.203 + Y * 0.054,
            base - Z * 0.3,
        ],
        0.004,
        wine,
        3,
        N=20,
    )
    # Scroll. 29 strips of vellum ride a pair of rigid spindles.
    u, v = np.meshgrid(np.linspace(0, 1, 29), np.linspace(0, 1, 11))
    p = np.stack(
        [(u - 0.5) * 0.494, (0.5 - v) * 0.258, 0.0017 * np.sin(v * 6 + u * 12)], axis=2
    )
    grid(p, p * 0 - Z, ivory, 7, 56)
    vs[-1]["b"][:, 0] = np.tile(np.arange(56, 85), 11)
    vs[-1]["v"][:, 12] = 1.0
    for j in [85, 86]:
        post(V([0.0, 0.0, 0.0]), 0.017, 0.284, oak, 1, 20, j)
        for s in [-1, 1]:
            post(s * Y * 0.144, 0.025, 0.011, brass, 2, 20, j)
            ball(s * Y * 0.164, [0.02, 0.024, 0.02], gold, 2, j, 14)
        for a in np.linspace(0, tau, 14, endpoint=False):
            d = 0.017 * (X * cos(a) + Z * sin(a))
            rod(d - Y * 0.132, d + Y * 0.132, 0.0014, brass, 2, j, 5)
    # Astrolabe, index marks and an animated ink stroke.
    for r, h, c, k in [
        (0.256, 0.007, brass, 2),
        (0.245, 0.009, ebony, 1),
        (0.19, 0.012, moss, 12),
    ]:
        post(seal - Y * 0.012, r, h, c, k, 72)
    for r in [0.208, 0.231, 0.174, 0.106, 0.058]:
        ring(seal - Y * 0.007, r, 0.0026, brass, 2, axis=Y, N=64)
    for i in range(96):
        a = tau * i / 96
        v = X * sin(a) + Z * cos(a)
        rod(
            seal + v * 0.21 - Y * 0.009,
            seal + v * (0.23 if i % 4 == 0 else 0.219) - Y * 0.009,
            0.0018,
            gold,
            2,
            N=5,
        )
        if i % 8 == 0:
            star(seal + v * 0.201 - Y * 0.003, 0.012, 2, 0, Y)
    for i in range(200):
        rod(path(i / 200), path((i + 1) / 200), 0.0027, blue, 9, N=7)
        vs[-1]["v"][:, 13] = (i + 0.5) / 200
    for i in range(3):
        j = 87 + i
        ring(V([0, 0, 0]), 0.118 + i * 0.031, 0.0015, blue, 10, j, axis=Y, N=74)
        for a in np.arange(28) * tau / 28:
            v = X * cos(a) + Z * sin(a)
            rod(v * (0.11 + i * 0.031), v * (0.129 + i * 0.031), 0.0015, blue, 10, j, 5)
    # A brass moth with two articulated wings and luminous eye-spots.
    ball([0, 0, 0], [0.012, 0.012, 0.051], gold, 2, 90)
    for s in [-1, 1]:
        j = 91 if s > 0 else 92
        for n in range(2):
            a, r = np.meshgrid(np.linspace(0, tau, 36), np.linspace(0.01, 1, 9))
            p = np.stack(
                [
                    s * ((1 + r * np.cos(a)) * (0.043 + n * 0.017)),
                    0.004 * np.sin(a * r * 2),
                    (0.029 + n * 0.013) * r * np.sin(a) + n * 0.054 - 0.032,
                ],
                axis=2,
            )
            surface(p, gold if n == 0 else blue, 10, j)
            tube(p[-1], 0.002, gold, 2, j, 6)
            for k in range(0, 36, 6):
                tube(p[:, k], 0.0013, brass, 2, j, 5)
            ball(
                [s * (0.043 + n * 0.017), 0.005, n * 0.054 - 0.032],
                [0.011, 0.005, 0.009],
                gold,
                2,
                j,
                10,
            )
        cable(
            [
                V([0, 0, 0.03]),
                [0.009 * s, 0.012, 0.05],
                [s * 0.01, 0.012, 0.078],
                [s * 0.032, 0.022, 0.081],
            ],
            0.001,
            gold,
            2,
            90,
            7,
        )


def sat(x):
    return max(0, min(1, x))


def smooth(t, a, b):
    x = sat((t - a) / (b - a))
    return x * x * (3 - 2 * x)


def transform(rotation, origin, dest):
    mat = np.eye(4)
    mat[:3, :3] = rotation
    mat[:3, 3] = dest - rotation @ origin
    return mat


def align(a, b):
    a = unit(a)
    b = unit(b)
    x, y, z = np.cross(a, b)
    m = V([[0, -z, y], [z, 0, -x], [-y, x, 0]])
    return np.eye(3) + m + m @ m / max(0.00001, 1 + a @ b)


def motion(t, pos):
    j = np.repeat(np.eye(4)[None, :, :], 96, axis=0)
    mix = lambda a, b, f: a + f * (b - a)
    ramp = lambda a, b: smooth(t, a, b)
    lift = ramp(15.3, 17.45)
    unroll = ramp(16.6, 19.6)
    cast = ramp(9.9, 11.42) * (1 - ramp(13.3, 14.63))
    finale = ramp(23, 25.4)
    trace = sat((t - 4) / 6)
    point = path(trace)
    # Unrolling keeps the outer paper tangent to each spindle.
    mid = V([0.0, 1.115, 0.447]) + lift * V(
        [0.006 * cos(t), 0.31 + 0.014 * sin(t * 2), 0.367 + 0.013 * cos(t)]
    )
    roll = rx(pi * 0.5 - 1.12 * lift) @ rz(0.051 * sin(t * 1.7) * lift)
    wide = 0.038 + 0.21 * unroll
    for i in range(29):
        x = (i - 14) * 0.494 / 28
        side = np.sign(x)
        excess = max(0, abs(x) - wide)
        a = excess / 0.021
        r = ry(side * a)
        dst = V(
            [
                side * (min(abs(x), wide) + 0.021 * sin(a)),
                0,
                0.021 * (cos(a) - 1)
                + 0.018 * unroll * (1 - (min(abs(x), wide) / wide) ** 2),
            ]
        )
        j[56 + i] = transform(roll @ r, X * x, mid + roll @ dst)
    for n, s in enumerate([-1, 1]):
        j[85 + n] = transform(
            roll @ ry(s * (0.248 - wide) / 0.021),
            X * 0,
            mid + roll @ V([s * wide, 0, -0.021]),
        )
    # Breathing and head tracking in model space, after the large spine bend.
    yaw = (
        0.23 * (1 - ramp(1.46, 3.9))
        - 0.14 * ramp(2, 4)
        + 0.095 * sin(t * 2.4) * (1 - lift)
        + lift * (0.133 * sin((t - 17) * 2.23) + 0.16)
        + 0.12 * finale
    )
    # A rounded, forward-folded spine, length preserving at every link.
    extend = 0.14 * cast + 0.09 * lift + 0.075 * finale + 0.019 * sin(2.3 * t)
    pelvis = V([0, 1.692, -0.475])
    spine = [pelvis]
    for i, angle in enumerate([-0.106, 0.407, 1.28, 2.329, 2.59]):
        theta = angle - extend * (i * 0.48)
        d = pos[i + 2] - pos[i + 1]
        direction = V([0, cos(theta), sin(theta)])
        start = spine[-1]
        j[i + 1] = transform(align(d, direction), pos[i + 1], start)
        spine.append(start + direction * np.linalg.norm(d))
    hp = spine[-1]
    for s, b in [(1, 26), (-1, 49)]:
        hip = pelvis + pos[b] - pos[1]
        foot = pos[b + 2] + Z * (-0.486 + s * 0.087)
        a = np.linalg.norm(pos[b] - pos[b + 1])
        c = np.linalg.norm(pos[b + 1] - pos[b + 2])
        d = foot - hip
        L = np.linalg.norm(d)
        u = unit(d)
        r = (L * L + a * a - c * c) / (2 * L)
        knee = hip + r * u + unit(Z - u * u[2]) * max(0, a * a - r * r) ** 0.5
        for i, (x, y) in enumerate([(hip, knee), (knee, foot)]):
            j[b + i] = transform(
                align(pos[b + i + 1] - pos[b + i], y - x), pos[b + i], x
            )
        j[b + 2 : b + 4] = transform(ry(s * 0.13), pos[b + 2], foot)
    head = (
        ry(yaw)
        @ rx(0.37 + 0.053 * sin(t * 1.85) - 0.30 * cast - 0.03 * lift - 0.44 * finale)
        @ rz(0.044 * sin(t * 1.46))
    )
    j[6] = transform(head, pos[6], hp)
    for idx in [53, 54]:
        j[idx] = j[6] @ transform(
            np.eye(3),
            X * 0,
            X * (0.0032 * sin(t * 3) * lift)
            + Y * (-0.0038 + 0.004 * finale + 0.001 * sin(t * 3.2)),
        )
    j[55] = j[6] @ transform(
        rx(0.065 * (0.5 + 0.5 * sin(t * 19)) * lift), pos[55], pos[55]
    )
    for n in range(3):
        size = 0.0001 + 0.95 * ramp(9.93, 10.85) * (1 - ramp(13, 14.4))
        j[87 + n] = transform(
            rx(n * 0.61 + t * 0.62) @ ry(t * 1.75 + n) @ rz(0.73 * n + t * 0.61) * size,
            X * 0,
            seal + Y * (0.038 + 0.337 * cast),
        )
    fly = ramp(24.51, 25.46)
    mouse = V(
        [
            0.031 + 0.126 * sin(t * 2.41) + 0.194 * fly,
            1.452 + 0.361 * fly + 0.039 * sin(t * 5.13),
            0.913 + 0.068 * cos(t * 2.71),
        ]
    )
    for n in range(3):
        j[90 + n] = transform(
            ry(-0.6 * t)
            @ rz([0, 1, -1][n] * sin(t * 31) * 0.91 + sin(t * 5) * 0.26)
            * max(0.0001, fly),
            X * 0,
            mouse,
        )
    # Two independent analytic elbow solves. The index fingertip is the effector.
    for s, b in [(1, 8), (-1, 31)]:
        hand = b + 2
        fingertip = pos[b + 8] + V([s * 0.001, -0.016, 0.027])
        if s == -1:
            tip = mix(V([-0.36, 1.173, 0.624]), point + Y * 0.007, ramp(1.82, 4))
            tip += cast * V([-0.073, 0.37, -0.105])
        else:
            tip = V(
                [
                    0.34 + 0.026 * sin(t * 1.3),
                    1.228 + 0.008 * sin(t * 1.6),
                    0.824 + 0.021 * cos(t * 1.3),
                ]
            ) + cast * V([0.016, 0.203, 0.045])
        grab = ramp(13.34, 15.4)
        grip = mid + roll @ V([s * wide, -0.052, -0.021])
        tip = mix(tip, grip, grab)
        rot = ry(-s * (0.35 + 0.25 * grab)) @ rx(0.04 - 0.32 * lift)
        wrist = tip - rot @ (fingertip - pos[hand])
        wrist = mix(wrist, mid + roll @ V([s * (wide + 0.079), -0.094, -0.106]), grab)
        shoulder = spine[3] + V([s * 0.142, -0.112, 0.079])
        d = wrist - shoulder
        L = np.linalg.norm(d)
        first, second = (
            np.linalg.norm(pos[b + 1] - pos[b]),
            np.linalg.norm(pos[hand] - pos[b + 1]),
        )
        axis = unit(d)
        if L > first + second - 0.002:
            shoulder += axis * (L - first - second + 0.002)
            L = first + second - 0.002
        pole = V([s * 0.46, -0.59, -0.71])
        u = unit(pole - axis * (axis @ pole))
        adj = (L * L + first * first - second * second) / (2 * L)
        elbow = shoulder + axis * adj + u * max(0, first * first - adj * adj) ** 0.5
        j[b - 1] = transform(
            align(pos[b] - pos[b - 1], shoulder - spine[3]), pos[b], shoulder
        )
        j[b] = transform(align(pos[b + 1] - pos[b], elbow - shoulder), pos[b], shoulder)
        j[b + 1] = transform(
            align(pos[hand] - pos[b + 1], wrist - elbow), pos[b + 1], elbow
        )
        j[hand : hand + 16] = transform(rot, pos[hand], wrist)
        for k in [7, 10, 13]:
            root = pos[hand + k]
            j[hand + k : hand + k + 3] = j[hand] @ transform(
                rx(-0.72 - 0.17 * cast) @ ry(-s * 0.486), root, root
            )
        if grab > 0:

            def on_handle(x, y, z, s=s):
                return mid + roll @ V([s * (wide + x), y, z - 0.021])

            aim = on_handle(0.023, -0.098, -0.009)
            r = align(pos[hand + 7] - pos[hand], aim - wrist)
            j[hand] = mix(j[hand], transform(r, pos[hand], wrist), grab)
            for n, k in enumerate([1, 4, 7, 10, 13]):
                v = hand + k
                y = -0.053 - (n - 1) * 0.024
                points = [
                    on_handle(x, y, z)
                    for x, z in [
                        (0.03, -0.013),
                        (0.026, 0.012),
                        (0.006, 0.025),
                        (-0.012, 0.021),
                    ]
                ]
                if n == 0:
                    points = [
                        on_handle(x, -0.081, z)
                        for x, z in [
                            (0.045, -0.062),
                            (0.021, -0.042),
                            (0.003, -0.029),
                            (-0.021, -0.019),
                        ]
                    ]
                for i in range(3):
                    dest = points[i + 1] - points[i]
                    src = pos[v + min(2, i + 1)] - pos[v + min(1, i)]
                    j[v + i] = mix(
                        j[v + i],
                        transform(align(src, dest), pos[v + i], points[i]),
                        grab,
                    )
    return np.concatenate(
        [j.transpose(0, 2, 1).reshape(-1), point, [trace], mouse, [cast]]
    )


def shoot():
    # An arc from the oculus, macro inserts, a reverse off the left shoulder.
    shots = [
        (
            "spire",
            2.8,
            [2.602, 1.19, -0.676],
            [2.547, 1.231, 0.178],
            [0, 1.147, -0.083],
            [0, 1.181, -0.069],
            55,
            55,
        ),
        (
            "vigil",
            1.2,
            [1.296, 1.875, 2.186],
            [0.886, 1.843, 2.087],
            [0, 1.617, 0.317],
            [0.02, 1.631, 0.32],
            45,
            42,
        ),
        (
            "ink",
            3,
            [-0.425, 1.558, 1.584],
            [-0.564, 1.429, 1.262],
            [-0.037, 1.118, 0.826],
            [-0.142, 1.12, 0.795],
            39,
            34,
        ),
        (
            "seal",
            3.5,
            [0.055, 1.944, 1.146],
            [-0.275, 1.885, 1.032],
            [-0.098, 1.077, 0.77],
            [-0.151, 1.087, 0.799],
            39,
            33,
        ),
        (
            "orbit",
            3.5,
            [-1.02, 1.403, 1.836],
            [0.815, 1.493, 1.966],
            [-0.093, 1.602, 0.561],
            [-0.015, 1.65, 0.471],
            47,
            42,
        ),
        (
            "spindles",
            3,
            [0.632, 1.458, 1.215],
            [0.26, 1.374, 1.135],
            [0.052, 1.166, 0.472],
            [0.026, 1.286, 0.602],
            43,
            41,
        ),
        (
            "open",
            3.4,
            [-0.769, 1.454, 1.886],
            [-0.398, 1.577, 1.849],
            [0, 1.645, 0.591],
            [0.018, 1.701, 0.569],
            46,
            43,
        ),
        (
            "page",
            2.6,
            [0.37, 1.92, 0.296],
            [0.246, 1.926, 0.391],
            [0.035, 1.422, 0.807],
            [-0.025, 1.443, 0.844],
            39,
            36,
        ),
        (
            "reading",
            2,
            [0.328, 1.947, 0.968],
            [0.153, 1.927, 0.991],
            [0, 1.952, 0.329],
            [0.015, 2.011, 0.32],
            27,
            29,
        ),
        (
            "flight",
            3,
            [-0.523, 1.792, 1.638],
            [-1.39, 1.491, 2.392],
            [0.041, 1.864, 0.604],
            [0.025, 1.694, 0.501],
            39,
            41,
        ),
    ]
    script = {"hz": 60, "start": shots[0][0], "takes": {}}
    for i, (name, seconds, a, b, c, d, f, g) in enumerate(shots):
        ticks = round(seconds * 60)
        take = {
            "ticks": ticks,
            "camera": [
                [0, {"eye": a, "target": c, "fov": f}],
                [ticks, {"eye": b, "target": d, "fov": g}],
            ],
        }
        if i < len(shots) - 1:
            take["next"] = shots[i + 1][0]
        script["takes"][name] = take
    for take, at, name in [
        ("vigil", 48, "chime"),
        ("ink", 0, "scribe"),
        ("seal", 104, "conjure"),
        ("spindles", 65, "touch"),
        ("spindles", 153, "paper"),
        ("reading", 58, "wings"),
    ]:
        script["takes"][take].setdefault("cues", []).append(
            [at, {"type": "sound", "node": "tower/desk", "clip": name}]
        )
    return script


def cook():
    maps()
    meshes = {}

    def capture(name, func):
        first = sum(map(len, fs)) * 3
        v = func()
        meshes[name] = {
            "levels": [{"start": first, "end": sum(map(len, fs)) * 3}],
            "center": [0, 1, 0],
            "radius": -1,
        }
        return v

    rig = capture("wizard", wizard)
    capture("chamber", chamber)
    capture("study", study)
    np.concatenate(vs).tofile(out / "vertices.bin")
    np.concatenate(fs).astype("<u4").tofile(out / "indices.bin")
    print("Triangles", sum(map(len, fs)))
    lights = [
        ([-0.76, 1.53, 0.81], [4.8, 1.72, 0.365], 2.3),
        ([0.87, 1.492, 0.732], [2.9, 1.07, 0.296], 2.3),
        ([0.25, 2, -1.187], [0.441, 1.428, 2.774], 4),
        ([0.057, 1.981, 1.55], [1.275, 0.965, 0.716], 2.4),
        ([1.09, 1.17, -0.827], [0.675, 0.835, 1.11], 2.6),
        ([-0.164, 1.22, 0.801], [0.021, 0.07, 0.074], 1.843),
    ]
    nodes = [{"id": name, "component": {"mesh": name}} for name in meshes]
    for i, (p, c, r) in enumerate(lights):
        nodes.append(
            {
                "id": "lamp" + str(i),
                "local": {"position": p},
                "component": {"light": {"color": c, "range": r, "shadow": True}},
            }
        )
    for i, (p, size, col, emit) in enumerate(
        [
            ([0, 0.94, 0.82], [3.18, 0.21, 1.11], oak, [0, 0, 0]),
            ([0, 2.03, -3.1], [2.2, 2.23, 0.07], moss, [0.062, 0.155, 0.458]),
            ([-1.7, 1.6, -1.52], [1.48, 3.2, 0.265], oak, [0, 0, 0]),
            ([1.7, 1.6, -1.52], [1.48, 3.2, 0.265], oak, [0, 0, 0]),
        ]
    ):
        nodes.append(
            {
                "id": "solid" + str(i),
                "local": {"position": p},
                "component": {"solid": size, "data": {"albedo": col, "emission": emit}},
            }
        )
    nodes.append(
        {"id": "dust", "component": {"effect": {"name": "dust", "repeat": True}}}
    )
    nodes.append(
        {"id": "desk", "local": {"position": [0, 1.36, 0.694]}, "component": {}}
    )
    from music import score

    assets = score(out)
    doc = {
        "sounds": assets,
        "scene": {
            "version": 1,
            "prefabs": {"studio": nodes},
            "instances": [{"id": "tower", "prefab": "studio"}],
        },
        "materials": "surfaces.json",
        "atlas": {
            "meshes": meshes,
            "effects": {
                "dust": {"color": [0.84, 0.62, 0.35], "duration": 3, "spread": 1}
            },
        },
        "rooms": [{"center": [0, 1.864, 0.96], "half_size": [2.9, 2.7, 3.75]}],
        "characters": {"tower/wizard": rig},
        "script": shoot(),
    }
    (out / "production.json").write_text(json.dumps(doc, indent=1))
    pos = np.load(out / "pivots.npy")
    np.array([motion(i / 30, pos) for i in range(28 * 30 + 1)], dtype="<f4").tofile(
        out / "motion.bin"
    )


if __name__ == "__main__":
    cook()
