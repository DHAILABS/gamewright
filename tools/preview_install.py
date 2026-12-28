"""Install, update and roll back a packaged game. Supply a trusted archive digest."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import stat
import subprocess
import tempfile
import zipfile

MANIFEST = "sha256.json"
PATCH = "delta.json"
LIMIT = 512 * 1024 * 1024
_matrix = json.loads(Path(__file__).with_name("native_targets.json").read_bytes())
NATIVE = {(system, arch): tuple(triples) for system, arches in _matrix.items()
          for arch, triples in arches.items()}
HOSTS = {key: triples[0] for key, triples in NATIVE.items()}
TARGETS = tuple(t for triples in NATIVE.values() for t in triples)


def require_target(target, *, local=False):
    require(target in TARGETS, f"unsupported native export target {target!r}. Supported targets: {', '.join(TARGETS)}")
    if local:
        host = platform.system(), platform.machine().lower()
        require(target in NATIVE.get(host, ()),
                f"wrong host architecture for {target}, detected {' '.join(host)}")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def require(ok, message):
    if not ok:
        raise ValueError(message)


def identifier(s):
    require(isinstance(s, str) and re.fullmatch("[0-9a-f]{64}", s), "invalid SHA-256")
    return s


def paths(names):
    seen = set()
    for name in names:
        for part in name.split("/"):
            require(part not in ("", ".", "..") and not part.endswith((" ", "."))
                    and not re.search(r'[\x00-\x1f<>:"\\|?*]', part)
                    and not re.fullmatch(r"con|prn|aux|nul|com\d|lpt\d", part.split(".")[0], re.I),
                    f"unsafe package path {name!r}")
        require(name.casefold() not in seen, "duplicate package member")
        seen.add(name.casefold())


def manifest(data):
    hashes = json.loads(data)
    require(isinstance(hashes, dict) and 0 < len(hashes) <= 20000, "invalid manifest")
    paths([MANIFEST, PATCH, *hashes])
    for h in hashes.values():
        identifier(h)
    return hashes


def identity(read, hashes):
    metadata = json.loads(read("dependencies.json"))
    names = {b"# The Living Kingdom": "living-kingdom", b"# The Shattered Kingdom": "shattered-kingdom"}
    product = names.get(read("README.md").partition(b"\n")[0].rstrip(b"\r"))
    if "starter" in metadata:
        product = metadata["starter"]
        require(isinstance(product, str) and re.fullmatch(r"gw-[A-Za-z][A-Za-z0-9_-]{0,63}", product)
                and "controls.json" in hashes, "invalid starter package")
    target = metadata["target"]
    require_target(target)
    require(product is not None
            and ("play.exe" if "windows" in target else "play") in hashes, "unknown native game")
    version = metadata["version"]
    require(isinstance(version, str) and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(-[a-z]+\.[0-9]+)?", version),
            "unsupported release line")
    return product, target, version


@contextmanager
def package(path, expected=None):
    require(path.stat().st_size <= LIMIT, "archive too large")
    with path.open("rb") as stream:
        if expected is not None:
            require(hashlib.file_digest(stream, "sha256").hexdigest() == identifier(expected),
                    "archive digest mismatch")
            stream.seek(0)
        with zipfile.ZipFile(stream) as z:
            items = z.infolist()
            require(len(items) <= 20002 and sum(i.file_size for i in items) <= LIMIT
                    and all(stat.S_IFMT(i.external_attr >> 16) in (0, stat.S_IFREG)
                            and i.orig_filename == i.filename for i in items), "unsupported ZIP entries")
            paths(z.namelist())
            raw = z.read(MANIFEST)
            hashes = manifest(raw)
            files = set(z.namelist()) - {MANIFEST}
            base = None
            if PATCH in files:
                files.remove(PATCH)
                base = identifier(json.loads(z.read(PATCH))["base"])
            require(files <= hashes.keys() and (base or files == hashes.keys()), "wrong file list")
            for name in files:
                require(digest(z.read(name)) == hashes[name], f"invalid file {name}")
            yield z, raw, hashes, base


def delta(old, new, output):
    with package(old) as (a, old_raw, old_files, first), package(new) as (b, raw, files, second):
        require(first is None and second is None, "two full archives required")
        require(identity(a.read, old_files)[:2] == identity(b.read, files)[:2], "incompatible releases")
        with zipfile.ZipFile(output, "x", compression=zipfile.ZIP_DEFLATED) as z:
            z.writestr(PATCH, json.dumps({"base": digest(old_raw)}))
            z.writestr(MANIFEST, raw)
            for name, h in files.items():
                if old_files.get(name) != h:
                    z.writestr(name, b.read(name))
    return {"sha256": digest(output.read_bytes()), "target": digest(raw)}


def verify(root, key):
    directory = root / "versions" / identifier(key)
    require(not directory.is_symlink() and not directory.parent.is_symlink(), "invalid version directory")
    raw = (directory / MANIFEST).read_bytes()
    require(digest(raw) == key, "altered manifest")
    files = manifest(raw)
    actual = set()
    for p in directory.rglob("*"):
        require(not p.is_symlink(), "unexpected link")
        if p.is_file():
            actual.add(p.relative_to(directory).as_posix())
    require(actual == files.keys() | {MANIFEST}, "installed file list changed")
    for name, h in files.items():
        require(digest((directory / name).read_bytes()) == h, f"altered file {name}")
    info = identity(lambda name: (directory / name).read_bytes(), files)
    require_target(info[1], local=True)
    return info


def state(root):
    s = json.loads((root / "current.json").read_bytes())
    require(s["schema"] == 1, "unknown install schema")
    identifier(s["current"])
    if s["previous"] is not None:
        identifier(s["previous"])
    return s


def activate(root, key, previous, expected=None):
    product, target, version = verify(root, key)
    if expected:
        require((product, target) == tuple(expected), "wrong installation")
    s = dict(schema=1, product=product, target=target, version=version, current=key, previous=previous)
    with tempfile.TemporaryDirectory(dir=root) as temp:
        marker = Path(temp) / "next.json"
        with marker.open("w") as file:
            json.dump(s, file)
            file.flush()
            os.fsync(file.fileno())
        os.replace(marker, root / "current.json")
    return s


def install(root, archive, sha):
    versions = root / "versions"
    versions.mkdir(parents=True, exist_ok=True)
    require(not versions.is_symlink(), "invalid versions directory")
    current = info = None
    if (root / "current.json").exists():
        old = state(root)
        current = old["current"]
        info = verify(root, current)[:2]
    with package(archive, sha) as (z, raw, files, base):
        require(base is None or base == current, "delta requires its exact base")
        key = digest(raw)
        if key == current:
            return old
        reused = 0
        if not (versions / key).exists():
            with tempfile.TemporaryDirectory(dir=versions) as temp:
                stage = Path(temp) / "next"
                stage.mkdir()
                (stage / MANIFEST).write_bytes(raw)
                members = set(z.namelist())
                for name, h in files.items():
                    if name in members:
                        data = z.read(name)
                    else:
                        source = versions / current / name
                        require(source.is_file(), f"missing delta file {name}")
                        data = source.read_bytes()
                        require(digest(data) == h, f"missing delta change {name}")
                        reused += 1
                    path = stage / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(data)
                    if name in ("play", "play.exe", "play.sh"):
                        path.chmod(0o755)
                stage.rename(versions / key)
    return dict(activate(root, key, current, info), reused=reused)


def rollback(root):
    s = state(root)
    require(s["previous"], "no previous version")
    return activate(root, s["previous"], s["current"], (s["product"], s["target"]))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path.home() / ".gamewright" / "kingdom")
    sub = parser.add_subparsers(dest="action", required=True)
    p = sub.add_parser("delta")
    for name in ("old", "new", "output"):
        p.add_argument(name, type=Path)
    p = sub.add_parser("install")
    p.add_argument("archive", type=Path)
    p.add_argument("--sha256", required=True)
    sub.add_parser("rollback")
    sub.add_parser("verify")
    sub.add_parser("run").add_argument("args", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    root = args.root.resolve()
    if args.action == "delta":
        result = delta(args.old, args.new, args.output)
    elif args.action == "install":
        result = install(root, args.archive, args.sha256)
    elif args.action == "rollback":
        result = rollback(root)
    else:
        result = state(root)
        _, target, _ = verify(root, result["current"])
        if args.action == "run":
            exe = "play.exe" if "windows" in target else "play"
            game = root / "versions" / result["current"] / exe
            argv = args.args[1:] if args.args[:1] == ["--"] else args.args
            raise SystemExit(subprocess.call([game, *argv], cwd=root))
    print(json.dumps(result))


if __name__ == "__main__":
    try:
        main()
    except (OSError, KeyError, ValueError, TypeError, zipfile.BadZipFile) as err:
        raise SystemExit(f"Preview installation failed. {err}") from err
