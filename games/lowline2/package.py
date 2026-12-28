"""Build the standalone viewer or a streaming copy for gamewright.app."""

import argparse
import base64
import gzip
import struct
from pathlib import Path
from subprocess import run

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument(
    "--site", action="store_true", help="Write only public assets to site/public"
)
args = parser.parse_args()
here = Path(__file__).resolve().parent
root = here.parents[1]
assets = root / "captures/lowline2"
runtime = root / "tools/world-viewer/src/cinema/web.js"
template = (here / "viewer.html").read_text()
scene = (assets / "scene.bin").read_bytes()
poses = (assets / "poses.bin").read_bytes()
# The inspector can edit fields of the Cinema packet in crates/spatial/src/cinema.rs.
stride = struct.unpack_from("<I", scene, 4)[0]
if stride != 3600 * 4 or len(poses) != 51 * 30 * stride:
    raise ValueError("Expected the full 30 fps Lowline II track and 3600-float layout")


def encode(data):
    return base64.b64encode(data).decode("ascii")


page = template.replace("/* RUNTIME */", runtime.read_text().replace("export ", ""))
page = page.replace("/* INSPECT */", (here / "inspect.js").read_text())
film = (assets / "Lowline-II-720p.mp4").read_bytes()
if b"moov" not in film[:4096]:
    raise ValueError("Missing fast-start film. Run finish.sh first.")

blocks = {
    "sceneData": gzip.compress(scene, compresslevel=3, mtime=0),
    "motionData": gzip.compress(poses, compresslevel=3, mtime=0),
}
if args.site:
    public = root / "site/public"
    dest = public / "lowline2"
    dest.mkdir(exist_ok=True)
    target = dest / "index.html"
    for name, data in blocks.items():
        (dest / f"{name}.bin").write_bytes(data)
    (public / "media/lowline2.mp4").write_bytes(film)
    for source, poster in [
        ("view-3030.png", public / "media/lowline2.webp"),
        ("view-0204.png", dest / "workshop.webp"),
    ]:
        run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-y",
                "-i",
                assets / source,
                "-vf",
                "scale=1280:-2:flags=lanczos",
                "-frames:v",
                "1",
                "-quality",
                "90",
                poster,
            ],
            check=True,
        )
    page = page.replace("@POSTER@", "workshop.webp").replace("<!-- MEDIA -->", "")
    page = page.replace("<!-- BRAND -->", '<a href="../#demos">← Gamewright</a>')
    page = page.replace(
        "<!-- SITE_META -->",
        """<link rel="icon" href="../mark.svg">
<meta name="description" content="Watch Lowline II and explore Vesper Optics. Orbit the assembly rig and inspect the lighting, materials and effects in WebGPU.">
<meta property="og:title" content="Lowline II · Second Sight — Gamewright">
<meta property="og:image" content="https://gamewright.app/media/lowline2.webp">""",
    )
else:
    target = assets / "Lowline-II.html"
    page = page.replace("<!-- SITE_META -->", "").replace(
        "<!-- BRAND -->", "<small>Gamewright &nbsp; / &nbsp; Cinema</small>"
    )
    page = page.replace(
        "@POSTER@",
        "data:image/jpeg;base64," + encode((assets / "shop.jpg").read_bytes()),
    )
    media = "\n".join(
        f'<script type="application/octet-stream" id="{name}">{encode(data)}</script>'
        for name, data in {"videoData": film, **blocks}.items()
    )
    page = page.replace("<!-- MEDIA -->", media)
target.write_text(page)
print(target, target.stat().st_size, "bytes")
