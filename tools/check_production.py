"""Exercise ordinary world graphs through native Cinema and Chrome/WebGPU."""

import argparse
import io
import json
import subprocess
from pathlib import Path

from check_cinema import HERE, fixture

BIN = HERE / "world-viewer/target/debug/examples/production"


def make(root, workshop):
    if not workshop:
        fixture(root)
    n = (root / "indices.bin").stat().st_size // 4
    camera = (
        {"eye": [0, 1.7, -2.4], "target": [0, 1.43, 0.46], "fov": 48}
        if workshop
        else {"eye": [0, 0, -2], "target": [0, 0, 0], "fov": 72}
    )
    panel = [{"id": "surface", "component": {"mesh": "set"}}]
    scene = {
        "version": 1,
        "prefabs": {"placed": panel},
        "instances": [{"id": "room", "prefab": "placed"}],
    }
    if not workshop:
        scene["instances"].append(
            {"id": "culled", "prefab": "placed", "local": {"position": [30, 0, 0]}}
        )
    else:
        panel.extend(
            [
                {
                    "id": "key",
                    "local": {"position": [1, 2.25, -0.65]},
                    "component": {"light": {"range": 6, "color": [1.2, 4.4, 5.4]}},
                },
                {
                    "id": "bench",
                    "local": {"position": [-0.25, 1.45, -0.4]},
                    "component": {"light": {"range": 3, "color": [1.0, 0.56, 0.18]}},
                },
            ]
        )
    doc = {
        "scene": scene,
        "materials": "surfaces.json" if workshop else "package.json",
        "atlas": {
            "meshes": {
                "set": {
                    "levels": [{"start": 0, "end": n}],
                    "center": [0, 0, 0],
                    "radius": -1 if workshop else 5,
                }
            }
        },
        "script": {
            "hz": 60,
            "start": "push",
            "takes": {
                "push": {
                    "ticks": 240,
                    "camera": [
                        [0, camera],
                        [
                            240,
                            dict(
                                camera,
                                eye=[0.1, 1.5, -1.32] if workshop else [0.3, 0, -2],
                            ),
                        ],
                    ],
                }
            },
        },
    }
    path = root / "production.json"
    path.write_text(json.dumps(doc, indent=2))
    return path


def web(output):
    import numpy as np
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
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.route(
            "http://localhost/",
            lambda r: r.fulfill(
                content_type="text/html",
                body='<body style="margin:0"><canvas></canvas></body>',
            ),
        )
        for name in ["cinema.js", "scene.bin", "frame.bin", "packet.json"]:
            page.route(
                "http://localhost/" + name,
                lambda r, request, path=output / name: r.fulfill(
                    path=path,
                    content_type="text/javascript"
                    if path.suffix == ".js"
                    else "application/octet-stream",
                ),
            )
        page.goto("http://localhost/")
        page.evaluate("""async () => {
            const {cinema,unpackCinema}=await import("/cinema.js");
            const load=async url=>(await fetch(url)).arrayBuffer();
            const {files,uniformBytes}=unpackCinema(await load("/scene.bin"));
            const bytes=new Uint8Array(await load("/frame.bin"));
            const packet=await (await fetch("/packet.json")).json();
            const start=await cinema(document.querySelector("canvas"),files,"full",uniformBytes,msg=>{throw Error(msg)});
            window.live=await start(bytes,packet);
            window.empty=()=>window.live.render(bytes,{...packet,instances:[],batches:[]});
        }""")
        native = np.asarray(
            Image.open(output / "frame-0000.png").convert("RGB"), dtype=float
        )

        def shot():
            page.wait_for_timeout(150)
            return np.asarray(
                Image.open(io.BytesIO(page.screenshot())).convert("RGB"), dtype=float
            )

        browser = shot()
        delta = np.abs(native - browser).mean()
        print("Native vs Chrome RGB MAE", delta)
        assert delta < 2.5 and native.std() > 10, (delta, native.std(), errors)
        page.evaluate("window.empty()")
        assert np.abs(shot() - browser).mean() > 10
        assert not errors, errors
        chrome.close()


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--web", action="store_true")
    p.add_argument("--workshop", type=Path)
    a = p.parse_args()
    root = a.workshop or Path("captures/production-test")
    root.mkdir(parents=True, exist_ok=True)
    path = make(root, bool(a.workshop))
    output = root / "inspection"
    args = [BIN, path, "--frames", "63" if a.workshop else "5", "--output", output]
    if a.web:
        args.append("--web")
    subprocess.run(args, check=True)
    if a.web:
        web(output)
    if not a.workshop:
        subprocess.run(
            [
                BIN,
                path,
                "--frames",
                "5",
                "--baseline",
                output,
                "--output",
                root / "repeat",
            ],
            check=True,
        )
