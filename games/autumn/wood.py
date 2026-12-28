"""Place the autumn boreal kit around the peat pool and cook a texture atlas."""

import sys
from functools import lru_cache
from io import BytesIO
from pathlib import Path

from mesh import Batch, grid, norm, np, rng, spin
from moose import bull
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "lowline"))
from foundry import Model
from hunter import walker

out = Path(sys.argv[1])
forest = Batch()
atlas = Image.new("RGBA", (3072, 3072))
mats = {}
U = rng.uniform


def ground(x, z):
    r = np.hypot((x - 0.55) * 0.78, z - 2.42)
    d = np.maximum(0, np.hypot(x * 0.97, (z - 1) * 0.57) - 3.6)
    waves = (
        0.39 * np.sin(x * 0.61 + z * 0.16)
        + 0.41 * np.cos(z * 0.81)
        + 0.12 * np.cos(1.8 * x - z * 0.67)
        + 0.05 * np.sin(4.1 * z + 0.95 * x)
    )
    return (
        0.088
        + 0.012 * np.sin(x * 4 + z * 5)
        + np.minimum(1, d * 0.43) * (waves + 0.55)
        + d * 0.063
        - np.clip((2.31 - r) * 0.48, 0, 0.4)
    )


def pool():
    x, z = np.meshgrid(np.arange(-32, 32, 0.155), np.arange(-28, 42, 0.155))
    p = np.stack([x, ground(x, z), z], 2)
    n = norm(np.cross(*np.gradient(p, axis=(0, 1))))
    forest.add(
        p.reshape(-1, 3), n.reshape(-1, 3), (0.144, 0.105, 0.038), grid(*x.shape), 1
    )
    forest.add(
        np.array([[-3, 0, -0.4], [4, 0, -0.4], [-3, 0, 5.4], [4, 0, 5.4]]),
        (0, 1, 0),
        (0.09, 0.18, 0.15),
        grid(2, 2),
        6,
    )


