"""Models made by code for slice 25's tests and examples (nothing is downloaded).

`carved_figure_glb()` makes a small carved wayside figure (a hooded saint with folded hands on a
plinth) in centimetres, as a sculpting tool might export it: three materials, normals, a node
hierarchy with a rotation. Run this file to write it:

    uv run python tests/model_fixtures.py carved_figure /tmp/carved_figure.glb
"""

from __future__ import annotations

import json
import math
import struct
import sys
from pathlib import Path
from typing import Sequence

Vec = tuple[float, float, float]


class Mesh:
    def __init__(self) -> None:
        self.v: list[Vec] = []
        self.f: list[tuple[int, int, int]] = []

    def add(self, other: "Mesh") -> "Mesh":
        base = len(self.v)
        self.v.extend(other.v)
        self.f.extend((a + base, b + base, c + base) for a, b, c in other.f)
        return self

    def moved(self, dx: float, dy: float, dz: float) -> "Mesh":
        m = Mesh()
        m.v = [(x + dx, y + dy, z + dz) for x, y, z in self.v]
        m.f = list(self.f)
        return m

    def scaled(self, s: float) -> "Mesh":
        m = Mesh()
        m.v = [(x * s, y * s, z * s) for x, y, z in self.v]
        m.f = list(self.f)
        return m


def revolve(
    profile: Sequence[tuple[float, float]],
    segs: int = 32,
    sx: float = 1.0,
    sz: float = 1.0,
    wobble=None,
) -> Mesh:
    """Closed surface of revolution about +Y; profile runs bottom to top with r = 0 at both ends."""
    m = Mesh()
    inner = profile[1:-1]
    m.v.append((0.0, profile[0][1], 0.0))
    for r, y in inner:
        for s in range(segs):
            a = 2.0 * math.pi * s / segs
            rr = r * (wobble(a, y) if wobble else 1.0)
            m.v.append((rr * math.sin(a) * sx, y, rr * math.cos(a) * sz))
    m.v.append((0.0, profile[-1][1], 0.0))
    top = len(m.v) - 1
    rows = len(inner)
    ring = lambda i, s: 1 + i * segs + (s % segs)  # noqa: E731
    for s in range(segs):
        m.f.append((0, ring(0, s + 1), ring(0, s)))
    for i in range(rows - 1):
        for s in range(segs):
            a, b = ring(i, s), ring(i, s + 1)
            c, d = ring(i + 1, s), ring(i + 1, s + 1)
            m.f.append((a, b, d))
            m.f.append((a, d, c))
    for s in range(segs):
        m.f.append((top, ring(rows - 1, s), ring(rows - 1, s + 1)))
    return m


def sphere(r: float, segs: int = 24, rows: int = 12, sx: float = 1.0, sy: float = 1.0, sz: float = 1.0) -> Mesh:
    prof = [(r * math.sin(math.pi * i / rows), -r * math.cos(math.pi * i / rows)) for i in range(rows + 1)]
    prof[0] = (0.0, prof[0][1])
    prof[-1] = (0.0, prof[-1][1])
    m = revolve(prof, segs)
    m.v = [(x * sx, y * sy, z * sz) for x, y, z in m.v]
    return m


