"""Render an offline PNG versus DDS comparison using the engine's compass recipe."""
import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
import tempfile


def render(folder, binaries, width):
    suffix = ".exe" if os.name == "nt" else ""
    subprocess.run([binaries / "examples" / ("decal_maps" + suffix), folder], check=True)
    maps = {}
    for name, role in [("face", "colour"), ("normal", "normal"), ("orm", "orm"), ("glow", "colour")]:
        path = folder / (name + ".dds")
        maps[name] = json.loads(subprocess.check_output([
            binaries / ("texture" + suffix), folder / (name + ".png"), path, "--usage", role
        ]))
        if maps[name]["file_bytes"] != path.stat().st_size or not maps[name]["block_aligned"]:
            raise ValueError(f"unexpected DDS size for {name}")
    vfx = binaries / ("vfx" + suffix)
    recipe = folder / "compass.json"

    def bindings(ext, **replace):
        args = []
        for name in maps:
            flag = "--image" if name in ("face", "glow") else "--data-map"
            path = folder / (replace.get(name, name) + "." + ext)
            args.extend([flag, f"{name}={path}"])
        return args

    check = [vfx, "--check", recipe]
    subprocess.run(check + bindings("dds"), check=True)
    for name, wrong in [("face", "normal"), ("normal", "face")]:
        invalid = bindings("dds", **{name: wrong})
        result = subprocess.run(check + invalid, capture_output=True)
        if not result.returncode or f"wrong DDS colour space for {name}".encode() not in result.stderr:
            raise ValueError(f"expected a colour space error for {name}, got {result.stderr!r}")
    for ext in ["png", "dds"]:
        output = folder / ("compass-" + ext + ".png")
        subprocess.run([vfx, recipe, output, "--width", str(width), *bindings(ext)], check=True)
    return maps


def report(folder, maps):
    raw = sum(m["rgba_bytes"] for m in maps.values())
    blocks = sum(m["block_bytes"] for m in maps.values())
    levels, = {m["mips"] for m in maps.values()}
    page = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
    for ext in ["png", "dds"]:
        data = (folder / ("compass-" + ext + ".png")).read_bytes()
        page = page.replace("@" + ext.upper() + "@", base64.b64encode(data).decode("ascii"))
    return (page.replace("@RAW@", f"{raw / 2**20:.2f}").replace("@BC@", f"{blocks / 2**20:.2f}")
            .replace("@SAVING@", f"{100 * (1 - blocks / raw):.2f}").replace("@LEVELS@", str(levels)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new, self-contained HTML file")
    parser.add_argument("--bin-dir", type=Path, help="directory containing the prebuilt texture and vfx tools")
    parser.add_argument("--width", type=int, default=1600, help="render width in pixels, 512 to 3840")
    args = parser.parse_args()
    if not 512 <= args.width <= 3840:
        parser.error("width must be in 512..3840")
    if args.output.exists():
        parser.error("choose a new output path")
    root = Path(__file__).resolve().parents[1]
    view = root / "tools/world-viewer"
    binaries = args.bin_dir
    if binaries is None:
        subprocess.run(["cargo", "build", "--locked", "--manifest-path", view / "Cargo.toml",
                        "--bin", "texture", "--bin", "vfx", "--example", "decal_maps"], check=True)
        binaries = Path(os.environ.get("CARGO_TARGET_DIR", view / "target")) / "debug"
    with tempfile.TemporaryDirectory() as work:
        folder = Path(work)
        maps = render(folder, binaries.resolve(), args.width)
        page = report(folder, maps)
    with args.output.open("x", encoding="utf-8") as out:
        out.write(page)
    print(json.dumps(maps, indent=2))


if __name__ == "__main__":
    main()
