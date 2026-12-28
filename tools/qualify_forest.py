"""Generate a game, build it, and verify a reproducible standalone package."""
import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
VIEW = ROOT / "tools/world-viewer"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def package(game, executable, filename, play):
    files = {
        play: executable.read_bytes(),
        "README.md": (game / "README.md").read_bytes(),
        "route.json": (game / "route.json").read_bytes(),
        "NotoSans.txt": (ROOT / "games/room/font/LICENSE").read_bytes(),
        "NotoOther.txt": (VIEW / "src/font/LICENSE").read_bytes(),
    }
    hashes = {name: digest(data) for name, data in files.items()}
    files["sha256.json"] = json.dumps(hashes, indent=2, sort_keys=True).encode()
    with zipfile.ZipFile(filename, "w") as archive:
        for name, data in sorted(files.items()):
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.external_attr = (0o100755 if name == play else 0o100644) << 16
            archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=3)
    return digest(filename.read_bytes())


def qualify(work, render, window):
    env = dict(os.environ, GW_ENGINE_ROOT=str(ROOT))
    env.pop("CARGO_TARGET_DIR", None)
    suffix = ".exe" if os.name == "nt" else ""
    system = platform.system().lower() + "-" + platform.machine().lower()
    name = "hollow-bell"
    out = ROOT / "captures/builds"
    out.mkdir(parents=True, exist_ok=True)
    game = work / name
    gw = ROOT / "target/debug" / ("gw" + suffix)
    subprocess.run(["cargo", "build", "--locked", "-p", "gw"], cwd=ROOT, env=env, check=True)
    new = [gw, "new", "--3d", game]
    subprocess.run(new, cwd=work, env=env, check=True)
    project = json.loads(subprocess.check_output([gw, "project", game], cwd=work, env=env))
    if project["project"]["host"] != "forest" or project["checks"]["dawn"]["ticks"] != 618:
        raise ValueError("incorrect project description")
    if subprocess.run(new, cwd=work, env=env, capture_output=True).returncode == 0:
        raise ValueError("accepted an existing destination")
    env["CARGO_TARGET_DIR"] = str(VIEW / "target")
    for args in [["test"], ["build", "--locked"]]:
        subprocess.run(["cargo", *args], cwd=game, env=env, check=True)
    play = "play" + suffix
    exe = VIEW / "target/debug" / ("gw-" + name + suffix)
    archive = out / f"{name}-{system}.zip"
    fingerprint = package(game, exe, archive, play)
    if package(game, exe, work / "repeat.zip", play) != fingerprint:
        raise ValueError("archive changed on repack")
    unpack = work / "unpacked"
    with zipfile.ZipFile(archive) as zipped:
        zipped.extractall(unpack)
    for path, expected in json.loads((unpack / "sha256.json").read_bytes()).items():
        if digest((unpack / path).read_bytes()) != expected:
            raise ValueError(f"damaged entry {path}")
    shutil.rmtree(game)
    binary = unpack / play
    binary.chmod(0o755)
    route = json.loads((unpack / "route.json").read_bytes())
    route["frames"][1]["expect"]["/stage"] = 99
    (unpack / "bad.json").write_text(json.dumps(route))
    mismatch = subprocess.run([binary, "--check", "bad.json"], cwd=unpack, capture_output=True)
    if not mismatch.returncode or json.loads(mismatch.stdout)["path"] != "/stage" or json.loads(mismatch.stdout)["tick"] != 60:
        raise ValueError("missing route diagnostics")
    data = json.loads(subprocess.check_output([binary, "--check", "route.json"], cwd=unpack))
    states = data["frames"]
    if not data["passed"] or len(states) != 8 or not states[-1]["state"]["complete"] or not any(
            f["state"]["bridge"] and f["state"]["carried"] for f in states):
        raise ValueError("failed to reach dawn via the moving bridge")
    report = dict(system=system, archive=archive.name, sha256=fingerprint, frames=0,
                  ticks=states[-1]["tick"], window=False, complete=True)
    archive.with_suffix(".json").write_text(json.dumps(report, indent=2) + "\n")
    print("Extracted CPU route passed", report, flush=True)
    if render:
        pictures = json.loads(subprocess.check_output(
            [binary, "--check", "route.json", "frames"], cwd=unpack, timeout=900))
        if pictures != data:
            raise ValueError("graphics changed gameplay observations")
    screens = list((unpack / "frames").glob("*.png"))
    if render and (len(screens) != 8 or len({digest(p.read_bytes()) for p in screens}) != 8
                   or any(p.read_bytes()[:8] != b"\x89PNG\r\n\x1a\n" for p in screens)):
        raise ValueError("expected eight distinct PNGs")
    if window:
        subprocess.run([binary, "--quality", "low", "--smoke-window"], cwd=unpack, check=True, timeout=120)
    report.update(frames=len(screens), window=window)
    text = json.dumps(report, indent=2)
    archive.with_suffix(".json").write_text(text + "\n")
    print(text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--render", action="store_true")
    parser.add_argument("--window", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        qualify(Path(folder), args.render, args.window)
