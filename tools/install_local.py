"""Install the engine from this folder, a checkout or an extracted download."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import sdk as kit

HOME = Path.home()
ROOT = Path(__file__).resolve().parents[1]
WINDOWS = os.name == "nt"
MARKER = b"Gamewright managed launcher"
LOCAL = b"Gamewright local SDK"


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def manifest(folder):
    return {p.relative_to(folder).as_posix(): digest(p) for p in sorted(folder.rglob("*"))
            if p.is_file() and p != folder / "local.json"}


def verify(gw, sdk):
    env = dict(os.environ, GW_ENGINE_ROOT=str(sdk))
    env.pop("GW_INSTALLATION_ID", None)
    report = json.loads(subprocess.check_output([gw, "doctor"], env=env, cwd=sdk))
    if not report["ready"] or not Path(report["root"]).samefile(sdk):
        raise ValueError("SDK preflight failed")


def install(binary, docs=False):
    base = HOME / ".gamewright" / "local"
    cargo = HOME / ".cargo" / "bin"
    name = "gw.exe" if WINDOWS else "gw"
    # On Windows, gw.cmd serves cmd and PowerShell. Git Bash, where assistants
    # run their commands, only finds the plain one.
    names = ["gw", "gw.cmd"] if WINDOWS else ["gw"]
    for launcher in (cargo / n for n in names):
        if launcher.is_symlink() or (launcher.exists() and MARKER not in launcher.read_bytes()[:150]):
            raise ValueError(f"Leaving the existing launcher at {launcher} unchanged")
    base.mkdir(parents=True, exist_ok=True)
    cargo.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=base) as work:
        temp = Path(work) / "sdk"
        temp.mkdir()
        kit.copy_runtime(temp)
        shutil.copytree(ROOT / "tools" / "notices", temp / "tools" / "notices")
        for file in ("sdk.py", "road_package.py"):
            shutil.copyfile(ROOT / "tools" / file, temp / "tools" / file)
        if docs:
            with (temp / "api.json").open("wb") as out:
                subprocess.run([sys.executable, "-B", ROOT / "tools/api_index.py",
                                "--html", temp / "API.html"], cwd=ROOT, check=True, stdout=out)
        shutil.copy2(binary, temp / name)
        entries = manifest(temp)
        fingerprint = hashlib.sha256(json.dumps(entries, sort_keys=True).encode()).hexdigest()
        sdk = base / fingerprint
        (temp / "local.json").write_text(json.dumps(entries, indent=2))
        if not sdk.exists():
            verify(temp / name, temp)
            temp.rename(sdk)
        elif sdk.is_symlink() or manifest(sdk) != entries:
            raise ValueError(f"Modified SDK at {sdk}, leaving it unchanged")
    verify(sdk / name, sdk)
    header = MARKER.decode() + " - " + LOCAL.decode()
    texts = {}
    if WINDOWS:
        # The backslashes keep the engine's path the same from every shell.
        texts["gw"] = (f'#!/bin/sh\n# {header}\n'
                       f'export GW_ENGINE_ROOT="$USERPROFILE\\\\.gamewright\\\\local\\\\{fingerprint}"\n'
                       'unset GW_INSTALLATION_ID\nexec "$GW_ENGINE_ROOT\\\\gw.exe" "$@"\n')
        texts["gw.cmd"] = (f'@echo off\r\nrem {header}\r\nsetlocal\r\n'
                f'set "GW_ENGINE_ROOT=%USERPROFILE%\\.gamewright\\local\\{fingerprint}"\r\n'
                'set "GW_INSTALLATION_ID="\r\n"%GW_ENGINE_ROOT%\\gw.exe" %*\r\n')
    else:
        texts["gw"] = (f'#!/bin/sh\n# {header}\n'
                f'export GW_ENGINE_ROOT="$HOME/.gamewright/local/{fingerprint}"\n'
                'unset GW_INSTALLATION_ID\nexec "$GW_ENGINE_ROOT/gw" "$@"\n')
    with tempfile.TemporaryDirectory(dir=cargo) as tmp:
        for file in names:
            candidate = Path(tmp) / file
            candidate.write_bytes(texts[file].encode())
            candidate.chmod(0o700)
        for file in names:
            os.replace(Path(tmp) / file, cargo / file)
    found = shutil.which("gw")
    print(json.dumps(dict(launcher=str(cargo / names[-1]), root=str(sdk), revision=fingerprint,
                          on_path=found is not None and Path(found).parent == cargo)))


if __name__ == "__main__":
    try:
        install(Path(sys.argv[1]).resolve(strict=True), "--docs" in sys.argv[2:])
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
