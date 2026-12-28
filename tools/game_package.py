#!/usr/bin/env python3
"""Build reproducible Linux and Windows game archives and manage Linux installs."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import sys
import tempfile
import zipfile

LIMIT = 4 * 1024**3
NAME = r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,99}"
DIGEST = r"[a-f0-9]{64}"
MANIFEST = "package.json"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def encode(obj):
    return (json.dumps(obj, sort_keys=True, separators=(",", ":")) + "\n").encode()


def entries(names, executable="play"):
    names = list(names)
    require(0 < len(names) <= 4096 and len(names) == len(set(names)), "invalid or duplicate files")
    require(executable in names, f"missing {executable}")
    for name in names:
        parts = name.split("/")
        require(len(parts) <= 16 and all(re.fullmatch(NAME, part) for part in parts),
                f"invalid destination {name!r}")
        require(parts[0] != MANIFEST, "reserved package name")
        require(not any("/".join(parts[:i]) in names for i in range(1, len(parts))),
                f"conflicting path {name}")
    return sorted(names)


def fingerprint(path):
    with path.open("rb") as f:
        return {"size": os.fstat(f.fileno()).st_size,
                "sha256": hashlib.file_digest(f, "sha256").hexdigest()}


def validate(meta, windows=False):
    require(set(meta) == {"format", "game", "version", "target", "files"} and meta["format"] == 1,
            "unsupported package format")
    for key in ("game", "version"):
        require(re.fullmatch(NAME, meta[key]), f"invalid {key}")
    if windows:
        require(meta["target"] == "windows-x86_64", "unsupported Windows target")
    else:
        require(sys.platform == "linux" and meta["target"] == "linux-" + platform.machine(),
                "package does not match this Linux host")
    files = meta["files"]
    require(isinstance(files, dict), "invalid file table")
    for name in entries(files, "play.exe" if windows else "play"):
        row = files[name]
        require(set(row) == {"size", "sha256"} and type(row["size"]) is int and
                row["size"] >= 0 and re.fullmatch(DIGEST, row["sha256"]), f"invalid entry {name}")
    require(sum(row["size"] for row in files.values()) <= LIMIT, "package exceeds 4 GiB")
    require(len(encode(meta)) <= 2**20, "manifest exceeds 1 MiB")
    return hashlib.sha256(encode(meta)).hexdigest()


def build(spec, binary, output, windows=False):
    meta = json.loads(spec.read_bytes())
    require(set(meta) == {"format", "game", "version", "files"}, "invalid project specification")
    sources = {name: spec.parent / path for name, path in meta["files"].items()}
    executable = "play.exe" if windows else "play"
    require(executable not in sources, f"{executable} is reserved for the executable")
    sources[executable] = binary
    if windows:
        with binary.open("rb") as src:
            header = src.read(64)
            require(len(header) == 64 and header[:2] == b"MZ", "expected Windows executable")
            src.seek(int.from_bytes(header[60:], "little"))
            require(src.read(6) == b"PE\0\0\x64\x86", "expected x86-64 PE")
        reserved = {"CON", "PRN", "AUX", "NUL", *(f"{s}{i}" for s in ("COM", "LPT") for i in range(1,10))}
        names = [name.lower() for name in sources]
        entries(names, executable)
        for name in names:
            require(all(not p.endswith(".") and p.split(".")[0].upper() not in reserved
                        for p in name.split("/")), f"reserved Windows filename {name}")
        meta["target"] = "windows-x86_64"
    else:
        require(binary.is_file() and os.access(binary, os.X_OK), "build the executable first")
        meta["target"] = "linux-" + platform.machine()
    meta["files"] = {name: fingerprint(sources[name]) for name in entries(sources, executable)}
    identity = validate(meta, windows)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as stage:
        archive = Path(stage) / "release.zip"
        with zipfile.ZipFile(archive, "w") as z:
            z.writestr(zipfile.ZipInfo(MANIFEST), encode(meta))
            for name, expected in meta["files"].items():
                info = zipfile.ZipInfo(name)
                info.file_size = expected["size"]
                info.external_attr = (0o100755 if name == executable else 0o100644) << 16
                h = hashlib.sha256()
                with sources[name].open("rb") as src, z.open(info, "w") as dst:
                    while block := src.read(2**20):
                        h.update(block)
                        dst.write(block)
                require(h.hexdigest() == expected["sha256"], f"{name} changed during packaging")
        os.replace(archive, output)
    return {"build": identity, "archive": str(output), **fingerprint(output)}


def release(path):
    require(path.is_dir() and not path.is_symlink() and re.fullmatch(DIGEST + r"-[a-z0-9_]+", path.name),
            "invalid release directory")
    meta = json.loads((path / MANIFEST).read_bytes())
    require(path.name.startswith(validate(meta) + "-"), "changed release manifest")
    return meta


def verify(path):
    meta = release(path)
    for name, expected in meta["files"].items():
        f = path / name
        require(f.is_file() and not f.is_symlink() and f.resolve().is_relative_to(path.resolve())
                and fingerprint(f) == expected, f"missing or corrupt {name}")
    require(os.access(path / "play", os.X_OK), "game is not executable")
    return meta


def selected(root):
    pointer = root / "current"
    if pointer.is_symlink():
        target = pointer.readlink()
        require(target.parent == Path("releases"), "invalid current link")
        return root / target
    require(not pointer.exists(), "current is not a package link")
    return None


def activate(root, path):
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        link = Path(tmp) / "current"
        link.symlink_to(path.relative_to(root))
        os.replace(link, root / "current")


def install(root, archive, current):
    releases = root / "releases"
    releases.mkdir(exist_ok=True)
    require(not releases.is_symlink(), "invalid releases directory")
    with zipfile.ZipFile(archive) as z:
        require(z.getinfo(MANIFEST).file_size <= 2**20, "oversized manifest")
        raw = z.read(MANIFEST)
        meta = json.loads(raw)
        identity = validate(meta)
        require(raw == encode(meta), "noncanonical manifest")
        require(sorted(z.namelist()) == sorted([MANIFEST, *meta["files"]]), "unexpected package contents")
        if current:
            require(release(current)["game"] == meta["game"], "a different game is installed here")
        stage = Path(tempfile.mkdtemp(prefix=identity + "-", dir=releases))
        try:
            (stage / MANIFEST).write_bytes(raw)
            for name, expected in meta["files"].items():
                info = z.getinfo(name)
                require(info.file_size == expected["size"] and info.compress_type == zipfile.ZIP_STORED,
                        f"invalid archive entry {name}")
                target = stage / name
                target.parent.mkdir(parents=True, exist_ok=True)
                with target.open("xb") as dst, z.open(info) as src:
                    shutil.copyfileobj(src, dst, 2**20)
                target.chmod(0o755 if name == "play" else 0o644)
            verify(stage)
            if current and current.name.startswith(identity + "-"):
                try:
                    verify(current)
                except (OSError, ValueError):
                    pass
                else:
                    shutil.rmtree(stage)
                    return current
            if current:
                (stage / ".previous").write_text(current.name)
            activate(root, stage)
        except Exception:
            shutil.rmtree(stage, ignore_errors=True)
            raise
    return stage


def manage(root, action, archive=None):
    require(sys.platform == "linux", "installation management requires Linux")
    import fcntl
    if action == "install":
        root.mkdir(parents=True, exist_ok=True)
    with (root / ".install.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        current = selected(root)
        if action == "install":
            current = install(root, archive, current)
        require(current is not None, "no installed release")
        if action == "rollback":
            prev = current / ".previous"
            require(prev.is_file(), "no previous release")
            name = prev.read_text()
            require(re.fullmatch(DIGEST + r"-[a-z0-9_]+", name), "invalid previous release")
            previous = root / "releases" / name
            require(verify(previous)["game"] == release(current)["game"], "rollback game mismatch")
            activate(root, previous)
            current = previous
        meta = verify(current) if action == "verify" else release(current)
        return {"build": validate(meta), "version": meta["version"], "game": meta["game"],
                "executable": str(root / "current/play"), "files": len(meta["files"])}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    pack = commands.add_parser("build")
    pack.add_argument("--windows", action="store_true", help="build a standalone x86-64 Windows ZIP")
    for key in ("spec", "binary", "output"):
        pack.add_argument(key, type=Path)
    for key in ("install", "verify", "rollback"):
        command = commands.add_parser(key)
        if key == "install":
            command.add_argument("archive", type=Path)
        command.add_argument("root", type=Path)
    args = parser.parse_args()
    try:
        if args.action == "build":
            result = build(args.spec, args.binary, args.output, args.windows)
        else:
            result = manage(args.root, args.action, getattr(args, "archive", None))
    except (OSError, ValueError, TypeError, KeyError, zipfile.BadZipFile) as error:
        parser.error(str(error))
    print(json.dumps(result, sort_keys=True))


if __name__ == "__main__":
    main()
