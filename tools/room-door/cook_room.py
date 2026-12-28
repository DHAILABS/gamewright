"""Bake the validated rigid leaf as interleaved triangles for the standalone room."""

import argparse
import json
import struct
import tempfile
from pathlib import Path

from check import HERE, ROOT, build, digest, load, require, validate_binding

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("meshwright", type=Path)
args = parser.parse_args()
with tempfile.TemporaryDirectory() as staging:
    out = Path(staging)
    report = build(args.meshwright / ".venv/bin/meshwright", HERE / "courtyard.py", out)
    require(report["clean"], str(report["warnings"]))
    glb = out / "courtyard.glb"
    model, values = load(glb)
    moving = validate_binding(report, model, values)
    packed = bytearray()
    for i, node in enumerate(model["nodes"]):
        if "mesh" not in node:
            continue
        (primitive,) = model["meshes"][node["mesh"]]["primitives"]
        material = model["materials"][primitive["material"]]["pbrMetallicRoughness"]
        color = material["baseColorFactor"][:3]
        attrs = primitive["attributes"]
        positions = values(attrs["POSITION"], "VEC3")
        normals = values(attrs["NORMAL"], "VEC3")
        for (j,) in values(primitive["indices"], "SCALAR"):
            packed.extend(
                struct.pack("<10f", *positions[j], *normals[j], *color, i in moving)
            )
    require(len(packed) == report["triangles"] * 120, "incomplete door")
    target = ROOT / "tools/world-viewer/src/bin/room/door.bin"
    parts = {part["name"]: part["bounds_m"] for part in report["parts"]}
    (joint,) = report["joints"]
    require(joint["axis"] == "down", "expected clockwise hinge")
    # Posts and plinths determine the walkable gap. Exclude handles from the slab.
    left = parts["west_foot"]["max"][0]
    right = parts["east_foot"]["min"][0]
    require(abs(left + right) < 0.0001, "opening must be centred")
    boards = [bounds for name, bounds in parts.items() if name.startswith("board_")]
    require(boards, "courtyard.py: missing board_* door geometry")
    metadata = {
        "asset": report["asset"], "pivot": joint["pivot_m"],
        "limit_deg": int(joint["max"]), "opening": right - left,
        "depth": report["size_m"]["depth"],
        "lintel": parts["lintel"]["min"][1],
        "slab_min": [min(b["min"][i] for b in boards) for i in range(3)],
        "slab_max": [max(b["max"][i] for b in boards) for i in range(3)],
    }
    target.write_bytes(packed)
    (ROOT / "games/room/courtyard.json").write_text(json.dumps(metadata, indent=2)+"\n")
    print(
        "GLB", digest(glb), "triangles", report["triangles"], "packed", digest(target)
    )
