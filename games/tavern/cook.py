"""The Copper Hart. Meshwright skin, expression targets, clothing, two LODs and set."""

import sys, json
from pathlib import Path

sys.path.extend(
    str(Path(__file__).resolve().parents[1] / n) for n in ("lowline", "lowline2")
)
from foundry import Model, export, mw
from parts import (
    V,
    X,
    Y,
    Z,
    np,
    out,
    rng,
    dt,
    vs,
    fs,
    put,
    ball,
    box,
    tube,
    ring,
    rod,
    grid,
    unit,
    ry,
    sin,
    cos,
    pi,
    tau,
)
from scipy.spatial import cKDTree
import fast_simplification as simplify

gold = (0.67, 0.32, 0.08)
oak = (0.25, 0.095, 0.036)
wood = (0.105, 0.04, 0.017)
iron = (0.081, 0.075, 0.069)
wine = (0.33, 0.026, 0.018)
flax = (0.64, 0.47, 0.29)


def shade(c, f):
    return V(c) * f


def size():
    return sum(a.size for a in fs)


meshes = {}


def capture(key, make, center=[0, 0, 0], radius=-1, lod=False):
    start = size()
    offset = len(vs)
    make()
    m = meshes[key] = dict(
        center=center, radius=radius, levels=[dict(start=start, end=size())]
    )
    if not lod:
        return
    data = np.concatenate(vs[offset:])
    first = sum(len(a) for a in vs[:offset])
    faces = np.concatenate(fs[-(len(vs) - offset) :]).astype(np.int32) - first
    for n in [3300, 960]:
        p, f = simplify.simplify(data["v"][:, :3].copy(), faces, target_count=n)
        idx = cKDTree(data["v"][:, :3]).query(p)[1]
        a = data[idx].copy()
        a["v"][:, :3] = p
        start = size()
        put(a, f)
        m["levels"].append(dict(start=start, end=size()))


def delta(m, access):
    spec = m.g["accessors"][access]
    if "sparse" not in spec:
        return m.read(access)
    s = spec["sparse"]

    def raw(v, dtype, n=1):
        view = m.g["bufferViews"][v["bufferView"]]
        return np.frombuffer(
            m.bin,
            dtype=dtype,
            count=n * s["count"],
            offset=view.get("byteOffset", 0) + v.get("byteOffset", 0),
        )

    ids = raw(
        s["indices"],
        {5121: "u1", 5123: "<u2", 5125: "<u4"}[s["indices"]["componentType"]],
    )
    out = np.zeros((spec["count"], 3), dtype=np.float32)
    out[ids] = raw(s["values"], "<f4", 3).reshape(-1, 3)
    return out