def tube(points: Sequence[Vec], radius: float, segs: int = 12) -> Mesh:
    """Closed tube along a polyline with flat caps."""
    m = Mesh()
    n = len(points)

    def sub(a: Vec, b: Vec) -> Vec:
        return (a[0] - b[0], a[1] - b[1], a[2] - b[2])

    def norm(a: Vec) -> Vec:
        ln = math.sqrt(a[0] ** 2 + a[1] ** 2 + a[2] ** 2) or 1.0
        return (a[0] / ln, a[1] / ln, a[2] / ln)

    def cross(a: Vec, b: Vec) -> Vec:
        return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])

    for i, p in enumerate(points):
        t = norm(sub(points[min(i + 1, n - 1)], points[max(i - 1, 0)]))
        ref = (0.0, 0.0, 1.0) if abs(t[2]) < 0.9 else (1.0, 0.0, 0.0)
        u = norm(cross(t, ref))
        w = cross(t, u)
        for s in range(segs):
            a = 2.0 * math.pi * s / segs
            m.v.append(
                (
                    p[0] + radius * (math.cos(a) * u[0] + math.sin(a) * w[0]),
                    p[1] + radius * (math.cos(a) * u[1] + math.sin(a) * w[1]),
                    p[2] + radius * (math.cos(a) * u[2] + math.sin(a) * w[2]),
                )
            )
    for i in range(n - 1):
        for s in range(segs):
            a = i * segs + s
            b = i * segs + (s + 1) % segs
            c = (i + 1) * segs + s
            d = (i + 1) * segs + (s + 1) % segs
            m.f.append((a, d, c))
            m.f.append((a, b, d))
    # Flat caps on their own vertices (so smoothing never bends across the rim).
    last = (n - 1) * segs
    cap0 = len(m.v)
    m.v.extend(m.v[0:segs])
    cap1 = len(m.v)
    m.v.extend(m.v[last:last + segs])
    c0 = len(m.v)
    m.v.append(points[0])
    c1 = len(m.v)
    m.v.append(points[-1])
    for s in range(segs):
        m.f.append((c0, cap0 + (s + 1) % segs, cap0 + s))
        m.f.append((c1, cap1 + s, cap1 + (s + 1) % segs))
    return m


def box(w: float, h: float, d: float) -> Mesh:
    """Box with its own vertices per face (crisp edges with smoothed normals)."""
    x, y, z = w / 2, h / 2, d / 2
    corners = [(-x, -y, -z), (x, -y, -z), (x, y, -z), (-x, y, -z), (-x, -y, z), (x, -y, z), (x, y, z), (-x, y, z)]
    tris = [
        (0, 2, 1), (0, 3, 2), (4, 5, 6), (4, 6, 7), (0, 1, 5), (0, 5, 4),
        (3, 7, 6), (3, 6, 2), (0, 4, 7), (0, 7, 3), (1, 2, 6), (1, 6, 5),
    ]
    m = Mesh()
    for k in range(0, 12, 2):
        quad = sorted(set(tris[k]) | set(tris[k + 1]))
        base = len(m.v)
        m.v.extend(corners[i] for i in quad)
        remap = {c: base + j for j, c in enumerate(quad)}
        m.f.append(tuple(remap[c] for c in tris[k]))
        m.f.append(tuple(remap[c] for c in tris[k + 1]))
    return m


def smooth_normals(mesh: Mesh) -> list[Vec]:
    acc = [[0.0, 0.0, 0.0] for _ in mesh.v]
    for a, b, c in mesh.f:
        pa, pb, pc = mesh.v[a], mesh.v[b], mesh.v[c]
        e1 = (pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2])
        e2 = (pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2])
        n = (e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0])
        for i in (a, b, c):
            acc[i][0] += n[0]
            acc[i][1] += n[1]
            acc[i][2] += n[2]
    out: list[Vec] = []
    for n in acc:
        ln = math.sqrt(n[0] ** 2 + n[1] ** 2 + n[2] ** 2) or 1.0
        out.append((n[0] / ln, n[1] / ln, n[2] / ln))
    return out


