"""Portable pixel assertions and GPU pass timings. No game or external assets required."""

import argparse
import io
import json
import struct
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
SHADER = HERE / "world-viewer/target/debug/shader"
WEB = HERE / "world-viewer/src/cinema/web.js"


def packet(frame, *, materials=False):
    # A perspective transform with clip.w = z + 2 isolates the
    # material response. Keep the scene at a fixed time for timing comparisons.
    identity = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
    vp = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1, 0, 0, 0, 2]
    pose = vp + [0, 0, -2, frame / 60] + identity * 96
    data = pose * 2 + identity + [1, 0, 0, 0, 0, 1, 0, 0]
    data += [1 / 60, int(frame > 0), 0, 0]
    data += [1, 1, 0, 0] if materials else [0] * 4
    data += [0] * 4
    data += [3, 0, 1, 1] + [0] * (4 + 16 * 8 + 16 * 4)
    data += [0, 1, 0, 0, 1, 1, 1, 0, 0.12, 0.28, 0.46, 0]
    data += [0] * (4 + 4 + 4 + 4 + 8 * 28)
    return struct.pack(f"<{len(data)}f", *data)


def geometry(root, panels):
    vertices = bytearray()
    indices = []
    for slot, left, right, z in panels:
        start = len(vertices) // 68
        for x, y in [(left, -1), (right, -1), (right, 1), (left, 1)]:
            vertices.extend(
                struct.pack(
                    "<15f8B",
                    x * (2 + z),
                    y * (2 + z),
                    z,
                    0,
                    0,
                    -1,
                    x,
                    y,
                    1,
                    1,
                    1,
                    slot,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    255,
                    0,
                    0,
                    0,
                )
            )
        indices.extend(start + i for i in (0, 1, 2, 0, 2, 3))
    (root / "vertices.bin").write_bytes(vertices)
    (root / "indices.bin").write_bytes(struct.pack(f"<{len(indices)}I", *indices))


def fixture(root):
    geometry(root, [(0, -1, 1, 0.8), (1, -0.5, 1, 0.5), (2, -1, -0.1, 0.2)])
    (root / "frames.bin").write_bytes(b"".join(packet(i) for i in range(120)))

    def emitter(color):
        return {
            "nodes": {
                "s": {
                    "op": "gltf_pbr",
                    "type": "surfaceshader",
                    "base_color": [0.0, 0.0, 0.0],
                    "emissive": color,
                }
            }
        }

    recipe = {
        "graphs": {
            "lit": emitter([0.83, 0.83, 0.83]),
            "front": emitter([0.01, 0.85, 0.02]),
        },
        "materials": {
            "lit": {"base": {"graph": "lit"}},
            "liquid": {"medium": "wine"},
            "front": {"base": {"graph": "front"}},
        },
        "slots": ["lit", "liquid", "front"],
    }
    (root / "package.json").write_text(json.dumps(recipe))


def run(root, *args):
    return json.loads(subprocess.check_output([SHADER, *args], cwd=root))