@lru_cache(None)
def parts(name):
    m = Model(out / "boreal/assets" / f"{name}.glb")
    meshes = []
    for me in m.g["meshes"]:
        for prim in me["primitives"]:
            if "TEXCOORD_0" not in prim["attributes"]:
                continue
            mat = m.g["materials"][prim["material"]]
            isleaf = mat.get("alphaMode") == "MASK"
            key = (name.split("_lod")[0], prim["material"])
            if key not in mats:
                slot = len(mats)
                assert slot < 36
                mats[key] = slot
                tx = mat["pbrMetallicRoughness"]["baseColorTexture"]["index"]
                im = m.g["images"][m.g["textures"][tx]["source"]]
                buf = m.g["bufferViews"][im["bufferView"]]
                start = buf.get("byteOffset", 0)
                img = Image.open(
                    BytesIO(m.bin[start : start + buf["byteLength"]])
                ).convert("RGBA")
                atlas.paste(
                    img.resize((512, 512), Image.Resampling.LANCZOS),
                    (slot % 6 * 512, slot // 6 * 512),
                )
            a = {k: m.read(v) for k, v in prim["attributes"].items()}
            pos = a["POSITION"]
            color = a.get("COLOR_0", np.ones_like(pos))[:, :3]
            flex = a.get("_CUSTOM0", np.zeros((len(pos), 4)))[:, 0]
            meshes.append(
                (
                    pos,
                    a["NORMAL"],
                    color,
                    m.read(prim["indices"]),
                    3 if isleaf else 2,
                    a["TEXCOORD_0"],
                    mats[key],
                    flex,
                )
            )
    return meshes


def plant(name, x, z, size=1, angle=None):
    turn = spin(U(-np.pi, np.pi) if angle is None else angle)
    y = ground(x, z)
    tint = U(0.81, 1.13)
    for p, n, c, f, k, uv, tile, flex in parts(name):
        color = (0.34 + 0.66 * c) * tint
        if k == 3:
            if "birch" in name:
                color *= np.array([1.52, 0.89, 0.48])
            if "bilberry" in name:
                color *= np.array([1.9, 0.735, 0.43])
            if "grass" in name:
                color *= np.array([1.45, 0.93, 0.56])
        forest.add(
            (p * size) @ turn + [x, y - 0.025, z],
            n @ turn,
            color,
            f,
            k,
            uv=uv,
            tile=tile,
            flex=flex,
        )


def copse():
    centers = []
    for x, z, name, size in [
        (-3.28, -3.8, "spruce_01", 0.78),
        (2.97, -4.81, "birch_02", 0.67),
        (-3.26, 2.45, "birch_01", 0.63),
        (3.85, 3.12, "spruce_02", 0.76),
        (-4.7, 6.8, "scots_pine_01", 0.85),
        (4.42, 7.66, "birch_02", 0.58),
        (-2.37, 9.42, "spruce_01", 0.57),
    ]:
        plant(name, x, z, size)
        centers.append((x, z))
    for i in range(1200):
        x, z = U(-23, 23), U(-20, 31)
        dist = np.hypot(x, z - 2)
        if (
            abs(x) < 3.35
            and -10 < z < 9
            or dist > 29
            or min((x - a) ** 2 + (z - b) ** 2 for a, b in centers) < 2.92
        ):
            continue
        if z < -12 and abs(x) < 9:
            continue
        centers.append((x, z))
        sp = rng.choice(
            [
                "birch_01",
                "birch_02",
                "spruce_01",
                "spruce_02",
                "scots_pine_02",
                "spruce_sapling_01",
            ],
            p=[0.24, 0.17, 0.2, 0.20, 0.11, 0.08],
        )
        if dist > 8:
            sp += "_lod2"
        plant(sp, x, z, U(0.37, 0.94))
        if len(centers) >= 211:
            break
    for name, count, lo, hi in [
        ("granite_boulder_01", 32, 0.28, 1.22),
        ("granite_scree_01", 28, 0.35, 0.88),
        ("deadwood_spruce_log", 8, 0.38, 0.8),
        ("deadwood_birch_snag", 5, 0.39, 0.88),
        ("juniper_01_lod2", 23, 0.41, 0.95),
        ("spruce_sapling_01_lod2", 35, 0.41, 1.17),
        ("birch_02_lod2", 27, 0.125, 0.26),
        ("lady_fern", 321, 0.42, 1.26),
        ("wavy_hair_grass", 906, 0.56, 1.32),
        ("feather_moss", 116, 0.55, 1.38),
        ("bilberry", 401, 0.46, 1.27),
        ("lingonberry", 196, 0.41, 1.02),
    ]:
        for _ in range(count):
            x, z = U(-10, 10), U(-10, 16)
            if (
                ground(x, z) < 0.005
                or (count < 60 and abs(x) < 2.9 and -9 < z < 9)
                or abs(x) < 2.45
                and abs(z - 6) < 0.65
            ):
                continue
            plant(name, x, z, U(lo, hi))


def litter():
    # Airborne leaves retain their natural scale in the near-focus orbit.
    for group, total in [(7, 19000), (10, 1100)]:
        x, z = U(-9, 9, total), U(-11, 15, total)
        y = ground(x, z) + 0.019 if group == 7 else U(0.5, 9, total)
        pitch = U(-0.4, 0.4, total) if group == 7 else U(0, 6, total)
        yaw = U(-np.pi, np.pi, total)
        d = np.stack([np.cos(yaw), np.zeros_like(yaw), np.sin(yaw)], 1)
        b = np.stack(
            [np.sin(yaw) * np.cos(pitch), np.sin(pitch), -np.cos(yaw) * np.cos(pitch)],
            1,
        )
        n = np.cross(b, d)
        r = U(0.014, 0.057, total)[:, None]
        center = np.stack([x, y, z], 1)
        p = np.stack(
            [
                center + dx * r * d + dz * r * b + n * r * dy
                for dx, dz, dy in [
                    (-1, 0, 0.3),
                    (-0.44, -0.67, 0.12),
                    (0.35, -0.48, 0.21),
                    (1, 0, 0.35),
                    (0.43, 0.55, 0.24),
                    (-0.44, 0.64, 0.1),
                    (0, 0, 0),
                ]
            ],
            1,
        )
        indices = 7 * np.arange(total)[:, None, None] + np.array(
            [[6, i, (i + 1) % 6] for i in range(6)]
        )
        c = np.stack(
            [U(0.23, 0.84, total), U(0.068, 0.31, total), U(0.009, 0.052, total)], 1
        )
        forest.add(
            p.reshape(-1, 3),
            n.repeat(7, 0),
            c.repeat(7, 0),
            indices,
            group,
            flex=y.repeat(7),
        )
    # Fine tawny sedges around the tarn.
    amount = 43000
    a = U(0, np.pi * 2, amount)
    r = U(2.12, 6.9, amount)
    x, z = 0.55 + 1.26 * np.cos(a) * r, 2.42 + np.sin(a) * r
    y = ground(x, z)
    p = np.stack([x, y - 0.024, z], 1)
    w = U(0.0012, 0.006, (amount, 1))
    u = U(-3.14, 3.14, (amount, 1))
    off = np.hstack([np.cos(u), np.zeros_like(u), np.sin(u)]) * w
    delta = np.hstack([np.sin(u) * 0.4, np.ones_like(u), np.cos(u) * 0.4]) * U(
        0.04, 0.245, (amount, 1)
    )
    pts = np.stack([p - off, p + off, p + delta], 1)
    c = np.array([0.41, 0.26, 0.055]) * U(0.49, 1.16, (amount, 1))
    shade = (c[:, None, :] * np.array([0.34, 0.34, 1.0])[:, None]).reshape(-1, 3)
    forest.add(
        pts.reshape(-1, 3),
        norm(np.cross(off, delta)).repeat(3, 0),
        shade,
        np.arange(amount * 3),
        7,
    )


pool()
bull(forest, [0, 0.086, 6.0])
walker(forest, Path(sys.argv[2]))
copse()
litter()
# Keep the far shore wooded in the reverse view during the orbit.
for j in range(54):
    plant(
        ["spruce_02_lod2", "birch_01_lod2", "scots_pine_02_lod2"][j % 3],
        U(-10, 11),
        U(-24, -13),
        U(0.52, 0.87),
    )
atlas.save(out / "atlas.png")
forest.save(out)
