#!/usr/bin/env python3
"""Writes the models and the plan of the turning example: three wheels in mesh, a piston in step
with them and its puff of steam. See it with `level examples/turning/turning.plan.json`."""
import json, math, pathlib, struct

HERE = pathlib.Path(__file__).parent
MODULE = 0.1        # Pitch diameter over the number of teeth: wheels of one module fit.
SPEED = 240         # Teeth a minute, the same for every wheel in mesh.


class Mesh:
    def __init__(self):
        self.positions, self.normals = [], []

    def face(self, *points):
        """A flat face, its corners anticlockwise as seen from outside."""
        a, b, c = points[:3]
        u, v = [[q[i] - a[i] for i in range(3)] for q in (b, c)]
        n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
        length = math.sqrt(sum(x * x for x in n))
        for i in range(1, len(points) - 1):
            for p in (points[0], points[i], points[i + 1]):
                self.positions.append(p)
                self.normals.append([x / length for x in n])


def wheel(teeth, deep=0.3):
    """Round +Z, with the middle of a tooth at +X."""
    mesh, radius, pitch = Mesh(), MODULE * teeth / 2, math.tau / teeth
    foot, tip, hole = radius - 1.2 * MODULE, radius + 0.95 * MODULE, max(0.12, radius * 0.18)
    rim = []
    for k in range(teeth):
        for share, r in ((-0.33, foot), (-0.14, tip), (0.14, tip), (0.33, foot)):
            a = (k + share) * pitch
            rim.append((a, r))
    at = lambda a, r, z: [r * math.cos(a), r * math.sin(a), z]
    front, back = deep / 2, -deep / 2
    for (a, r), (b, s) in zip(rim, rim[1:] + [(rim[0][0] + math.tau, rim[0][1])]):
        mesh.face(at(a, r, back), at(b, s, back), at(b, s, front), at(a, r, front))
        mesh.face(at(a, hole, front), at(a, r, front), at(b, s, front), at(b, hole, front))
        mesh.face(at(b, hole, back), at(b, s, back), at(a, r, back), at(a, hole, back))
        mesh.face(at(b, hole, back), at(a, hole, back), at(a, hole, front), at(b, hole, front))
    # A boss on one spoke, so that one sees it turn.
    a, r, w = 0, (foot + hole) / 2, (foot - hole) * 0.35
    box(mesh, [r - w, -0.05, front], [r + w, 0.05, front + 0.05])
    return mesh


def box(mesh, lo, hi):
    (a, b, c), (x, y, z) = lo, hi
    mesh.face([a, b, z], [x, b, z], [x, y, z], [a, y, z])
    mesh.face([x, b, c], [a, b, c], [a, y, c], [x, y, c])
    mesh.face([x, b, z], [x, b, c], [x, y, c], [x, y, z])
    mesh.face([a, b, c], [a, b, z], [a, y, z], [a, y, c])
    mesh.face([a, y, z], [x, y, z], [x, y, c], [a, y, c])
    mesh.face([a, b, c], [x, b, c], [x, b, z], [a, b, z])


def pillar(mesh, radius, low, high, sides=24):
    at = lambda i, y: [radius * math.sin(math.tau * i / sides), y, radius * math.cos(math.tau * i / sides)]
    for i in range(sides):
        mesh.face(at(i, low), at(i + 1, low), at(i + 1, high), at(i, high))
    mesh.face(*[at(i, high) for i in range(sides)])
    mesh.face(*[at(-i, low) for i in range(sides)])


