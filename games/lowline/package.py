"""Cook a self-contained WebGPU district. Run after film.sh."""

import sys, shutil, struct, gzip, subprocess as sp, json
from pathlib import Path
from PIL import Image

here = Path(__file__).resolve().parent
root = here.parents[1]
src = root / "captures/lowline"
viewer = root / "tools/world-viewer"
out = Path(sys.argv[1])
out.mkdir(exist_ok=True, parents=True)
sp.run(
    [
        "cargo",
        "build",
        "--locked",
        "--manifest-path",
        here / "Cargo.toml",
        "--target",
        "wasm32-unknown-unknown",
        "--release",
    ],
    check=True,
)
sp.run(
    [
        "cargo",
        "build",
        "--locked",
        "--manifest-path",
        viewer / "Cargo.toml",
        "--example",
        "lowline",
    ],
    check=True,
)
files = {
    "wasm": (here / "target/wasm32-unknown-unknown/release/lowline.wasm").read_bytes()
}
for tier in ("full", "economy"):
    sp.run(
        [
            viewer / "target/debug/examples/lowline",
            "--dest",
            src / tier,
            "--quality",
            tier,
        ],
        check=True,
    )
    files[tier] = (src / tier / "plan.json").read_bytes()
    for name, color in json.loads(files[tier])["maps"]:
        img = Image.open(src / name).convert("RGBA")
        files[name] = struct.pack("<II", *img.size) + img.tobytes()
for base in ("vertices", "indices", "motion"):
    files[base] = (src / (base + ".bin")).read_bytes()
files["mix"] = (src / "location.mp3").read_bytes()
manifest = json.dumps({key: len(data) for key, data in files.items()}).encode()
with gzip.GzipFile(out / "district.bin", "wb", compresslevel=6, mtime=0) as writer:
    writer.write(struct.pack("<I", len(manifest)) + manifest)
    for block in files.values():
        writer.write(block)
for name in ("index.html", "play.js"):
    shutil.copyfile(here / name, out / name)
shutil.copyfile(viewer / "src/cinema/web.js", out / "cinema.js")
img = Image.open(src / "film/frame-0060.png").convert("RGB")
img.save(out / "street.jpg", quality=87, optimize=True)
shutil.copyfile(src / "film/lowline.mp4", out / "lowline.mp4")
shutil.copyfile(root / "docs/media/lowline-walk.mp4", out / "walk.mp4")
