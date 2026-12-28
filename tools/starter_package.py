"""Build, package and replay a trusted Gamewright starter project."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

import preview_install as installer

ROOT = Path(__file__).resolve().parents[1]


def run(args, cwd):
    return subprocess.check_output(args, cwd=cwd, timeout=1800)


def notices(project, triple):
    from sdk import VERSION
    from road_package import inventory
    dependencies, files = inventory(project, triple)
    return dependencies, files, VERSION


def native_target(project):
    output = run(["rustc", "-vV"], project).decode()
    host = next((line[5:].strip() for line in output.splitlines() if line.startswith("host:")), None)
    installer.require_target(host, local=True)
    override = os.environ.get("CARGO_BUILD_TARGET")
    if override and override != host:
        raise ValueError(f"native export runs the extracted player on {host}. Unset CARGO_BUILD_TARGET={override}")
    return host


def build(project, gw, *, prebuilt=None, target=None, refresh_lock=False):
    if prebuilt is None:
        host = native_target(project)
        # Resolve a starter's seeded lockfile before taking the source snapshot.
        # Only the subsequent locked build compiles the player.
        if refresh_lock:
            run(["cargo", "metadata", "--format-version", "1", "--filter-platform", host], project)
    else:
        installer.require_target(target)
        host = target
    inspect = [gw, "project", project] if gw else ["cargo", "run", "--locked", "-p", "gw", "--", "project", project]
    summary = json.loads(run(inspect, ROOT))
    config = summary["project"]
    if config["host"] == "android":
        raise ValueError("use gw android PROJECT/Cargo.toml NEW.apk for Android games")
    if config["host"] == "web":
        raise ValueError("use gw web PROJECT/Cargo.toml NEW.html for browser games")
    if not re.fullmatch(r"[A-Za-z][A-Za-z0-9_-]{0,63}", config["name"]):
        raise ValueError("use a portable project name")
    name = "gw-" + config["name"]
    if prebuilt is not None:
        if config["host"] != "world" or not target:
            raise ValueError("prebuilt players require a world project and explicit target")
        binaries = [prebuilt]
    else:
        log = run(["cargo", "build", "--locked", "--bin", name, "--message-format=json-render-diagnostics"], project)
        binaries = [Path(obj["executable"]) for obj in map(json.loads, log.splitlines())
                    if obj["reason"] == "compiler-artifact" and obj.get("executable") and obj["target"]["name"] == name]
        if len(binaries) != 1:
            raise ValueError("expected one native executable")
    dependencies, files, version = notices(project, host)
    exe = "play.exe" if "windows" in host else "play"
    files[exe] = binaries[0].read_bytes()
    if config["host"] in ("world", "stage"):
        for path in config["sources"]:
            if path in ("Cargo.toml","gamewright.json","API.md") or path.endswith(".rs"):
                continue
            if path in files or path.startswith(("notices/", "checks/", ".gw/")) or path in (
                    installer.MANIFEST, installer.PATCH, "controls.json", "README.md", "dependencies.json"):
                raise ValueError("reserved path " + path)
            files[path] = (project / path).read_bytes()
            if installer.digest(files[path]) != summary["sha256"][path]:
                raise ValueError("world changed during export " + path)
    files["README.md"] = (project / "README.md").read_bytes()
    files["notices/NotoSans.txt"] = (ROOT / "games/room/font/LICENSE").read_bytes()
    files["notices/NotoOther.txt"] = (ROOT / "tools/world-viewer/src/font/LICENSE").read_bytes()
    routes = {}
    for i, (case, path) in enumerate(config["cases"].items()):
        key = f"checks/{i}.json"
        routes[case] = key
        files[key] = (project / path).read_bytes()
        if installer.digest(files[key]) != summary["sha256"][path]:
            raise ValueError(f"case changed while building: {path}")
    if summary != json.loads(run(inspect, ROOT)):
        raise ValueError("source files changed while building")
    metadata = dict(version=version, target=host, starter=name, dependencies=dependencies,
                    missing_text=[d["name"] for d in dependencies if not d["texts"]])
    files["dependencies.json"] = json.dumps(metadata, sort_keys=True).encode()
    files["controls.json"] = json.dumps(dict(actions=config["actions"], cases=routes,
                                              source=summary["sha256"]), sort_keys=True, indent=2).encode()
    files[installer.MANIFEST] = json.dumps({k: installer.digest(v) for k, v in files.items()}, sort_keys=True).encode()
    return files, routes, exe, metadata


def pack(files, exe, target):
    installer.paths(files)
    with zipfile.ZipFile(target, "w") as archive:
        for key, data in sorted(files.items()):
            info = zipfile.ZipInfo(key)
            info.create_system = 3
            info.external_attr = (0o100755 if key in (exe, "play.sh") else 0o100644) << 16
            archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=5)
    return installer.digest(target.read_bytes())


def qualify(project, output, gw, render, *, refresh_lock=False):
    files, routes, exe, metadata = build(project, gw, refresh_lock=refresh_lock)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        work = Path(temp)
        package, root = work / "candidate.zip", work / "extracted preview"
        digest = pack(files, exe, package)
        if pack(files, exe, work / "repeat.zip") != digest:
            raise ValueError("nonrepeatable archive")
        active = installer.install(root, package, digest)
        version = root / "versions" / active["current"]
        reports = {}
        for index, (case, route) in enumerate(routes.items()):
            images = work / f"images {index}"
            result = json.loads(run([version / exe, "--check", route, *([images] if render else [])], version))
            if not result["passed"] or not result["frames"]:
                raise ValueError(f"case failed: {case}")
            count = len(result["frames"])
            if render:
                frames = list(images.glob("*.png"))
                if len(frames) != count or any(not p.read_bytes().startswith(b"\x89PNG\r\n\x1a\n") for p in frames):
                    raise ValueError(f"missing images: {case}")
            reports[case] = count
        installer.verify(root, active["current"])
        os.replace(package, output)
    return dict(path=str(output), sha256=digest, product=active["product"], target=active["target"],
                cases=reports, rendered=render, missing_text=metadata["missing_text"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--gw", type=Path, help="existing gw binary")
    parser.add_argument("--render", action="store_true")
    parser.add_argument("--refresh-lock", action="store_true")
    args = parser.parse_args()
    if args.output.suffix.lower() != ".zip":
        parser.error("expected a .zip output")
    try:
        print(json.dumps(qualify(args.project.resolve(), args.output.absolute(),
                                 args.gw.resolve() if args.gw else None, args.render,
                                 refresh_lock=args.refresh_lock)))
    except ValueError as exc:
        parser.error(str(exc))
