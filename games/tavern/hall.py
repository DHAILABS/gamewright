"""Procedural interior. Feet meet the plank surface at y=0."""

from cook import (
    V,
    X,
    Y,
    Z,
    np,
    out,
    vs,
    fs,
    put,
    ball,
    box,
    tube,
    ring,
    rod,
    ry,
    cos,
    sin,
    pi,
    tau,
    dt,
    rng,
    shade,
    oak,
    wood,
    iron,
    gold,
    wine,
    flax,
    json,
    capture,
    meshes,
    size,
    cast,
)

meshdata = json.loads((out / "cast.json").read_text())
meshes.update(meshdata)
put(
    np.fromfile(out / "cast.bin", dtype=dt),
    np.fromfile(out / "cast-ids.bin", dtype="<u4").reshape(-1, 3),
)


def plank(p, size, color=oak):
    box(
        p,
        size,
        shade(color, rng.uniform(0.66, 1.22)),
        1,
        bevel=0.006 if 0.1 < p[1] < 1.1 else 0,
    )


def tankard(p):
    p = V(p)
    rod(p, p + Y * 0.18, 0.074, oak, 1, N=12)
    for h in [0.018, 0.161]:
        ring(p + Y * h, 0.071, 0.008, gold, 2, axis=Y, N=12, segs=4)
    ring(p + X * 0.081 + Y * 0.1, 0.042, 0.011, gold, 2, N=10, segs=5)
    ball(p + Y * 0.177, [0.069, 0.008, 0.069], flax, 3, N=9)


def bottle(p):
    c = rng.choice([(0.023, 0.122, 0.065), (0.17, 0.067, 0.028), (0.026, 0.079, 0.11)])
    h = rng.uniform(0.21, 0.32)
    tube(
        [p + Y * h * t for t in [0, 0.6, 0.73, 1, 1.01]],
        [0.052, 0.054, 0.024, 0.021, 0.025],
        c,
        5,
        N=9,
    )
    rod(p + Y * h, p + Y * (h + 0.016), 0.02, flax, 1, N=6)
    if rng.random() < 0.53:
        rod(p + Y * 0.045, p + Y * 0.115, 0.056, flax, 3, N=9)


def candle(p):
    p = V(p)
    rod(p, p + Y * 0.041, 0.103, gold, 2, N=10)
    rod(p + Y * 0.04, p + Y * 0.21, 0.041, flax, 3, N=9)
    ball(p + Y * 0.237, [0.022, 0.057, 0.023], [4.0, 1.48, 0.14], 7, N=7)


