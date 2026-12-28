"""Shop construction tools. Positions in metres, +Y up, +Z along the approach."""

import json
import sys
from math import cos, pi, sin, tau
from pathlib import Path
from random import Random

import numpy as np
from PIL import Image, ImageDraw, ImageFont

out = Path(sys.argv[1] if len(sys.argv) > 1 else "captures/lowline2")
source = Path(sys.argv[2] if len(sys.argv) > 2 else "captures/lowline")
out.mkdir(parents=True, exist_ok=True)
library = json.loads(
    (
        Path(__file__).resolve().parents[2] / "examples/materialx/surfaces.json"
    ).read_text()
)
rng = Random(724)
R = rng.uniform
V = np.array
X, Y, Z = np.eye(3)
ink = (0.012, 0.016, 0.021)
coal = (0.038, 0.045, 0.049)
iron = (0.14, 0.17, 0.19)
tin = (0.42, 0.48, 0.53)
brass = (0.64, 0.29, 0.078)
wine = (0.23, 0.019, 0.006)
ivory = (0.73, 0.70, 0.58)
orange = (8.0, 1.37, 0.16)
frost = (0.39, 0.61, 0.74)
arc = (1.32, 5.7, 8.8)
red = (6.8, 0.18, 0.035)
white = (5.1, 6.2, 6.4)
dt = np.dtype([("v", "<f4", 15), ("b", "u1", 4), ("w", "u1", 4)])
vs = []
fs = []
total = 0


def put(data, ids):
    global total
    vs.append(data)
    fs.append(np.asarray(ids, dtype="<u4").reshape(-1, 3) + total)
    total += len(data)


def mesh(p, n, ids, c, k, j, uv=None):
    p = np.asarray(p).reshape(-1, 3)
    a = np.zeros(len(p), dtype=dt)
    v = a["v"]
    v[:, :3] = p
    v[:, 3:6] = np.asarray(n).reshape(-1, 3)
    if uv is not None:
        v[:, 6:8] = np.asarray(uv).reshape(-1, 2)
    v[:, 8:11] = c
    v[:, 11] = k
    a["b"][:, 0] = j
    a["w"][:, 0] = 255
    put(a, ids)


def unit(a):
    return a / np.maximum(1e-10, np.linalg.norm(a, axis=-1, keepdims=True))


def grid(p, n, c, k, j):
    h, w, _ = p.shape
    q = np.arange(w * h).reshape(h, w)[:-1, :-1].reshape(-1, 1)
    uv = np.stack(np.meshgrid(np.linspace(0, 1, w), np.linspace(0, 1, h)), axis=-1)
    mesh(p, n, q + V([0, 1, w, 1, w + 1, w]), c, k, j, uv)