def write(name, nodes, colour, moves=None):
    """`nodes`: name, origin and mesh about it."""
    data, views, accessors, meshes, out = b"", [], [], [], []
    for node, origin, mesh in nodes:
        first = len(accessors)
        for values in (mesh.positions, mesh.normals):
            raw = b"".join(struct.pack("<3f", *v) for v in values)
            views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw), "target": 34962})
            accessors.append({"bufferView": len(views) - 1, "componentType": 5126, "count": len(values), "type": "VEC3",
                              "min": [min(v[i] for v in values) for i in range(3)], "max": [max(v[i] for v in values) for i in range(3)]})
            data += raw
        meshes.append({"primitives": [{"attributes": {"POSITION": first, "NORMAL": first + 1}, "material": 0}]})
        out.append({"name": node, "mesh": len(meshes) - 1, "translation": origin})
    doc = {"asset": {"version": "2.0", "generator": "examples/turning/make.py"}, "scene": 0,
           "scenes": [{"nodes": list(range(len(out)))}], "nodes": out, "meshes": meshes,
           "materials": [{"name": "metal", "pbrMetallicRoughness": {"baseColorFactor": [*colour, 1], "metallicFactor": 1, "roughnessFactor": 0.35}}],
           "buffers": [{"byteLength": len(data)}], "bufferViews": views, "accessors": accessors}
    if moves:
        doc["extras"] = {"gamewright": {"moves": moves}}
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    whole = struct.pack("<4sII", b"glTF", 2, 12 + 8 + len(text) + 8 + len(data))
    whole += struct.pack("<I4s", len(text), b"JSON") + text + struct.pack("<I4s", len(data), b"BIN\0") + data
    (HERE / name).write_bytes(whole)


def mesh_from(first, start, direction, second):
    """Degrees the second wheel starts with, that lies in `direction` from the first."""
    p, q = 360 / first, 360 / second
    return (direction + 180 + q * (0.5 - (start - direction) / p)) % 360


def turn(teeth, way, start):
    return {"turn": {"axis": [0, 0, 1], "turns": [way * SPEED, teeth], "from": start}}


for teeth, colour in ((12, (0.75, 0.55, 0.25)), (20, (0.7, 0.72, 0.75)), (30, (0.45, 0.47, 0.5))):
    write(f"wheel-{teeth}.glb", [("wheel", [0, 0, 0], wheel(teeth))], colour)
casing, rod = Mesh(), Mesh()
pillar(casing, 0.5, 0, 1.6)
pillar(casing, 0.32, 1.6, 1.8)
pillar(rod, 0.18, -1, 0.5)
pillar(rod, 0.36, 0.5, 0.7)
period = 60 * 20 / SPEED    # One turn of the wheel of 20.
write("piston.glb", [("casing", [0, 0, 0], casing), ("rod", [0, 1.8, 0], rod)], (0.6, 0.62, 0.65),
      {"rod": {"slide": {"by": [0, 0.8, 0], "period": period}}})

big = mesh_from(12, 0, 0, 30)
last = mesh_from(30, big, 60, 20)
at = {"small": [3, 2.2, 3.4], "big": [5.1, 2.2, 3.4]}
at["last"] = [5.1 + 2.5 * math.cos(math.radians(60)), 2.2 + 2.5 * math.sin(math.radians(60)), 3.4]
models = {f"wheel-{n}": {"path": f"wheel-{n}.glb", "solid": False} for n in (12, 20, 30)}
marks = [("small", "wheel-12", turn(12, 1, 0)), ("big", "wheel-30", turn(30, -1, big)), ("last", "wheel-20", turn(20, 1, last))]
plan = {
    "version": 1, "unit": 1,
    "palette": {"floor": [0.22, 0.23, 0.25], "wall": [0.3, 0.31, 0.34]},
    "models": {**models, "piston": {"path": "piston.glb"}},
    "effects": {"puff": {"effect": "steam", "scale": 0.8, "period": period}},
    "steps": [
        {"op": "add", "min": [0, -1, 0], "max": [12, 0, 12], "paint": "floor"},
        {"op": "add", "min": [0, 0, 2], "max": [12, 7, 3], "paint": "wall"},
        {"op": "mark", "id": "start", "kind": "spawn", "at": [6, 0, 10]},
        *({"op": "mark", "id": i, "kind": f"model:{m}", "at": at[i], "motion": motion} for i, m, motion in marks),
        {"op": "mark", "id": "still", "kind": "model:wheel-12", "at": [1.2, 0.75, 3.4]},
        {"op": "mark", "id": "piston", "kind": "model:piston", "at": [9.5, 0, 4.5]},
        {"op": "mark", "id": "steam", "kind": "effect:puff", "at": [9.5, 1.5, 4.5]},
    ],
}
(HERE / "turning.plan.json").write_text(json.dumps(plan, indent=1) + "\n")