def hall():
    for i in range(64):
        z = -6 + 0.2 * i
        for x in [-4, 4]:
            plank([x, -0.066, z], [7.994, 0.128, 0.197], shade(oak, 0.74))
    for s in [-1, 1]:
        for j in range(11):
            for k in range(21):
                x = (k - 10) * 0.753 + (j % 2) * 0.32
                if s == 1 and abs(x) < 0.88 and j < 6:
                    continue
                box(
                    [x, 0.21 + 0.42 * j, s * 6],
                    [0.744, 0.41, 0.34],
                    shade((0.24, 0.202, 0.171), rng.uniform(0.61, 1.19)),
                    0,
                )
        for j in range(22):
            plank([s * 7.65, 0.102 + j * 0.204, 0], [0.22, 0.196, 12.2])
        for z in [-5.5, -2.5, 0.5, 3.5, 5.55]:
            plank([s * 6.9, 2.2, z], [0.32, 4.45, 0.31], wood)
            plank([s * 3.5, 4.22, z], [7.4, 0.36, 0.36], wood)
            rod([s * 6.88, 2.62, z], [s * 5.07, 4.23, z], 0.136, wood, 1, N=6)
            for y in [0.16, 2.58, 3.87]:
                box([s * 6.9, y, z], [0.38, 0.093, 0.356], iron, 2)
        for z in [-3.8, -0.82, 2.23, 4.59]:
            box([s * 7.505, 2.03, z], [0.09, 2, 1.68], (0.21, 0.46, 0.81), 8)
            for k in range(5):
                box([s * 7.414, 2.03, z + (k - 2) * 0.43], [0.12, 2.2, 0.055], wood, 1)
            for j in range(4):
                box([s * 7.41, 1.06 + j * 0.64, z], [0.14, 0.065, 1.87], wood, 1)
        for x in [4.3, 6.15]:
            for z in [-2.1, 1.25, 4.2]:
                centre = V([s * x, 0.812, z])
                for j in [-1, 0, 1]:
                    plank(centre + X * j * 0.366, [0.36, 0.106, 1.83])
                for a in [-1, 1]:
                    for b in [-1, 1]:
                        plank(
                            centre + X * a * 0.412 + Z * b * 0.77 - Y * 0.435,
                            [0.098, 0.802, 0.098],
                            wood,
                        )
                candle(centre + Y * 0.053)
                bottle(centre + Y * 0.054 + Z * 0.38)
                tankard(centre + Y * 0.054 - Z * 0.515)
                ball(
                    centre + Y * 0.103 - X * 0.23,
                    [0.155, 0.053, 0.125],
                    (0.52, 0.24, 0.09),
                    3,
                    N=10,
                )
    box([0, 4.55, 0], [16, 0.23, 13], wood, 1)
    for k in range(4):
        plank([0, 0.962, -1.82 + 0.189 * k], [6.4, 0.11, 0.18])
    for i in range(25):
        plank([0.255 * (i - 12), 0.46, -1.21], [0.247, 0.911, 0.15], wood)
    for y in [0.1, 0.855]:
        plank([0, y, -1.12], [6.54, 0.11, 0.094])
    for x in [-2.8, -1.5, 1.5, 2.8]:
        candle([x, 1.017, -1.45])
        tankard([x + 0.21, 1.017, -1.53])
    # Back wall, kegs and hanging copper lights.
    for y in [0.72, 1.19, 1.69, 2.18, 2.69]:
        plank([0, y, -5.49], [10.3, 0.072, 0.42])
        for i in range(45):
            if rng.random() < 0.66:
                bottle(V([(i - 22) * 0.222, y + 0.036, -5.4]))
    for x in [-5, -3, -1, 1, 3, 5]:
        plank([x, 1.61, -5.22], [0.12, 3.1, 0.11], wood)
        rod([x, 4.4, -1.48], [x, 2.81, -1.48], 0.015, iron, 2, N=6)
        for a in [0, pi / 2]:
            ring([x, 2.49, -1.48], 0.32, 0.021, gold, 2, axis=X if a else Z, N=22)
        ball([x, 2.49, -1.48], [0.152, 0.22, 0.153], [2.75, 0.86, 0.18], 7, N=11)
        for y in [2.3, 2.65]:
            ring([x, y, -1.48], 0.214, 0.029, gold, 2, axis=Y, N=18)
    for s in [-1, 1]:
        for x in [4.29, 5.42, 6.57]:
            v = V([s * x, 0, -4.6])
            tube([v + Y * t for t in [0, 0.6, 1.14]], [0.42, 0.51, 0.42], oak, 1, N=20)
            for y in [0.09, 0.34, 0.87, 1.065]:
                ring(
                    v + Y * y,
                    0.425 + min(y, 1.14 - y) * 0.154,
                    0.026,
                    iron,
                    2,
                    axis=Y,
                    N=20,
                )
            rod(v + Y * 1.14, v + Y * 1.16, 0.42, wood, 1, N=16)
        # Pennants with an embroidered chevron.
        for x in [1.7, 3.94, 6.55]:
            box([x * s, 2.87, -4.92], [1.11, 2.11, 0.045], wine, 3)
            for sign in [-1, 1]:
                rod(
                    [x * s, 2.35, -4.863],
                    [x * s + 0.47 * sign, 2.86, -4.863],
                    0.032,
                    gold,
                    2,
                    N=6,
                )
            ring([x * s, 3, -4.86], 0.29, 0.042, gold, 2, N=20)
    # Exterior landing and a blue night beyond the doorway.
    box([0, -0.12, 7.75], [7, 0.23, 4.63], (0.11, 0.093, 0.09), 0)
    for x in [-1.1, 1.1]:
        plank([x, 1.39, 5.68], [0.31, 2.84, 0.31], wood)
    plank([0, 2.71, 5.66], [2.6, 0.24, 0.29], wood)