def write_glb(
    prims: Sequence[tuple[str, Mesh, int]],
    materials: Sequence[tuple[str, tuple[float, float, float, float], float, float]],
    *,
    node_name: str = "model",
    child_rotation_y_deg: float = 0.0,
    with_normals: bool = True,
    root_scale: float = 1.0,
    texture_png: bytes | None = None,
    uvs: dict[int, list[tuple[float, float]]] | None = None,
) -> bytes:
    """Write one glb: a root node holding one child node per primitive mesh."""
    bin_parts: list[bytes] = []
    views: list[dict] = []
    accessors: list[dict] = []
    offset = 0

    def push(data: bytes, target: int | None) -> int:
        nonlocal offset
        pad = (4 - len(data) % 4) % 4
        view = {"buffer": 0, "byteOffset": offset, "byteLength": len(data)}
        if target is not None:
            view["target"] = target
        views.append(view)
        bin_parts.append(data + b"\0" * pad)
        offset += len(data) + pad
        return len(views) - 1

    meshes: list[dict] = []
    nodes: list[dict] = [{"name": node_name, "children": [], "scale": [root_scale] * 3}]
    for pi, (pname, mesh, mat) in enumerate(prims):
        pos = b"".join(struct.pack("<3f", *p) for p in mesh.v)
        idx = b"".join(struct.pack("<3I", *f) for f in mesh.f)
        mins = [min(p[k] for p in mesh.v) for k in range(3)]
        maxs = [max(p[k] for p in mesh.v) for k in range(3)]
        accessors.append({"bufferView": push(pos, 34962), "componentType": 5126, "count": len(mesh.v), "type": "VEC3", "min": mins, "max": maxs})
        attrs = {"POSITION": len(accessors) - 1}
        if with_normals:
            nrm = b"".join(struct.pack("<3f", *n) for n in smooth_normals(mesh))
            accessors.append({"bufferView": push(nrm, 34962), "componentType": 5126, "count": len(mesh.v), "type": "VEC3"})
            attrs["NORMAL"] = len(accessors) - 1
        if uvs and pi in uvs:
            uvb = b"".join(struct.pack("<2f", *t) for t in uvs[pi])
            accessors.append({"bufferView": push(uvb, 34962), "componentType": 5126, "count": len(mesh.v), "type": "VEC2"})
            attrs["TEXCOORD_0"] = len(accessors) - 1
        accessors.append({"bufferView": push(idx, 34963), "componentType": 5125, "count": len(mesh.f) * 3, "type": "SCALAR"})
        meshes.append({"name": pname, "primitives": [{"attributes": attrs, "indices": len(accessors) - 1, "material": mat}]})
        node = {"name": pname, "mesh": pi}
        if child_rotation_y_deg:
            a = math.radians(child_rotation_y_deg) / 2
            node["rotation"] = [0.0, math.sin(a), 0.0, math.cos(a)]
        nodes.append(node)
        nodes[0]["children"].append(len(nodes) - 1)
    mats = []
    for name, color, metal, rough in materials:
        mats.append({"name": name, "pbrMetallicRoughness": {"baseColorFactor": list(color), "metallicFactor": metal, "roughnessFactor": rough}})
    gltf: dict = {
        "asset": {"version": "2.0", "generator": "meshwright test fixtures"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": mats,
        "accessors": accessors,
        "bufferViews": views,
    }
    if texture_png is not None:
        view = push(texture_png, None)
        gltf["images"] = [{"bufferView": view, "mimeType": "image/png"}]
        gltf["textures"] = [{"source": 0}]
        gltf["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = {"index": 0}
    binary = b"".join(bin_parts)
    gltf["buffers"] = [{"byteLength": len(binary)}]
    js = json.dumps(gltf, separators=(",", ":")).encode("utf-8")
    js += b" " * ((4 - len(js) % 4) % 4)
    total = 12 + 8 + len(js) + 8 + len(binary)
    return (
        struct.pack("<4sII", b"glTF", 2, total)
        + struct.pack("<I4s", len(js), b"JSON")
        + js
        + struct.pack("<I4s", len(binary), b"BIN\0")
        + binary
    )


def write_obj(mesh: Mesh, *, groups: Sequence[tuple[str, str, range]] = ()) -> bytes:
    lines = ["# meshwright test fixture"]
    lines += [f"v {x:.6f} {y:.6f} {z:.6f}" for x, y, z in mesh.v]
    if groups:
        for gname, mname, frange in groups:
            lines.append(f"o {gname}")
            lines.append(f"usemtl {mname}")
            lines += [f"f {mesh.f[i][0] + 1} {mesh.f[i][1] + 1} {mesh.f[i][2] + 1}" for i in frange]
    else:
        lines += [f"f {a + 1} {b + 1} {c + 1}" for a, b, c in mesh.f]
    return ("\n".join(lines) + "\n").encode("utf-8")


# ---------------------------------------------------------------------------
# The carved figure
# ---------------------------------------------------------------------------


def carved_figure_parts() -> tuple[Mesh, Mesh, Mesh]:
    """(robe, skin, plinth) in centimetres, standing on y = 0, facing +Z, 52 cm tall."""

    def folds(a: float, y: float) -> float:
        # Carved vertical robe folds, deeper towards the hem, a flatter back.
        depth = 0.06 * max(0.0, 1.0 - y / 34.0)
        back = 0.92 if math.cos(a) < -0.2 else 1.0
        return (1.0 + depth * math.cos(7.0 * a)) * back

    robe_prof = [
        (0.0, 6.0), (8.6, 6.0), (8.9, 7.0), (8.4, 12.0), (7.6, 18.0), (6.9, 24.0),
        (6.6, 28.0), (6.9, 32.0), (6.7, 35.0), (5.6, 37.5), (3.2, 39.0), (0.0, 39.4),
    ]
    robe = revolve(robe_prof, segs=40, sx=1.0, sz=0.78, wobble=folds)
    # Hood: a cowl behind and around the head.
    hood = sphere(5.3, segs=28, rows=14, sx=1.0, sy=1.12, sz=0.95).moved(0.0, 44.2, -0.9)
    robe.add(hood)
    # Sleeves: from the shoulders down to the folded hands at the chest.
    for side in (-1.0, 1.0):
        sleeve = tube(
            [(6.2 * side, 35.0, 0.0), (6.9 * side, 30.0, 1.6), (5.6 * side, 26.6, 4.2), (2.2 * side, 26.8, 5.9)],
            radius=2.05,
            segs=14,
        )
        robe.add(sleeve)
    skin = Mesh()
    face = sphere(3.75, segs=24, rows=12, sx=0.92, sy=1.08, sz=0.9).moved(0.0, 44.0, 1.4)
    skin.add(face)
    hands = sphere(2.0, segs=16, rows=8, sx=1.35, sy=1.15, sz=0.9).moved(0.0, 27.4, 6.4)
    skin.add(hands)
    plinth = box(20.0, 6.0, 16.0).moved(0.0, 3.0, 0.0)
    plinth.add(box(17.0, 1.2, 13.4).moved(0.0, 6.6, 0.0))
    return robe, skin, plinth


def halo_part() -> Mesh:
    """A gilded disc standing behind the head (a lathe turned to face front)."""
    disc = revolve([(0.0, -0.45), (7.2, -0.45), (7.6, 0.0), (7.2, 0.45), (0.0, 0.45)], segs=40)
    disc.v = [(x, z, y) for x, y, z in disc.v]  # axis +Y -> +Z (swaps handedness: flip faces)
    disc.f = [(a, c, b) for a, b, c in disc.f]
    return disc.moved(0.0, 45.0, -6.6)


def carved_figure_glb() -> bytes:
    robe, skin, plinth = carved_figure_parts()
    return write_glb(
        [("robe", robe, 0), ("face_and_hands", skin, 1), ("plinth", plinth, 2), ("halo", halo_part(), 3)],
        [
            ("robe_paint", (0.11, 0.2, 0.36, 1.0), 0.0, 0.8),
            ("skin_paint", (0.62, 0.42, 0.3, 1.0), 0.0, 0.7),
            ("stone", (0.36, 0.34, 0.3, 1.0), 0.0, 0.9),
            ("gilt", (0.75, 0.52, 0.17, 1.0), 1.0, 0.35),
        ],
        node_name="carved_figure",
    )


def cube_obj(size: float = 1.0) -> bytes:
    return write_obj(box(size, size, size))


def open_box_glb(size: float = 0.5) -> bytes:
    """A box with its top face missing (two triangles), so four open edges."""
    m = box(size, size, size)
    m.f = [f for f in m.f if not all(m.v[i][1] > 0 for i in f)]
    return write_glb([("open_box", m, 0)], [("grey", (0.5, 0.5, 0.5, 1.0), 0.0, 0.8)], node_name="open_box")


def dense_sphere_glb(rows: int = 80) -> bytes:
    m = sphere(0.3, segs=rows * 2, rows=rows)
    return write_glb([("ball", m, 0)], [("clay", (0.5, 0.3, 0.2, 1.0), 0.0, 0.8)], node_name="ball")


if __name__ == "__main__":
    which = sys.argv[1] if len(sys.argv) > 1 else "carved_figure"
    out = Path(sys.argv[2] if len(sys.argv) > 2 else f"{which}.glb")
    makers = {"carved_figure": carved_figure_glb, "open_box": open_box_glb, "dense_sphere": dense_sphere_glb}
    out.write_bytes(makers[which]())
    print(f"wrote {out} ({out.stat().st_size} bytes)")