def person(key, sex, ht, age, weight, hunch, coat, hair, tone):
    p = mw.person(
        sex,
        anatomy=False,
        detail="medium",
        height=ht,
        age=age,
        weight=weight,
        hunch=hunch,
        expressions="standard",
        name=key,
    )
    dest = out / key
    export(mw.asset(key, p, style="neutral"), dest)
    model = Model(dest.with_suffix(".glb"))
    joints = model.g["skins"][0]["joints"]
    names = [model.g["nodes"][i]["name"] for i in joints]
    assert len(names) == 56 and names[33] == "RightHand"
    rest = mw._core._pose_world(p.rig, mw.pose())
    pos = V([rest[n][0] for n in names])
    parents = {
        c: i for i, n in enumerate(model.g["nodes"]) for c in n.get("children", [])
    }
    tree = [joints.index(parents[j]) if parents.get(j) in joints else 0 for j in joints]
    face = model.g["meshes"][0]
    names_m = face["extras"]["targetNames"]
    moves = np.stack(
        [delta(model, t["POSITION"]) for t in face["primitives"][0]["targets"]]
    )
    marked = np.max(abs(moves), axis=(0, 2)) > 0.00001
    assert marked.sum() <= 4092
    moves[:, marked].astype("<f4").tofile(out / (key + ".face"))
    h = ht / 1.8
    print(key, "height", ht, "facial deltas", marked.sum(), flush=True)
    eye = (pos[53] + pos[54]) / 2
    waist = pos[1, 1] + 0.068 * h
    shoulder = pos[8, 1]
    neck = pos[5, 1]
    leather = shade(wood, 0.9)

    def create():
        for i, (_, attrs, ids) in enumerate(model.parts()):
            if i > 6:
                continue
            orig = attrs["POSITION"]
            a = np.zeros(len(orig), dtype=dt)
            v = a["v"]
            v[:, :3] = orig
            v[:, 3:6] = attrs["NORMAL"]
            v[:, 6:8] = attrs["TEXCOORD_0"]
            v[:, 8:11] = attrs.get("COLOR_0", attrs["pigment"])[..., :3]
            v[:, 11] = 5 if i else 4
            a["b"] = attrs["JOINTS_0"]
            w = np.rint(attrs["WEIGHTS_0"] * 255).astype(int)
            w[np.arange(len(w)), w.argmax(1)] += 255 - w.sum(1)
            a["w"] = w
            if not i:
                v[marked, 14] = np.arange(1, 1 + marked.sum())
                v[:, 8:11] *= tone
                b = a["b"][np.arange(len(a)), w.argmax(1)]
                x, y, z = orig.T
                # Cold cheek colour, eye sockets, nose and a soft beard shadow.
                rel = (orig - eye) / h

                def wash(center, radius, color):
                    d = rel.copy()
                    d[:, 0] = abs(d[:, 0])
                    f = np.exp(-np.sum(((d - V(center)) / V(radius)) ** 2, axis=1))
                    v[:, 8:11] *= 1 + (V(color) - 1) * f[:, None]

                wash([0.039, -0.033, 0.002], [0.028, 0.023, 0.044], [1.06, 0.66, 0.68])
                wash([0, -0.038, 0.027], [0.018, 0.016, 0.035], [1.02, 0.66, 0.68])
                wash([0.034, 0.006, 0.009], [0.027, 0.018, 0.023], [0.54, 0.46, 0.42])
                if sex == "male":
                    wash(
                        [0.037, -0.091, -0.002],
                        [0.051, 0.034, 0.041],
                        [0.47, 0.5, 0.54],
                    )
                hands = ((b >= 10) & (b <= 25)) | ((b >= 33) & (b <= 48))
                sleeves = np.isin(b, [7, 8, 9, 30, 31, 32])
                dressed = (y < neck - 0.012 * h) & ~hands
                tunic = dressed & ((y > waist - 0.16 * h) | sleeves)
                boots = dressed & (y < h * 0.39)
                belt = tunic & (abs(y - waist) < 0.038 * h) & ~sleeves
                v[dressed, 8:11] = (0.056, 0.052, 0.051)
                v[tunic, 8:11] = coat
                v[boots | belt, 8:11] = leather
                v[dressed, 11] = 3
                # The garment shell follows the source's four bone weights.
                extra = (0.012 + 0.009 * np.cos(36 * x + 6 * y) ** 2) * h
                v[dressed, :3] += v[dressed, 3:6] * extra[dressed, None]
                # Gather the tunic skirt below the belt.
                v[tunic, 2] += (
                    np.maximum(0.0, waist - y[tunic]) * 0.14 * np.sign(z[tunic])
                )
            put(a, ids)
        for i in [8, 31]:
            ball(
                pos[i] + Y * 0.008 * h,
                V([0.107, 0.07, 0.109]) * h,
                shade(coat, 0.75),
                3,
                i,
                14,
            )
            for s in [-1, 1]:
                ball(pos[i] + V([0, 0.036, s * 0.11]) * h, 0.012 * h, gold, 2, i, 6)
        # Wrap collar, clasp and belt around fitted body.
        for j in range(3):
            q = np.linspace(0, tau, 30)[:, None]
            center = pos[5] + Y * h * (-0.053 + j * 0.016)
            tube(
                center
                + np.cos(q) * X * (0.115 - j * 0.006) * h
                + np.sin(q) * Z * 0.106 * h,
                0.022 * h,
                flax,
                3,
                5,
            )
        ball(center + Z * 0.104 * h, 0.023 * h, gold, 2, 5, 10)
        ball(
            pos[1] + Y * h * 0.063 + Z * 0.116 * h,
            V([0.068, 0.039, 0.024]) * h,
            gold,
            2,
            1,
            10,
        )
        # Cap and combed locks. The rear plait and purse follow live constraints.
        top = eye + Y * h * 0.105 - Z * h * 0.087
        ball(top, [0.114 * h, 0.071 * h, 0.124 * h], hair, 6, 6, 22)
        cap = key in ("hakon", "liv", "birk")
        if cap:
            ball(
                top + Y * h * 0.035,
                [0.124 * h, 0.066 * h, 0.146 * h],
                shade(coat, 0.64),
                3,
                6,
                22,
            )
            ball(
                top + V([-0.029, 0.063, -0.023]) * h,
                [0.112 * h, 0.064 * h, 0.126 * h],
                shade(coat, 0.55),
                3,
                6,
                22,
            )
        a = np.linspace(0, tau, 36)[:, None]
        if cap:
            tube(
                top
                + Y * h * 0.014
                + h * (np.cos(a) * X * 0.121 + np.sin(a) * Z * 0.139),
                h * 0.009,
                gold,
                2,
                6,
            )
            for i in range(16):
                u = i * tau / 16
                ball(
                    top + h * V([0.122 * cos(u), 0.03, 0.144 * sin(u)]),
                    0.005 * h,
                    gold,
                    2,
                    6,
                    5,
                )
        for a in np.linspace(1.03, 2 * pi - 1.03, 44):
            side = V([sin(a) * 0.112, 0.014, cos(a) * 0.118])
            end = side * 1.08 - Y * rng.uniform(0.11, 0.21)
            tube(
                [top + h * side, top + h * (side + end) * 0.55, top + end * h],
                [0.014 * h, 0.016 * h, 0.001],
                shade(hair, rng.uniform(0.62, 1.32)),
                6,
                6,
                6,
            )
        for j in [53, 54]:
            s = np.sign(pos[j, 0])
            brow = pos[j] + h * V([0, 0.019, 0.021])
            tube(
                [
                    brow + h * V([s * i * 0.011, -i * i * 0.0016, -i * 0.004])
                    for i in [-2, -1, 0, 1, 2]
                ],
                [0.002, 0.005, 0.005, 0.004, 0.001],
                shade(hair, 0.57),
                6,
                6,
                6,
            )
        if sex == "male" and key != "birk":
            for s in [-1, 1]:
                for j in range(10):
                    pt = eye + V([0.004 * s, -0.055 - 0.00065 * j, 0.029]) * h
                    tube(
                        [
                            pt,
                            pt + V([0.029 * s, -0.009, 0.003]) * h,
                            pt + V([0.049 * s, -0.031, -0.011]) * h,
                        ],
                        [0.003 * h, 0.006 * h, 0.001],
                        shade(hair, rng.uniform(0.52, 1.09)),
                        6,
                        6,
                        5,
                    )
            for x in np.linspace(-0.054, 0.054, 26):
                a = eye + V([x, -0.084 + 5.7 * x * x, 0.01 - 10 * x * x]) * h
                tube(
                    [
                        a,
                        a + Y * (-0.042 * h) + Z * 0.014 * h,
                        a
                        - Y
                        * h
                        * ((0.155 if key == "ivar" else 0.054) + (0.054 - abs(x)) * 1.3)
                        + Z * 0.004 * h,
                    ],
                    [0.009, 0.013, 0.001],
                    shade(hair, rng.uniform(0.54, 1.35)),
                    6,
                    55,
                    6,
                )
        for i in range(4):
            y = shoulder - h * (0.069 + 0.063 * i)
            mid = pos[4].copy()
            mid[1] = y
            mid[2] += h * (0.158 + 0.004 * i)
            for sign in [-1, 1]:
                p0 = mid + X * 0.039 * sign * h
                p1 = mid - X * 0.039 * sign * h - Y * 0.046 * h
                rod(p0, p1, 0.004 * h, flax, 3, 4, 5)
                ball(p0, 0.008 * h, gold, 2, 4, 5)
        # Cape grid, 25 articulated points, four plait joints, belt pouch.
        back = pos[4] + V([0, 0.058, -0.15]) * h
        cape = V(
            [
                [
                    back
                    + h
                    * V(
                        [
                            (i - 2) * (0.117 + 0.011 * j),
                            -0.18 * j,
                            -0.045 * j + 0.009 * cos(i * pi),
                        ]
                    )
                    for i in range(5)
                ]
                for j in range(5)
            ]
        )
        # Subdivide the render mesh independently of the 25 cloth particles.
        # Every point follows its four surrounding links, including the hem.
        y, x = np.mgrid[0:1:13j, 0:1:21j]
        cy, cx = np.minimum((4 * y).astype(int), 3), np.minimum((4 * x).astype(int), 3)
        v, u = 4 * y - cy, 4 * x - cx
        ids = (5 * cy + cx)[..., None] + V([0, 1, 5, 6])
        weights = np.stack(
            [(1 - u) * (1 - v), u * (1 - v), (1 - u) * v, u * v], axis=-1
        )
        cloth = (cape.reshape(25, 3)[ids] * weights[..., None]).sum(axis=2)
        pleat = np.cos(tau * 5 * x + 0.8 * np.sin(3 * y + tau * x))
        cloth[:, :, 2] -= h * (0.013 + 0.014 * y) * pleat
        cloth[:, :, 1] += h * y**4 * (0.052 * (2 * x - 1) ** 2 + 0.012 * pleat)
        pigment = shade(coat, 0.48) * (1 + 0.23 * pleat[..., None])
        trim = (y == 1) | (x == 0) | (x == 1)
        pigment[trim] = shade(oak, 1.23)
        grid(cloth, cloth * 0 - Z, pigment.reshape(-1, 3), 3, 56)
        cloth_data = vs[-1]
        cloth_data["b"][:] = 56 + ids.reshape(-1, 4)
        w = np.rint(weights.reshape(-1, 4) * 255).astype(int)
        w[np.arange(len(w)), w.argmax(1)] += 255 - w.sum(1)
        cloth_data["w"][:] = w
        cloth_data["v"][:, 13] = 42.0
        for i in range(4):
            ball(
                top - h * V([0, 0.095 + 0.071 * i, 0.123]),
                V([0.028, 0.055, 0.032]) * h,
                hair,
                6,
                81 + i,
                8,
            )
        bag = pos[1] + V([0.191, -0.015, 0.068]) * h
        ball(bag, h * V([0.071, 0.101, 0.064]), shade(oak, 0.7), 1, 85, 10)
        ball(bag + h * Z * 0.062, h * 0.014, gold, 2, 85, 6)
        extras.extend(
            [
                *cape.reshape(-1, 3),
                *[top - h * V([0, 0.095 + 0.071 * i, 0.123]) for i in range(4)],
                bag,
            ]
        )

    extras = []
    capture(key, create, [0, ht * 0.5, 0], ht * 0.63, True)
    return dict(
        pivots=np.concatenate([pos, extras]).tolist(),
        parents=tree,
        targets=names_m,
        count=int(marked.sum()),
        height=ht,
    )


