"""Offline smoke test for the rigid neutral Meshwright door and the viewer's v1 format."""

import argparse
import hashlib
import json
import math
import struct
import subprocess
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
VIEWER = ROOT / "tools/world-viewer/target/debug/world-viewer"
PIVOT = [-0.49, 1.0, 0.0]


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build(mw, script, out):
    subprocess.run(
        [
            mw,
            "build",
            script,
            "--out",
            out,
            "--style",
            "neutral",
            "--seed",
            "0",
            "--render",
            "none",
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    report = json.loads((out / "report.json").read_text())
    require(report["ok"] and report["style"] == "neutral", "invalid neutral build")
    return report


def check_range(report):
    (joint,) = report["joints"]
    require(
        joint["node"] == "gate_leaf"
        and joint["type"] == "hinge"
        and joint["unit"] == "deg",
        "missing gate_leaf hinge",
    )
    require(
        joint["min"] <= 0 and joint["max"] >= 100,
        f"gate_leaf requires 0–100 degrees, got {joint['min']}–{joint['max']}",
    )
    return joint


def load(path):
    # Only tightly packed data from this trusted fixture's exporter is supported.
    data = path.read_bytes()
    magic, version, size, length, kind = struct.unpack_from("<4sIII4s", data)
    require(
        (magic, version, size, kind) == (b"glTF", 2, len(data), b"JSON"), "invalid GLB"
    )
    model = json.loads(data[20 : 20 + length])
    size, kind = struct.unpack_from("<I4s", data, 20 + length)
    binary = data[28 + length :]
    require(kind == b"BIN\0" and len(binary) == size, "invalid GLB buffer")

    def values(index, shape):
        a = model["accessors"][index]
        view = model["bufferViews"][a["bufferView"]]
        fmt = {"VEC2": "2f", "VEC3": "3f", "VEC4": "4f", "SCALAR": "H"}[shape]
        component = 5123 if shape == "SCALAR" else 5126
        require(
            a["type"] == shape
            and a["componentType"] == component
            and "sparse" not in a
            and "byteStride" not in view
            and view["buffer"] == 0
            and not a.get("byteOffset"),
            f"unsupported accessor {index}",
        )
        offset = view.get("byteOffset", 0)
        chunk = binary[offset : offset + view["byteLength"]]
        require(
            len(chunk) == a["count"] * struct.calcsize("<" + fmt), "bad accessor length"
        )
        return list(struct.iter_unpack("<" + fmt, chunk))

    return model, values


def validate_binding(report, model, values):
    joint = check_range(report)
    nodes = model["nodes"]
    (root,) = model["scenes"][model.get("scene", 0)]["nodes"]
    named = {nodes[i]["name"]: i for i in nodes[root]["children"]}
    leaf = nodes[named["gate_leaf"]]
    glb_joint = leaf["extras"]["meshwright"]["joint"]
    require(
        joint["axis"] == "down"
        and glb_joint["axis"] == [0, -1, 0]
        and glb_joint["max"] == joint["max"]
        and math.dist(joint["pivot_m"], PIVOT) < 0.001
        and math.dist(leaf["translation"], PIVOT) < 0.001,
        "wrong pivot or axis",
    )
    (socket,) = report["sockets"]
    lamp = nodes[named["lantern"]]
    require(
        lamp["extras"]["meshwright"]["socket"]
        and socket["name"] == "lantern"
        and math.dist(lamp["translation"], socket["position_m"]) < 0.001,
        "lantern socket must stay on frame",
    )
    (clip,) = model["animations"]
    (channel,) = clip["channels"]
    require(
        channel["target"] == {"node": named["gate_leaf"], "path": "rotation"},
        "wrong clip target",
    )
    keys = values(clip["samplers"][channel["sampler"]]["output"], "VEC4")
    half = math.radians(50)
    require(
        math.dist(keys[-1], [0, -math.sin(half), 0, math.cos(half)]) < 0.0001,
        "wrong open rotation",
    )
    for i, node in enumerate(nodes):
        require(
            not {"matrix", "scale", "skin"}.intersection(node)
            and node.get("rotation", [0, 0, 0, 1]) == [0, 0, 0, 1]
            and (
                i in (named["gate_leaf"], named["lantern"]) or "translation" not in node
            ),
            f"unsupported node transform {node['name']}",
        )
    return set(leaf["children"])


def pose(model, values, moving, angle, out):
    out.mkdir()
    meshes, instances = [], []
    c, s = math.cos(math.radians(angle)), math.sin(math.radians(angle))
    for i, node in enumerate(model["nodes"]):
        if "mesh" not in node:
            continue
        name = node["name"]
        (primitive,) = model["meshes"][node["mesh"]]["primitives"]
        material = model["materials"][primitive["material"]]
        pbr = material["pbrMetallicRoughness"]
        require(
            primitive["mode"] == 4
            and "baseColorTexture" not in pbr
            and material.get("alphaMode", "OPAQUE") == "OPAQUE",
            f"unsupported surface {name}",
        )
        attrs = primitive["attributes"]
        positions = values(attrs["POSITION"], "VEC3")
        normals = values(attrs["NORMAL"], "VEC3")
        uv = values(attrs["TEXCOORD_0"], "VEC2")
        indices = values(primitive["indices"], "SCALAR")
        (out / f"{i}.vtx").write_bytes(
            b"".join(
                struct.pack("<8f", *p, *n, *t)
                for p, n, t in zip(positions, normals, uv, strict=True)
            )
        )
        (out / f"{i}.idx").write_bytes(
            b"".join(struct.pack("<I", j) for (j,) in indices)
        )
        meshes.append(
            {
                "id": i,
                "vertices": f"{i}.vtx",
                "indices": f"{i}.idx",
                "color": pbr["baseColorFactor"],
                "texture": "",
                "material": material["name"],
            }
        )
        transform = (
            [c, 0, -s, PIVOT[0], 0, 1, 0, PIVOT[1], s, 0, c, PIVOT[2]]
            if i in moving
            else [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
        )
        instances.append({"mesh": i, "kind": name, "transform": transform})
    # Keep the camera fixed to catch reversal and changes in apparent scale.
    camera = {
        "t": 0,
        "transform": [0.8, 0, 0.6, 2.1, 0, 1, 0, 1.1, -0.6, 0, 0.8, 2.8],
        "fov_y": 44,
        "near": 0.1,
        "far": 20,
    }
    scene = {"version": 1, "meshes": meshes, "instances": instances, "camera": [camera]}
    (out / "scene.json").write_text(json.dumps(scene, indent=2))
    subprocess.run(
        [VIEWER, "--offscreen", "--scene", out, "--output", out], check=True, timeout=30
    )
    visible = json.loads((out / "metrics.json").read_text())["visible"]
    require(visible["instances"] == len(instances), "missing submitted instance")
    with Image.open(out / "screenshot.png") as image:
        latch = [
            i % image.width
            for i, (r, g, b, a) in enumerate(image.get_flattened_data())
            if r > 140 and g > 90 and r > g > b * 1.5
        ]
    require(len(latch) > 30, "brass latch invisible")
    return {
        "angle_deg": angle,
        "latch_x": sum(latch) / len(latch),
        "visible": visible,
        "screenshot_sha256": digest(out / "screenshot.png"),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("meshwright", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    out = args.out
    out.mkdir(parents=True)
    mw = args.meshwright / ".venv/bin/meshwright"
    original = build(mw, args.meshwright / "examples/gate.py", out / "gate")
    try:
        check_range(original)
    except ValueError as error:
        rejection = str(error)
        require("0.0–90.0" in rejection, rejection)
    else:
        raise ValueError("expected the original gate to fail the binding")
    script = HERE / "courtyard.py"
    report = build(mw, script, out / "courtyard")
    require(report["clean"], str(report["warnings"]))
    path = out / "courtyard/courtyard.glb"
    model, values = load(path)
    moving = validate_binding(report, model, values)
    # The leaf closed, half way and open.
    frames = [
        dict(
            step=i,
            **pose(
                model, values, moving, angle, out / f"step-{i}"
            ),
        )
        for i, angle in ((0, 0.0), (2, 50.0), (4, 100.0))
    ]
    closed, middle, opened = [f["latch_x"] for f in frames]
    require(closed > middle + 20 and middle > opened + 20, "wrong latch trajectory")
    result = {
        "version": 1,
        "engine": report["engine"],
        "source_sha256": digest(script),
        "glb_sha256": digest(path),
        "rejected": rejection,
        "frames": frames,
    }
    (out / "inspection.json").write_text(json.dumps(result, indent=2))
    print(json.dumps(result))


if __name__ == "__main__":
    main()
