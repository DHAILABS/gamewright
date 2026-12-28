"""Original Meshwright recipes and a converter for its neutral, skinned GLBs."""

from pathlib import Path
import json, struct
from math import sin, cos, tau
import numpy as np
import meshwright as mw


def pump():
    parts = []

    def post(x, y, z, h, r, material, sides=48):
        name = f"{material}_{len(parts)}"
        parts.append(
            mw.cylinder(r, h, sides=sides, color="#686872", name=name).move(
                left=x, up=y, front=z
            )
        )

    post(0, 1.65, 0, 3.3, 0.194, "chrome")
    for y in (0.29, 1.24, 2.78):
        for dy, r, h, kind in [
            (0, 0.265, 0.022, "rubber"),
            (-0.048, 0.294, 0.07, "rust"),
            (0.048, 0.294, 0.07, "rust"),
            (-0.09, 0.219, 0.032, "chrome"),
            (0.09, 0.219, 0.032, "chrome"),
        ]:
            post(0, y + dy, 0, h, r, kind)
        for a in np.arange(12) * tau / 12:
            x, z = 0.25 * cos(a), 0.25 * sin(a)
            post(x, y, z, 0.24, 0.014, "iron", 12)
            for d in (-0.099, 0.099):
                post(x, y + d, z, 0.034, 0.024, "chrome", 6)
                post(x, y + d * 0.865, z, 0.009, 0.028, "iron", 16)
    for d in (-1, 1):
        points = [
            (0.28 * d, 0, -0.19),
            (0.28 * d, 1.42, -0.19),
            (0.27 * d, 1.62, -0.19),
            (0.1 * d, 1.72, 0),
        ]
        parts.append(
            mw.tube(
                mw.path(points),
                0.035,
                sides=14,
                color="#686872",
                name=f"copper_{len(parts)}",
            )
        )
    parts.append(
        mw.rod(
            (0, 1.79, 0),
            (0.4, 1.79, 0),
            0.072,
            sides=24,
            color="#686872",
            name="rust_nipple",
        )
    )
    parts.append(
        mw.tube(
            mw.ring((0.4, 1.79, 0), 0.168, about="left"),
            0.017,
            sides=14,
            color="#686872",
            name="red_wheel",
        )
    )
    for a in np.arange(5) * tau / 5:
        parts.append(
            mw.rod(
                (0.4, 1.79, 0),
                (0.4, 1.79 + 0.164 * cos(a), 0.164 * sin(a)),
                0.01,
                sides=10,
                color="#686872",
                name=f"red_{len(parts)}",
            )
        )
    return mw.asset("expansion_joint", *parts, style="neutral")


def export(asset, dest):
    raw = mw._core._build_asset_artifacts(
        asset, "none", None, None, "front", "neutral", "standard", None
    )
    doc = json.loads(raw["check_json"])
    if not doc["ok"]:
        raise ValueError(str(doc.get("errors"))[:1000])
    dest.with_suffix(".json").write_text(json.dumps(doc, indent=1))
    dest.with_suffix(".glb").write_bytes(bytes(raw["glb"]))


class Model:
    def __init__(self, path):
        buf = path.read_bytes()
        n = struct.unpack_from("<I", buf, 12)[0]
        self.g = json.loads(buf[20 : 20 + n])
        self.bin = buf[28 + n :]

    def read(self, i):
        a = self.g["accessors"][i]
        view = self.g["bufferViews"][a["bufferView"]]
        dtype = {
            5120: "i1",
            5121: "u1",
            5122: "<i2",
            5123: "<u2",
            5125: "<u4",
            5126: "<f4",
        }[a["componentType"]]
        cols = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
        offset = a.get("byteOffset", 0) + view.get("byteOffset", 0)
        stride = view.get("byteStride", cols * np.dtype(dtype).itemsize)
        arr = np.ndarray(
            (a["count"], cols),
            dtype=dtype,
            buffer=self.bin,
            offset=offset,
            strides=(stride, np.dtype(dtype).itemsize),
        )
        if a.get("normalized"):
            return np.maximum(-1.0, arr.astype(np.float32) / np.iinfo(dtype).max)
        return arr

    def parts(self):
        for node in self.g["nodes"]:
            if "mesh" not in node:
                continue
            mesh = self.g["meshes"][node["mesh"]]
            for prim in mesh["primitives"]:
                a = {
                    k: self.read(v)
                    for k, v in prim["attributes"].items()
                    if not k.startswith("_")
                }
                a["pigment"] = np.array(
                    self.g["materials"][prim["material"]]["pbrMetallicRoughness"][
                        "baseColorFactor"
                    ][:3]
                )
                yield node, a, self.read(prim["indices"]).reshape(-1, 3)


if __name__ == "__main__":
    import sys

    out = Path(sys.argv[1])
    out.mkdir(exist_ok=True, parents=True)
    export(pump(), out / "pump")
