"""Prove source positions and render the unadorned GLB alongside the dressed rig."""

import json
import shutil
import subprocess

from tower import Model, dt, np, out

root = out
side = root / "comparison"
side.mkdir(exist_ok=True)
original = Model(root / "torvald.glb")
data = np.fromfile(root / "vertices.bin", dtype=dt)
faces = np.fromfile(root / "indices.bin", dtype="<u4")
vertices = []
indices = []
offset = 0
for i, (_, a, ids) in enumerate(original.parts()):
    p = a["POSITION"]
    if i == 0:
        assert np.array_equal(p, data["v"][: len(p), :3])
        assert np.array_equal(a["NORMAL"], data["v"][: len(p), 3:6])
        assert np.array_equal(ids.reshape(-1), faces[: ids.size])
        print(
            "identical MW body in both renders",
            len(p),
            "vertices",
            len(ids),
            "triangles",
        )
    b = np.zeros(len(p), dtype=dt)
    b["v"][:, :3] = p
    b["v"][:, 3:6] = a["NORMAL"]
    b["v"][:, 6:8] = a["TEXCOORD_0"]
    b["v"][:, 8:11] = a.get("COLOR_0", a["pigment"])[..., :3]
    b["v"][:, 11] = 5 if 0 < i < 7 else 4
    b["b"] = a["JOINTS_0"]
    w = np.rint(a["WEIGHTS_0"] * 255).astype(int)
    w[np.arange(len(w)), w.argmax(1)] += 255 - w.sum(1)
    b["w"] = w
    vertices.append(b)
    indices.append(ids.astype("<u4").flatten() + offset)
    offset += len(b)
doc = json.loads((root / "production.json").read_text())
meshes = doc["atlas"]["meshes"]
limit = meshes["wizard"]["levels"][0]["end"]
start = int(faces[limit:].min())
assert faces[:limit].max() < start
next_index = sum(map(len, indices))
for k in ("chamber", "study"):
    q = meshes[k]["levels"][0]
    for key in ["start", "end"]:
        q[key] += next_index - limit
meshes["wizard"]["levels"][0]["end"] = next_index
np.concatenate(vertices + [data[start:]]).tofile(side / "vertices.bin")
np.concatenate(indices + [faces[limit:] - start + offset]).astype("<u4").tofile(
    side / "indices.bin"
)
(side / "production.json").write_text(json.dumps(doc))
for name in [
    "surfaces.json",
    "grain.png",
    "folio.png",
    "motion.bin",
    *doc["sounds"].values(),
]:
    shutil.copyfile(root / name, side / name)
for folder in (side, root):
    subprocess.run(
        [
            "tools/world-viewer/target/debug/examples/tower",
            "--root",
            folder,
            "--shots",
            "23.4",
            "--width",
            "1280",
            "--height",
            "720",
        ],
        check=True,
    )
subprocess.run(
    [
        "ffmpeg",
        "-y",
        "-v",
        "error",
        "-i",
        side / "take-0702.png",
        "-i",
        root / "take-0702.png",
        "-filter_complex",
        "[0:v]crop=760:720:260:0[left];[1:v]crop=760:720:260:0[right];[left][right]hstack=inputs=2",
        "-q:v",
        "1",
        root / "face-comparison.jpg",
    ],
    check=True,
)