cast = [
    (
        "hakon",
        "male",
        1.83,
        52,
        0.72,
        0.12,
        (0.24, 0.052, 0.027),
        (0.084, 0.042, 0.019),
        0.88,
    ),
    (
        "liv",
        "female",
        1.51,
        34,
        0.37,
        0.03,
        (0.037, 0.145, 0.105),
        (0.28, 0.097, 0.026),
        1.05,
    ),
    (
        "ivar",
        "male",
        2.44,
        78,
        -0.23,
        1.04,
        (0.067, 0.11, 0.22),
        (0.47, 0.39, 0.31),
        0.94,
    ),
    (
        "signe",
        "female",
        1.77,
        48,
        0.63,
        0.05,
        (0.25, 0.09, 0.12),
        (0.042, 0.028, 0.025),
        0.57,
    ),
    (
        "birk",
        "male",
        1.74,
        35,
        0.41,
        0.02,
        (0.24, 0.132, 0.031),
        (0.36, 0.21, 0.068),
        0.63,
    ),
    (
        "runa",
        "female",
        1.68,
        25,
        0.36,
        0.02,
        (0.048, 0.113, 0.182),
        (0.124, 0.048, 0.023),
        0.96,
    ),
]


def cook():
    rigs = {item[0]: person(*item) for item in cast}
    (out / "rigs.json").write_text(json.dumps(rigs))
    np.concatenate(vs).tofile(out / "cast.bin")
    np.concatenate(fs).astype("<u4").tofile(out / "cast-ids.bin")
    (out / "cast.json").write_text(json.dumps(meshes))


if __name__ == "__main__":
    cook()