def chair():
    for x in [-0.203, 0.203]:
        for z in [-0.198, 0.198]:
            plank([x, 0.242, z], [0.059, 0.48, 0.059])
        plank([x, 0.705, -0.2], [0.052, 0.507, 0.052])
    plank([0, 0.46, 0], [0.504, 0.081, 0.504])
    plank([0, 0.89, -0.195], [0.524, 0.16, 0.075])


def door():
    for x in range(8):
        plank([0.121 + 0.236 * x, 1.25, 0], [0.231, 2.5, 0.122], wood)
    for y in [0.33, 2.12]:
        box([0.943, y, -0.07], [1.85, 0.1, 0.04], iron, 2)
    ball([1.7, 1.15, -0.091], 0.067, gold, 2)


def lute():
    ball([0, 0, 0], [0.18, 0.234, 0.113], oak, 1, N=16)
    ball([0, 0, 0.103], [0.053, 0.052, 0.013], iron, 1, N=10)
    rod([0, 0, 0], [0.403, 0.435, 0], 0.048, wood, 1, N=8)
    for x in range(5):
        s = 0.014 * (x - 2)
        rod([s, -0.109, 0.12], [0.403 + s, 0.435, 0.044], 0.002, gold, 2, N=5)
        ball([0.34 + 0.024 * x, 0.354 + 0.027 * x, 0.044], 0.013, gold, 2, N=5)


capture("room", hall)
capture("cup", lambda: tankard([0, 0, 0]))
capture("chair", chair)
capture("door", door)
capture("lute", lute)
np.concatenate(vs).tofile(out / "vertices.bin")
np.concatenate(fs).astype("<u4").tofile(out / "indices.bin")
names = [item[0] for item in cast]
prefabs = {k: [dict(id="mesh", component=dict(mesh=k))] for k in meshes}
instances = [dict(id=k, prefab=k) for k in ["room", "cup", "chair", "door", "lute"]]
for i in range(32):
    instances.append(dict(id="guest" + str(i), prefab=names[i % len(names)]))
for j, x in enumerate([-4.66, -1.8, 1.8, 4.66]):
    for i, z in enumerate([-2.2, 2.1]):
        prefabs["room"].append(
            dict(
                id=f"lamp{j}{i}",
                local=dict(position=[x, 2.39, z]),
                component=dict(light=dict(range=5, color=[4.9, 2.1, 0.86])),
            )
        )
for i, s in enumerate([-1, 1]):
    prefabs["room"].append(
        dict(
            id=f"moon{i}",
            local=dict(position=[6.87 * s, 2.25, 1]),
            component=dict(light=dict(range=7, color=[1.25, 2.4, 5.5])),
        )
    )
slots = ["stone", "oak", "metal", "twill", "skin", "eye", "hair", "flame", "moon"]
graphs = {}
mats = {}
for slot, model, rough in zip(
    slots,
    [
        "standard",
        "standard",
        "standard",
        "cloth",
        "skin",
        "eye",
        "hair",
        "standard",
        "standard",
    ],
    [0.83, 0.6, 0.29, 0.74, 0.56, 0.17, 0.53, 0.7, 0.7],
):
    graphs[slot] = dict(
        nodes={
            "s": dict(
                op="gltf_pbr",
                type="surfaceshader",
                roughness=rough,
                metallic=0.8 if slot == "metal" else 0,
                base_color=[1, 1, 1],
            )
        }
    )
    mats[slot] = dict(model=model, base=dict(graph=slot))
(out / "surfaces.json").write_text(
    json.dumps(dict(graphs=graphs, materials=mats, slots=slots, particles=320))
)
take = dict(
    ticks=3600000, camera=[[0, dict(eye=[0, 1.7, 5.3], target=[0, 1.41, -2], fov=64)]]
)
doc = dict(
    materials="surfaces.json",
    scene=dict(version=1, prefabs=prefabs, instances=instances),
    atlas=dict(meshes=meshes),
    script=dict(start="hall", hz=60, takes=dict(hall=take)),
)
(out / "production.json").write_text(json.dumps(doc))
print(len(meshes), "meshes", size() // 3, "triangles across all levels")
