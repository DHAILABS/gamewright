#!/usr/bin/env python3
"""Verify and execute the locally built Room ZIP on the current desktop OS."""
import argparse
import hashlib
import json
import os
import platform
from pathlib import Path
import subprocess
import tempfile
import zipfile


def qualify(folder, name):
    windows = platform.system() == "Windows"
    suffix = "windows" if windows else "linux"
    archive = folder / f"{name}-{suffix}.zip"
    executable = "play.exe" if windows else "play"
    target = "windows-x86_64" if windows else "linux-" + platform.machine()
    with tempfile.TemporaryDirectory() as work:
        cwd = Path(work).resolve()
        with zipfile.ZipFile(archive) as z:
            meta = json.loads(z.read("package.json"))
            if meta["target"] != target or meta["game"] != "lantern-archive":
                raise ValueError("wrong game or platform")
            if sorted(z.namelist()) != sorted(["package.json", *meta["files"]]):
                raise ValueError("unexpected package contents")
            for key, row in meta["files"].items():
                path = (cwd / key).resolve()
                if not path.is_relative_to(cwd) or path == cwd or path.exists():
                    raise ValueError(f"invalid file {key}")
                path.parent.mkdir(exist_ok=True, parents=True)
                content = z.read(key)
                if len(content) != row["size"] or hashlib.sha256(content).hexdigest() != row["sha256"]:
                    raise ValueError(f"mismatch for {key}")
                path.write_bytes(content)
        program = cwd / executable
        if not windows:
            program.chmod(0o755)
        env = {k: v for k, v in os.environ.items() if not k.startswith("GW_")}
        args = [str(program), "--headless", "--demo", "--out", "demo"]
        image = "final.png"
        result = subprocess.run(args, cwd=cwd, env=env, check=True, timeout=180, stdout=subprocess.PIPE)
        record = json.loads(result.stdout)
        if not record.get("completed"):
            raise ValueError(f"{name} did not complete")
        pixels = (cwd / "demo" / image).read_bytes()
        if not pixels.startswith(b"\x89PNG\r\n\x1a\n"):
            raise ValueError(f"{name} missing capture")
        return dict(game=name, target=target, version=meta["version"], complete=True,
                    executable_sha256=meta["files"][executable]["sha256"],
                    screenshot_sha256=hashlib.sha256(pixels).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="trusted package output directory")
    args = parser.parse_args()
    if platform.system() not in ("Windows", "Linux"):
        parser.error("requires Windows or Linux")
    print(json.dumps([qualify(args.folder, name) for name in ("room",)], indent=2))
