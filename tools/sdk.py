"""The engine files that `gw install` keeps for projects, and the ZIP for download."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess

VERSION = "0.3.0"

ROOT = Path(__file__).resolve().parents[1]
VIEW = "tools/world-viewer"
CRATES = {"play", "assets", "audio", "cases", "gamewright", "gw", "physics", "replica", "scene", "spatial", "tiles"}


def include(name):
    parts = name.split("/")
    if name == VIEW + "/examples/tavern.rs" or name == "crates/spatial/src/splat.wgsl":
        return True
    if name.startswith("games/tavern/"):
        return name.endswith((".rs", ".wgsl", ".json"))
    if name.startswith("meshwright/"):
        return not name.startswith(("meshwright/tests/", "meshwright/docs/", "meshwright/tools/"))
    if name in {"LICENSE.md", "THIRD-PARTY.md"} or name.startswith(("third_party/", VIEW + "/assets/")):
        return True
    if name.startswith("examples/materialx/"):
        return name.endswith((".mtlx", ".json"))
    if name.startswith("tools/android/"):
        return name.endswith((".java", ".xml"))
    if name in {"tools/android_package.py", "tools/test_android.py"}:
        return True
    if name.startswith("crates/gw/src/web/"):
        return name.endswith((".html", ".js", ".css"))
    if name.startswith("crates/web/"):
        return name.endswith((".rs", ".vert", ".frag", "/Cargo.toml", "/Cargo.lock", "/.gitignore"))
    if name.startswith(VIEW + "/examples/tide/"):
        return name.endswith((".rs", ".json", ".glb"))
    if name in {"crates/gw/src/import_model.py", "tools/tide_relic.py", "tools/test_model_import.py", "tools/test_web.mjs"}:
        return True
    if name.startswith(("games/long-road/", "games/kingdom/", "crates/devices/", "crates/media/")):
        return name.endswith((".rs", ".toml", ".lock", ".json", ".md", ".wav", ".wgsl", ".mp3", ".flac", ".ogg", ".txt", ".csv"))
    if name in {"Cargo.toml", "Cargo.lock", "games/room/instances.json",
                "games/room/font/LICENSE", "games/room/font/NotoSans-Bold.ttf",
                "examples/cottage.json", "examples/joints.json", "tools/api_index.py", "tools/sdk/api.html",
                "tools/starter_package.py", "tools/preview_install.py", "tools/native_targets.json",
                VIEW + "/Cargo.toml", VIEW + "/Cargo.lock",
                "games/settlement/Cargo.toml", "games/settlement/src/lib.rs"}:
        return True
    if name.startswith(VIEW + "/src/"):
        return parts[3] not in {"main.rs", "bin"} and (
            name.endswith((".rs", ".wgsl", ".json", ".ttf", ".js", "/LICENSE", "/brand.png")))
    if len(parts) >= 3 and parts[0] == "crates" and parts[1] in CRATES:
        return (parts[2] == "Cargo.toml" or parts[2] in {"src", "examples"} and name.endswith((".rs", ".wgsl"))
                or name.startswith(("crates/gw/templates/stage/", "crates/gw/templates/world/", "crates/gw/templates/arcade/", "crates/gw/templates/forest/", "crates/gw/templates/web/")))
    return False


def sources():
    """Tracked files in a checkout, or every file of an extracted download."""
    if (ROOT / ".git").exists():
        return subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode().split("\0")
    found = []
    for folder, below, files in os.walk(ROOT):
        below[:] = [n for n in below if n not in {"target", "captures", ".gw", ".venv", "__pycache__"}]
        found += [(Path(folder) / n).relative_to(ROOT).as_posix() for n in files]
    return found


def copy_runtime(root):
    paths = sources()
    for name in sorted(filter(include, paths)):
        src = ROOT / name
        if src.is_symlink() or not src.resolve().is_relative_to(ROOT):
            raise ValueError(name)
        dest = root / name
        dest.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(src, dest)
    shutil.copyfile(ROOT / "README.md", root / "README.md")
    # Remove the reference-only workspace, sample binaries and their dependencies.
    for name, tokens in {
        "Cargo.toml": [', "games/room"'],
        VIEW + "/Cargo.toml": ['default-run = "world-viewer"', 'gw-room = { path = "../../games/room" }'],
    }.items():
        path = root / name
        text = path.read_text()
        for token in tokens:
            if text.count(token) != 1:
                raise ValueError(f"review SDK dependency selection for {name}")
            text = text.replace(token, "")
        path.write_text(text, newline="\n")
    # The fixture test at the end uses art which is intentionally outside this SDK.
    path = root / VIEW / "src/materials/filter.rs"
    code, marker, test = path.read_text().partition("#[test]\nfn authored_albedo_preserves_light_at_distance()")
    if not marker or "\nfn " in test or "\npub " in test:
        raise ValueError("review external material fixture")
    path.write_text(code.rstrip() + "\n", newline="\n")


def main():
    """Write the download: this commit's files, one ZIP for every system."""
    parser = argparse.ArgumentParser(description=main.__doc__)
    parser.add_argument("output", type=Path, nargs="?",
                        default=ROOT / "captures/builds" / f"gamewright-{VERSION}.zip")
    out = parser.parse_args().output.resolve()
    if subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT):
        raise SystemExit("commit your changes first")
    out.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["git", "archive", "--format=zip", f"--prefix=gamewright-{VERSION}/",
                    "-o", out, "HEAD"], cwd=ROOT, check=True)
    data = out.read_bytes()
    print(json.dumps(dict(version=VERSION, output=str(out), bytes=len(data),
                          sha256=hashlib.sha256(data).hexdigest())))


if __name__ == "__main__":
    main()