def browser(root):
    from PIL import Image
    from playwright.sync_api import sync_playwright

    with sync_playwright() as api:
        chrome = api.chromium.launch(
            channel="chrome",
            args=[
                "--enable-unsafe-webgpu",
                "--ignore-gpu-blocklist",
                "--enable-features=Vulkan",
                "--use-angle=vulkan",
                "--use-vulkan=native",
            ],
        )
        page = chrome.new_page(viewport={"width": 1280, "height": 720})
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.route(
            "http://localhost/**",
            lambda r: r.fulfill(
                content_type="text/html",
                body='<body style="margin:0"><canvas></canvas>',
            ),
        )
        page.goto("http://localhost/")
        page.route(
            "http://localhost/cinema.js",
            lambda r: r.fulfill(content_type="text/javascript", path=WEB),
        )
        # Browser checks use a real sRGB texture. The native timing fixture
        # stays procedural so profiling does not require a Python image library.
        spec = json.loads((root / "package.json").read_text())
        front = spec["graphs"]["front"]["nodes"]
        front["tex"] = {"op": "image", "type": "color3", "file": "green.png"}
        front["s"]["emissive"] = "@tex"
        Image.new("RGB", (3, 2), (23, 237, 39)).save(root / "green.png")
        # Put green.png in the last of 12 bindings. This crosses the range
        # reserved for the camera, mirror, shadow and temporal render targets.
        for i in range(11):
            name = f"a{i:02d}"
            file = f"{name}.png"
            Image.new("RGB", (1, 1), (255, i, 0)).save(root / file)
            spec["graphs"][name] = {
                "nodes": {"t": {"op": "image", "type": "color3", "file": file}}
            }
            spec["materials"][name] = {"base": {"graph": name}}
            spec["slots"].append(name)
        (root / "mapped.json").write_text(json.dumps(spec))
        library = HERE.parent / "examples/materialx/surfaces.json"
        (root / "library.json").write_bytes(library.read_bytes())
        slots = json.loads(library.read_bytes())["slots"]
        count = len(slots)
        for scene in ("mapped", "library"):
            if scene == "library":
                # Each slot shades a visible strip. The camera sees the sky
                # through the transparent surfaces in the second half.
                geometry(
                    root,
                    [
                        (i, 2 * i / count - 1, 2 * (i + 1) / count - 1, 0.2)
                        for i in range(count)
                    ],
                )
            dest = root / f"{scene}.bin"
            report = run(root, "package", scene + ".json", "--web", dest)
            assert report["web_bytes"] == dest.stat().st_size
            if scene == "mapped":
                assert (
                    len(report["maps"]) == 12 and report["maps"][11][0] == "green.png"
                )
            page.route(
                "http://localhost/" + dest.name,
                lambda r, _request, path=dest: r.fulfill(
                    content_type="application/octet-stream", path=path
                ),
            )
        for scene, tier in (
            ("mapped", "full"),
            ("mapped", "economy"),
            ("library", "full"),
            ("library", "economy"),
        ):
            page.evaluate(
                """async ([scene,tier,frame])=>{
                const {cinema,unpackCinema}=await import('/cinema.js');
                const bytes=await (await fetch('/'+scene+'.bin')).arrayBuffer();
                const {files,uniformBytes}=unpackCinema(bytes);
                let rejected=false;
                try {unpackCinema(bytes.slice(0,-1));} catch {rejected=true;}
                if(!rejected)throw Error("Accepted a truncated bundle");
                const canvas=document.createElement('canvas');
                document.body.replaceChildren(canvas);
                const start=await cinema(canvas,files,tier,uniformBytes,msg=>{window.fail=msg});
                const params=new Uint8Array(frame);
                const live=await start(params);
                await live.render(params);
            }""",
                [scene, tier, list(packet(0, materials=scene == "library"))],
            )
            image = Image.open(io.BytesIO(page.locator("canvas").screenshot())).convert(
                "RGB"
            )

            def pixel(x, image=image):
                return image.getpixel((round(image.width * x), image.height // 2))

            front, behind = pixel(0.35), pixel(0.68)
            assert not errors and not page.evaluate("window.fail"), (
                errors,
                page.evaluate("window.fail"),
            )
            if scene == "library":
                colors = [pixel((i + 0.5) / count) for i in range(count)]
                assert all(max(rgb) > 0 for rgb in colors), dict(zip(slots, colors))
                assert len(set(colors)) >= 10, colors
                print(tier, count, "preset samples", dict(zip(slots, colors)))
                continue
            assert front[1] > front[0] + 90 and behind[0] > behind[1] + 60, (
                tier,
                front,
                behind,
            )
            print(tier, "occluder", front, "transmitted", behind)
        chrome.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--web", action="store_true", help="Also run Chrome WebGPU pixel checks"
    )
    parser.add_argument("--save", type=Path, help="Write native GPU timing JSON")
    args = parser.parse_args()
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        fixture(root)
        report = run(root, "profile", "package.json", "--frames", "frames.bin")
        report["workload"] = (
            "Three overlapping quads, two opaque materials, one refractive surface"
        )
        print(json.dumps(report, indent=2))
        if args.save:
            args.save.write_text(json.dumps(report, indent=2) + "\n")
        if args.web:
            browser(root)
