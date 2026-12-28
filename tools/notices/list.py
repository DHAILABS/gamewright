"""Write THIRD-PARTY.md from the lockfiles and the bundled files' own notices.

    python3 tools/notices/list.py

Uses the packages Cargo has already downloaded. Run `cargo fetch --locked` in a
project first if one is missing.
"""
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[2]
PROJECTS = [".", "tools/world-viewer", "tools/design", "tools/native-ui", "games/kingdom", "games/long-road",
            "games/lowline", "games/solstice", "crates/devices", "crates/media", "crates/web", "examples/crossing",
            "meshwright"]
HEAD = """# Parts made by others

Gamewright's own licence is in [LICENSE.md](LICENSE.md). The parts below come from other people and keep their own licences.

## In this repository

| Part | Where | From | Licence |
| --- | --- | --- | --- |
| wgpu-hal 24.0.4, changed as [its notes](third_party/wgpu-hal/GAMEWRIGHT.md) say | `third_party/wgpu-hal` | [gfx-rs/wgpu](https://github.com/gfx-rs/wgpu) | [MIT](third_party/wgpu-hal/LICENSE.MIT) or [Apache 2.0](third_party/wgpu-hal/LICENSE.APACHE) |
| Noto Sans | `games/room/font` | [Google Noto fonts](https://github.com/googlei18n/noto-fonts) | [SIL Open Font License 1.1](games/room/font/LICENSE) |
| Noto Sans Arabic, Devanagari and Hebrew | `tools/world-viewer/src/font` | [Google Noto fonts](https://github.com/googlei18n/noto-fonts) | [SIL Open Font License 1.1](tools/world-viewer/src/font/LICENSE) |
| Inter | `tools/engine-guide`, and inside the comparison page | [Rasmus Andersson](https://rsms.me/inter/) | [SIL Open Font License 1.1](tools/engine-guide/Inter-license.txt) |
| Concrete and wood pictures | `games/room/materials` | [Poly Haven](games/room/materials/README.md) | CC0 |
| Grass, rock and cobble pictures | `examples/ground` | [ambientCG and Poly Haven](examples/ground/README.md) | CC0 |
| Walk and run movements, adapted | `crates/gw/templates/world/stride.json` | [DeepMimic](https://github.com/xbpeng/DeepMimic) by Xue Bin Peng | [MIT](crates/gw/templates/world/motion-license.txt) |
| MaterialX definitions | `tools/world-viewer/src/materialx` | [Academy Software Foundation](https://github.com/AcademySoftwareFoundation/MaterialX) | [Apache 2.0](tools/world-viewer/src/materialx/MaterialX-LICENSE.txt) |
| Body shapes and face expressions, as measured tables | `meshwright/crates/meshwright-core/data` | [MakeHuman](https://github.com/makehumancommunity/makehuman) and its community | CC0 |
| Godot logo | `tools/engine-guide/godot.svg`, and inside the comparison page | [Godot Engine](https://github.com/godotengine/godot/blob/master/misc/logo/LICENSE.txt) | CC BY 4.0, by Andrea Calabró |
| Unity mark | `tools/engine-guide/unity.svg`, and inside the comparison page | [Simple Icons](https://simpleicons.org/?q=unity) | A trademark of Unity Technologies, shown only to name their engine |

The spoken line in the world starter and the two test tones are made by [tools/make_sounds.py](tools/make_sounds.py), the line with the eSpeak NG speech program, which isn't included. The other models, pictures, sounds and films here were made for Gamewright.

The pictures in `meshwright/examples/textures` and `meshwright/tests/assets` were made with an image model for Meshwright.

## Python packages

`gw model setup` downloads the [MCP Python SDK](https://github.com/modelcontextprotocol/python-sdk) (MIT) and the packages it needs. They are listed in [meshwright/uv.lock](meshwright/uv.lock).

## Rust packages

Cargo downloads these when you build. A game contains only the ones it uses. The texts some packages leave out are in [tools/notices](tools/notices).

| Package | Version | Licence |
| --- | --- | --- |
"""


def main():
    found = {}
    for project in PROJECTS:
        data = subprocess.check_output(
            ["cargo", "metadata", "--locked", "--offline", "--format-version", "1"], cwd=ROOT / project)
        for package in json.loads(data)["packages"]:
            if package["source"]:
                licence = package["license"] or f'see {package["license_file"]} in the package'
                found[package["name"], package["version"]] = (licence, package["repository"])
    rows = []
    for (name, version), (licence, url) in sorted(found.items()):
        rows.append(f"| {f'[{name}]({url})' if url else name} | {version} | {licence.replace('/', ' or ') if ' ' not in licence else licence} |")
    (ROOT / "THIRD-PARTY.md").write_text(HEAD + "\n".join(rows) + "\n")
    print(len(rows), "packages")


if __name__ == "__main__":
    main()
