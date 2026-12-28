"""Check and package a cross-built world player. Run on each target before release."""
from pathlib import Path
import argparse
import json
import subprocess
import tempfile
import zipfile

import preview_install
from starter_package import build, pack

LINUX = "x86_64-unknown-linux-gnu"
WIN = "x86_64-pc-windows-gnu"
MAC = "aarch64-apple-darwin"
LAUNCH = b"""#!/bin/sh
set -eu
cd "$(dirname "$0")"
export LD_LIBRARY_PATH="$PWD/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
chmod u+x ./play
exec ./play "$@"
"""


def architecture(blob, target):
    if target == LINUX:
        return blob[:6] == b"\x7fELF\x02\x01" and blob[18:20] == b"\x3e\0"
    if target == WIN:
        start = int.from_bytes(blob[60:64], "little")
        return blob[:2] == b"MZ" and blob[start:start+6] == b"PE\0\0\x64\x86"
    return target == MAC and blob[:8] == bytes.fromhex("cffaedfe0c000001")


def package(project, gw, binary, target, out, xlibs=None):
    files, routes, exe, meta = build(project, gw, prebuilt=binary, target=target)
    if not architecture(files[exe], target):
        raise ValueError("wrong executable architecture")
    if xlibs:
        if target != LINUX:
            raise ValueError("X11 support files need a Linux target")
        for package, lib in (("libxkbcommon-x11-0", "libxkbcommon-x11.so.0"),
                             ("libxcb-xkb1", "libxcb-xkb.so.1")):
            files["lib/" + lib] = (xlibs / "usr/lib/x86_64-linux-gnu" / lib).read_bytes()
            files["notices/" + package + ".txt"] = (xlibs / "usr/share/doc" / package / "copyright").read_bytes()
        files["play.sh"] = LAUNCH
        files["README.md"] += b"\nOn Linux use sh play.sh for bundled X11 keyboard support.\n"
    files.pop(preview_install.MANIFEST)
    files[preview_install.MANIFEST] = json.dumps({k: preview_install.digest(v) for k, v in files.items()}, sort_keys=True).encode()
    out.parent.mkdir(exist_ok=True, parents=True)
    if out.exists():
        raise ValueError("supply a new output path")
    with tempfile.TemporaryDirectory(dir=out.parent) as d:
        directory = Path(d)
        z = directory / "player.zip"
        digest = pack(files, exe, z)
        if digest != pack(files, exe, directory / "duplicate.zip"):
            raise ValueError("nonrepeatable player")
        with zipfile.ZipFile(z) as raw:
            if set(raw.namelist()) != set(files) or any(raw.read(k) != v for k, v in files.items()):
                raise ValueError("damaged package")
        executed = False
        if target == LINUX:
            active = preview_install.install(directory, z, digest)
            game = directory / "versions" / active["current"]
            command = ["sh", "play.sh"] if xlibs else ["./play"]
            for check in routes.values():
                result = json.loads(subprocess.check_output([*command, "--check", check, "frames"], cwd=game))
                if not result["passed"] or not result["frames"]:
                    raise ValueError("player route failed")
                for frame in (game / "frames").glob("*.png"):
                    frame.unlink()
                (game / "frames").rmdir()
            window = json.loads(subprocess.check_output([*command, "--window-test"], cwd=game))
            if window["presented"] < 2:
                raise ValueError("failed to present frames")
            preview_install.verify(directory, active["current"])
            executed = True
        z.rename(out)
    return {"target": target, "file": out.name, "sha256": digest, "bytes": out.stat().st_size,
            "native_tested": executed, "missing_text": meta["missing_text"]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    parser.add_argument("gw", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("target", choices=[LINUX, WIN, MAC])
    parser.add_argument("out", type=Path)
    parser.add_argument("--xlibs", type=Path)
    print(json.dumps(package(**vars(parser.parse_args()))))