def ball(p, r, c=iron, k=1, j=0, N=14):
    b, a = np.meshgrid(
        np.linspace(-pi / 2, pi / 2, N // 2 + 1),
        np.linspace(0, tau, N + 1),
        indexing="ij",
    )
    u = np.stack([np.cos(a) * np.cos(b), np.sin(b), np.sin(a) * np.cos(b)], axis=-1)
    grid(u * r + p, unit(u / r), c, k, j)


def tube(q, r, c=iron, k=1, j=0, N=9):
    q = np.array(q, dtype=float)
    d = unit(np.gradient(q, axis=0))
    a = np.linspace(0, tau, N + 1)[None, :, None]
    # A fixed construction axis must not run parallel to any segment.
    u = unit(np.cross(d, np.eye(3)[abs(d).max(axis=0).argmin()]))
    v = np.cross(d, u)
    n = u[:, None, :] * np.cos(a) + v[:, None, :] * np.sin(a)
    grid(q[:, None, :] + np.asarray(r).reshape(-1, 1, 1) * n, n, c, k, j)


def ring(p, r, w, c=iron, k=1, j=0, axis=Z, N=42, span=(0, tau), segs=7):
    a = np.linspace(*span, N + 1)[:, None]
    u, v = (X, Y) if axis[2] else ((X, Z) if axis[1] else (Z, Y))
    tube(p + r * (np.cos(a) * u + np.sin(a) * v), w, c, k, j, segs)


def cable(pts, r, c=ink, k=0, j=0, N=16):
    a, b, d, e = map(V, pts)
    t = np.linspace(0, 1, N)[:, None]
    tube(
        a * (1 - t) ** 3
        + 3 * b * t * (1 - t) ** 2
        + 3 * d * t * t * (1 - t)
        + e * t**3,
        r,
        c,
        k,
        j,
        7,
    )


def rod(a, b, r, c=iron, k=1, j=0, N=14):
    a, b = V(a), V(b)
    tube([a, a, b, b], [0.00001, r, r, 0.00001], c, k, j, N)


def ram(a, b, r, j=0, c=iron):
    a, b = V(a), V(b)
    e = b - a
    for start, h, w, col, m in [
        (0, 1, 0.65, tin, 2),
        (0.08, 0.52, 1, c, 1),
        (0.03, 0.13, 1.15, coal, 0),
        (0.49, 0.55, 1.17, brass, 2),
        (0.58, 0.62, 0.77, ink, 0),
        (0.86, 0.94, 0.92, coal, 1),
        (0.94, 1, 1, brass, 2),
    ]:
        rod(a + start * e, a + h * e, r * w, col, m, j, 10)
    for t in [0, 1]:
        ball(a + t * e, r * 1.1, iron, 2, j, 10)


def rz(a):
    return V([[cos(a), -sin(a), 0], [sin(a), cos(a), 0], [0, 0, 1]])


def ry(a):
    return V([[cos(a), 0, sin(a)], [0, 1, 0], [-sin(a), 0, cos(a)]])


def box(p, size, c=iron, k=1, j=0, bevel=0, rot=None):
    half = V(size) * 0.5
    radius = min(min(half) * 0.94, bevel)
    points = []
    norms = []
    ids = []
    for dim in range(3):
        u, v = (dim + 1) % 3, (dim + 2) % 3
        uv = [
            V([-h, h]) if radius == 0 else V([-h, -h + radius, h - radius, h])
            for h in half[[u, v]]
        ]
        m = len(uv[0])
        for s in [-1, 1]:
            x = np.zeros((m, m, 3))
            x[:, :, u], x[:, :, v] = np.meshgrid(*uv)
            x[:, :, dim] = s * half[dim]
            a = np.clip(x, radius - half, half - radius)
            if radius == 0:
                n = np.zeros_like(x)
                n[:, :, dim] = s
            else:
                n = unit(x - a)
            q = (
                np.arange(m * m).reshape(m, m)[:-1, :-1].reshape(-1, 1)
                + len(points) * m * m
            )
            points.append(a + radius * n)
            norms.append(n)
            ids.append(q + V([0, 1, m, m, 1, m + 1]))
    pos = np.array(points).reshape(-1, 3)
    normal = np.array(norms).reshape(-1, 3)
    if rot is not None:
        pos = pos @ rot.T
        normal = normal @ rot.T
    mesh(pos + p, normal, ids, c, k, j)


def plate(p, w, h, row, j=0, angle=0):
    corners = V([[-1, 1, 0], [1, 1, 0], [1, -1, 0], [-1, -1, 0]])
    uv = V([[0, 0], [1, 0], [1, 1], [0, 1]]) * [1.0, 0.124] + [0.0, row / 8 + 0.0005]
    mesh(
        p + corners * [w / 2, h / 2, 0] @ ry(angle).T,
        ry(angle) @ (-Z),
        [0, 1, 2, 0, 2, 3],
        (1, 1, 1),
        6,
        j,
        uv,
    )


def materials():
    g = {}

    def pbr(rough, metal=0, **kw):
        return {
            "nodes": {
                "s": {
                    "op": "gltf_pbr",
                    "type": "surfaceshader",
                    "base_color": [1.0, 1.0, 1.0],
                    "metallic": metal,
                    "roughness": rough,
                    **kw,
                }
            }
        }

    g.update(
        flat=pbr(0.75),
        iron=pbr(0.39, 0.77),
        bright=pbr(0.175, 0.94),
        porcelain=pbr(0.34, 0.13),
        clay=pbr(0.31, 0.02),
        shell=pbr(0.22, 0.4),
        varnish=pbr(0.18, 0, ior=1.51),
        dry=pbr(0.6, 0.34),
        rust=library["graphs"]["rust"],
    )
    g["print"] = {
        "nodes": {
            "typeface": {
                "op": "image",
                "type": "color3",
                "file": "type.png",
                "uaddressmode": "clamp",
                "vaddressmode": "clamp",
            },
            "s": {
                "op": "gltf_pbr",
                "type": "surfaceshader",
                "emissive": "@typeface",
                "emissive_strength": 2.1,
                "base_color": [0.004, 0.007, 0.008],
            },
        }
    }
    g["tickets"] = {
        "nodes": {
            "card": {
                "op": "image",
                "type": "color3",
                "file": "cards.png",
                "uaddressmode": "clamp",
                "vaddressmode": "clamp",
            }
        }
    }
    g["mottle"] = {
        "nodes": {"patina": {"op": "image", "type": "float", "file": "wear.png"}}
    }

    def mat(graph="flat", model="standard", **opt):
        return {"base": {"graph": graph}, "model": model, **opt}

    lib = library["materials"]
    mats = {
        "black": mat(),
        "steel": mat("iron"),
        "polished": mat("bright"),
        "porcelain": mat(
            "porcelain",
            layers=[{"surface": {"graph": "varnish"}, "blend": "coat", "amount": 0.84}],
        ),
        "tubes": mat(),
        "neural": mat(),
        "label": mat("print"),
        "oxidized": mat(
            "dry",
            layers=[
                {
                    "surface": {"graph": "rust"},
                    "mask": {"graph": "mottle"},
                    "blend": "height",
                    "transition": 0.35,
                    "signal": 0,
                }
            ],
        ),
        "optical_glass": lib["glass"],
        "bath": {
            "medium": "water",
            "optics": {"thickness": 0.12, "absorption": [11.0, 2.0, 0.8]},
        },
        "tissue": mat("flat", "skin"),
        "eyes": mat("clay", "eye"),
        "bob": mat("flat", "hair"),
        "fleece": mat("flat", "fur"),
        "shell": mat(
            "flat",
            "cloth",
            layers=[{"surface": {"graph": "varnish"}, "blend": "coat", "signal": 1}],
        ),
        "teeth": mat("clay", "enamel"),
        "wet_floor": mat("shell", "ground"),
        "ice": {"medium": "ice", "optics": {"thickness": 0.11}},
        "retina": mat("bright"),
        "solder": mat("iron"),
        "rime": mat("flat"),
        "crt": mat("tickets"),
        "receipt": mat("tickets"),
        "amber": mat("varnish"),
    }
    (out / "surfaces.json").write_text(
        json.dumps(
            {"materials": mats, "graphs": g, "slots": list(mats), "particles": 3360},
            indent=1,
        )
    )
    atlas = Image.new("RGB", (1536, 2048), (1, 3, 4))
    d = ImageDraw.Draw(atlas)
    for i, (title, sub, col) in enumerate(
        [
            ("V E S P E R", "O P T I C S    /    BODY WORKS   +   24 H", "#ff6234"),
            ("09", "COLD ROOM   /   - 36 C", "#9bfaff"),
            ("OPTICAL BANK", "BIOSTATIC   /   07-155   /   LOCKED", "#ffe0a0"),
            ("人  工  義  眼", "VESPER     /     PRECISION OPTICS", "#51e2ff"),
            ("N A R A", "IDENTITY   02     /     REPRINT", "#ff8247"),
            ("CRYO   /   8", "UNDER PRESSURE    +    DO NOT OPEN", "#a3e8ff"),
            ("SYNAPSE", "HUMAN FACTORS    /    GEN.  6", "#80efee"),
            ("- 36.4 °C", "PERFUSION    /    STABLE", "#ffb740"),
        ]
    ):
        y = i * 256
        f = ImageFont.truetype(
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc", 140
        )
        d.text((768, y + 92), title, font=f, anchor="mm", fill=col)
        f = ImageFont.truetype(
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 42
        )
        d.text((768, y + 208), sub, font=f, anchor="mm", fill=col)
        for x in [42, 1310]:
            d.line((x, y + 46, x + 160, y + 46), fill=col, width=5)
            for _ in range(30):
                a = x + rng.randint(0, 161)
                d.line((a, y + 180, a, y + 224), fill=col, width=rng.randint(1, 5))
    atlas.save(out / "type.png")
    gen = np.random.default_rng(304)
    grime = sum(
        np.asarray(
            Image.fromarray(gen.standard_normal((s, s)).astype(np.float32)).resize(
                (1024, 1024), Image.Resampling.BICUBIC
            )
        )
        * a
        for s, a in [
            (5, 0.35),
            (24, 0.24),
            (72, 0.21),
            (171, 0.19),
            (600, 0.2),
            (1024, 0.25),
        ]
    )
    for _ in range(1100):
        x, y = gen.integers(0, 1010, 2)
        grime[y : y + gen.integers(5, 75), x : x + gen.integers(1, 3)] += R(0.2, 1.0)
    Image.fromarray(np.uint8(np.clip(127 + 88 * grime, 0, 255))).save(out / "wear.png")


def courier():
    v = np.fromfile(source / "vertices.bin", dtype=dt)
    faces = np.fromfile(source / "indices.bin", "<u4").reshape(-1, 3)
    actor = (v["b"][:, 0] > 0) & (v["b"][:, 0] <= 56)
    indices = faces[actor[faces].all(1)]
    a = v[actor].copy()
    a["v"][:, 12:] = 0
    a["v"][a["v"][:, 11] == 4, 8:11] *= 3
    put(a, (np.cumsum(actor) - 1)[indices])
    (out / "motion.bin").write_bytes((source / "motion.bin").read_bytes())
    return v["v"], indices
