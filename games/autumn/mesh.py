"""Build indexed batches for the Gamewright cinema passes, in metres."""

import numpy as np
from scipy.spatial.transform import Rotation
from skimage.measure import marching_cubes

rng = np.random.default_rng(455)


def norm(a):
    return a / np.maximum(1e-9, np.linalg.norm(a, axis=-1, keepdims=True))


def spin(a):
    return Rotation.from_euler("y", a).as_matrix().T


def grid(n, m):
    i = np.arange(n * m).reshape(n, m)[:-1, :-1].reshape(-1, 1)
    return (i + np.array([0, 1, m, m, 1, m + 1])).reshape(-1, 3)


class Batch:
    def __init__(self):
        self.parts = []
        self.count = 0

    def add(self, p, n, c, idx, kind=0, bone=0, uv=(0, 0), tile=-1, flex=0, blend=None):
        v = np.zeros((len(p), 17), "<f")
        v[:, :3] = p
        v[:, 3:6] = n
        v[:, 6:8] = uv
        v[:, 8:11] = c
        v[:, 11] = kind
        v[:, 12] = tile
        v[:, 13] = flex
        b = v.view(np.uint8)
        b[:, 60] = bone
        b[:, 64] = 255
        if blend is not None:
            other, f = blend
            b[:, 61] = other
            b[:, 65] = np.rint(np.clip(f, 0, 1) * 255)
            b[:, 64] = 255 - b[:, 65]
        assert np.isfinite(v[:, :15]).all()
        self.parts.append((v, np.asarray(idx, "<u4").reshape(-1, 3) + self.count))
        self.count += len(p)

    def save(self, path):
        with (
            (path / "vertices.bin").open("wb") as v,
            (path / "indices.bin").open("wb") as i,
        ):
            for points, tri in self.parts:
                v.write(points.tobytes())
                i.write(tri.tobytes())
        print(self.count, "vertices", sum(len(x) for _, x in self.parts), "triangles")

    def globe(self, center, scale, dye, kind=0, bone=0, rot=None, ns=24):
        a, b = np.mgrid[
            0 : np.pi : complex(0, ns // 2 + 1), 0 : 2 * np.pi : complex(0, ns + 1)
        ]
        d = np.stack(
            [np.sin(a) * np.cos(b), np.cos(a), np.sin(a) * np.sin(b)], axis=2
        ).reshape(-1, 3)
        r = np.eye(3) if rot is None else rot
        self.add(
            center + d * scale @ r,
            norm(d / scale) @ r,
            dye,
            grid(*a.shape),
            kind,
            bone,
            uv=np.stack([b.ravel(), a.ravel()], 1),
        )

    def tube(self, points, radii, dye, kind=0, bone=0, sides=9):
        p = np.asarray(points)
        d = norm(np.gradient(p, axis=0))
        v = norm(np.cross(d, np.eye(3)[np.argmin(abs(d[0]))]))
        u = np.cross(d, v)
        a = np.linspace(0, np.pi * 2, sides + 1)
        n = (
            v[:, None, :] * np.cos(a)[None, :, None]
            + u[:, None, :] * np.sin(a)[None, :, None]
        )
        xyz = p[:, None, :] + n * np.asarray(radii).reshape(-1, 1, 1)
        self.add(
            xyz.reshape(-1, 3), n.reshape(-1, 3), dye, grid(len(p), len(a)), kind, bone
        )


class Sculpture:
    """Blended ellipsoids with local support and a single continuous surface."""

    def __init__(self, lo, hi, unit):
        self.o = np.array(lo)
        self.scale = unit
        self.f = np.full(
            np.ceil((np.array(hi) - self.o) / unit).astype(int), 1.0, dtype=np.float32
        )

    def lobe(self, p, r, k=0.05, rot=None):
        q = np.eye(3) if rot is None else rot
        extent = (np.array(r) @ abs(q)) * (
            1 + min(0.9, 1.25 * k / min(r))
        ) + 3 * self.scale
        a = np.maximum(0, ((p - extent - self.o) / self.scale).astype(int))
        b = np.minimum(self.f.shape, ((p + extent - self.o) / self.scale).astype(int))
        sl = tuple(slice(i, j) for i, j in zip(a, b))
        old = self.f[sl]
        axes = [
            (np.arange(i, j, dtype=np.float32) * self.scale + self.o[t] - p[t]).reshape(
                [j - i if x == t else 1 for x in range(3)]
            )
            for t, (i, j) in enumerate(zip(a, b))
        ]
        dist = sum(
            (sum(x * float(s) for s, x in zip(row, axes)) / float(size)) ** 2
            for row, size in zip(q, r)
        )
        d = (np.sqrt(dist) - 1) * min(r)
        old[:] = np.minimum(old, d) - np.maximum(k - abs(old - d), 0) ** 2 / (4 * k)

    def limb(self, a, b, w, h=None, k=0.04):
        a, b = np.array(a), np.array(b)
        d = norm(b - a)
        u = norm(np.cross(d, np.eye(3)[np.argmin(abs(d))]))
        self.lobe(
            (a + b) * 0.5,
            [np.linalg.norm(b - a) * 0.5 + w * 0.58, w, h or w],
            k,
            np.array([d, u, np.cross(d, u)]),
        )

    def surface(self):
        p, f, n, _ = marching_cubes(self.f, 0, allow_degenerate=False)
        return p * self.scale + self.o, f, -n
