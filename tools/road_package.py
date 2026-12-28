"""Prepare and exercise a system-native sample preview from a locked checkout."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile
import preview_install

ROOT = Path(__file__).resolve().parents[1]
GAME = ROOT / "games/long-road"
BUILD = ROOT / "captures/builds"
VERSION = "0.1.0-alpha.1"
KINGDOM_VERSION = "0.1.0-alpha.2"
SHATTERED_VERSION = "0.1.0-alpha.3"


def inventory(project, target):
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target],
        cwd=project))
    entries, notices = [], {}
    root_notices = ROOT / "tools/notices"
    extra = json.loads((root_notices / "index.json").read_text())
    for pkg in sorted(metadata["packages"], key=lambda p: p["id"]):
        if pkg["source"] is None:
            continue
        root = Path(pkg["manifest_path"]).parent
        key = f'{pkg["name"]}-{pkg["version"]}'
        texts = []
        for file in sorted(root.iterdir()):
            if (not file.is_file() or file.is_symlink()
                    or not (file.name.upper().startswith(("LICENSE", "LICENCE", "NOTICE", "COPYING", "COPYRIGHT"))
                            or file.name == pkg["license_file"])):
                continue
            name = f"notices/{key}/{file.name}"
            notices[name] = file.read_bytes()
            texts.append(name)
        supplement = []
        if not texts:
            supplement.extend(extra.get(key, []))
            if pkg["license"] == "CC0-1.0":
                supplement.extend(extra["CC0-1.0"])
            elif supplement and "Apache-2.0" in (pkg["license"] or ""):
                supplement.extend(extra["Apache-2.0"])
            # Preserve provenance of the original project notice. A bare MIT
            # declaration with no copyright text stays on the review list.
            for record in supplement:
                name = "notices/upstream/" + record["text"]
                notices[name] = (root_notices / record["text"]).read_bytes()
                texts.append(name)
        entries.append({"name": pkg["name"], "upstream": supplement, "authors": pkg["authors"], "version": pkg["version"], "license": pkg["license"],
                        "source": pkg["source"], "repository": pkg["repository"], "texts": texts})
    for kind in ("MIT", "Apache-2.0", "CC0-1.0"):
        notices[f"notices/standards/{kind}.txt"] = (root_notices / extra[kind][0]["text"]).read_bytes()
    return entries, notices


def digest(data):
    return hashlib.sha256(data).hexdigest()


def pack(files, path, exe):
    with zipfile.ZipFile(path, "w") as archive:
        for name, data in sorted(files.items()):
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.external_attr = (0o100755 if name == exe else 0o100644) << 16
            archive.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=3)
    return digest(path.read_bytes())


def launch(game, *args, **options):
    return json.loads(subprocess.check_output([game, *args], cwd=game.parent, timeout=900, **options))


def qualify_update(work, files, archive, exe, expected):
    # Exercise a metadata-only update. Both versions use the exact tested executable.
    baseline = dict(files)
    del baseline["sha256.json"]
    baseline["README.md"] += b"\nTemporary update test fixture.\n"
    baseline["sha256.json"] = json.dumps({k: digest(v) for k, v in baseline.items()}, sort_keys=True).encode()
    old = work / "fixture.zip"
    sha = pack(baseline, old, exe)
    root, patch = work / "private install", work / "patch.zip"
    first = preview_install.install(root, old, sha)
    marker = root / "save-fixture"
    marker.write_bytes(b"unchanged")

    def play():
        current = preview_install.state(root)["current"]
        preview_install.verify(root, current)
        if launch(root / "versions" / current / exe, "--check") != expected:
            raise ValueError("installed route changed")

    play()
    change = preview_install.delta(old, archive, patch)
    second = preview_install.install(root, patch, change["sha256"])
    if second["reused"] != len(files) - 2 or second["current"] != change["target"]:
        raise ValueError("incorrect update payload")
    play()
    if preview_install.rollback(root)["current"] != first["current"] or marker.read_bytes() != b"unchanged":
        raise ValueError("rollback changed version or user data")
    play()
    return {"reused": second["reused"], "bytes": patch.stat().st_size, "rollback": True}


def graphics(game, work, window, kingdom=False, shattered=False):
    count = 31 if shattered else 21 if kingdom else 12
    env = dict(os.environ, GW_KINGDOM_RATE="60", GW_ROAD_RATE="60")
    trace = work / "road.jsonl"
    frames = work / "frames"
    report = launch(game, "--record", frames, "--quality", "low", "--fps", "1", "--frames", str(count),
                    "--trace", trace, env=env)
    states = [json.loads(l)["detail"] for l in trace.read_text().splitlines()[1:]]
    item, required = ("bells", 4) if kingdom else ("lights", 37)
    if len(states) != count or not states[-1]["complete"] or states[-1][item] != required:
        raise ValueError("incomplete route")
    if shattered and (states[-1]["wards"] != 2 or states[-1]["rescued"] != 2 or not any(s["vault"] for s in states)):
        raise ValueError("missing siege, rescue or vault")
    backend = os.environ.get("WGPU_BACKEND")
    if backend and backend.lower() != report["backend"].lower():
        raise ValueError("unexpected backend")
    images = [p.read_bytes() for p in sorted(frames.glob("*.png"))]
    if (len(images) != count or len(set(map(digest, images))) != count
            or any(data[:8] != b"\x89PNG\r\n\x1a\n" for data in images)):
        raise ValueError("missing or duplicated images")
    if window:
        report["window"] = launch(game, "--quality", "low", "--smoke-window")
    return report


def qualify(work, render, window, kingdom=False, shattered=False):
    kingdom = kingdom or shattered
    project = ROOT / "games/kingdom" if kingdom else GAME
    name = "living-kingdom" if kingdom else "long-road"
    version = KINGDOM_VERSION if kingdom else VERSION
    subdir = "kingdom" if kingdom else "road"
    if shattered:
        name, version, subdir = "shattered-kingdom", SHATTERED_VERSION, "shattered"
    target = ROOT / "tools/world-viewer/target"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    for verb in ("test", "build"):
        options = ["--bin", name] if verb == "build" else []
        subprocess.run(["cargo", verb, "--locked", *options], cwd=project, env=env, check=True)
    suffix = ".exe" if os.name == "nt" else ""
    exe = "play" + suffix
    triple = next(l.split()[1] for l in subprocess.check_output(
        ["rustc", "-vV"], text=True).splitlines() if l.startswith("host:"))
    entries, files = inventory(project, triple)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    notice = {"version": version, "target": triple, "revision": revision, "dependencies": entries,
              "missing_text": [p["name"] for p in entries if not p["texts"]]}
    if not kingdom:
        files["road.json"] = (project / "road.json").read_bytes()
    files.update({exe: (target / "debug" / (name + suffix)).read_bytes(),
                  "README.md": (project / ("SHATTERED.md" if shattered else "README.md")).read_bytes(),
                  "notices/NotoSans.txt": (ROOT / "games/room/font/LICENSE").read_bytes(),
                  "notices/NotoOther.txt": (ROOT / "tools/world-viewer/src/font/LICENSE").read_bytes(),
                  "dependencies.json": json.dumps(notice, indent=2).encode()})
    files["sha256.json"] = json.dumps({k: digest(v) for k, v in files.items()}, sort_keys=True).encode()
    archive = work / f"{name}-{version}-{triple}.zip"
    sha = pack(files, archive, exe)
    if sha != pack(files, work / "repeat.zip", exe):
        raise ValueError("package changed on repack")
    unpack = work / "extracted game"
    with zipfile.ZipFile(archive) as z:
        z.extractall(unpack)
    for name, data in files.items():
        if (unpack / name).read_bytes() != data:
            raise ValueError(name)
    binary = unpack / exe
    binary.chmod(0o755)
    cpu = launch(binary, "--check")
    network = launch(binary, "--network-check")
    if kingdom:
        ticks = cpu["state"]["tick"]
        count, duration, players = (53, 54000, 100) if shattered else (34, 36000, 48)
        if shattered:
            bag = cpu["state"]["bag"]
            if (bag["wards"], bag["rescued"], network["encrypted"], network["linked"]) != (2, 2, True, 2):
                raise ValueError("missing shattered party or quest")
            inspected = launch(binary, "--inspect", "buy", '{"coins":9}', "2")
            if inspected["registers"]["coins"] != 6 or inspected["status"] != "paused":
                raise ValueError("broken quest inspector")
        if (len(cpu["stops"]) != count or not duration - 200 <= ticks <= duration or cpu["state"]["bag"]["bells"] != 4
                or network["corrections"] < players or not network["resumed"] or network["clients"] != players):
            raise ValueError("incomplete kingdom route or party")
    elif len(cpu["stops"]) != 14 or cpu["journey"]["tick"] < 36000 or network["corrected"] == 0:
        raise ValueError("failed packaged route")
    BUILD.mkdir(exist_ok=True, parents=True)
    result = dict(archive=archive.name, sha256=sha, revision=revision, target=triple,
                  ticks=ticks if kingdom else cpu["journey"]["tick"], network=network, dependencies=len(entries),
                  missing_text=notice["missing_text"])
    if kingdom:
        result["update"] = qualify_update(work, files, archive, exe, cpu)
    shutil.copyfile(archive, BUILD / archive.name)
    output = BUILD / archive.with_suffix(".json").name
    output.write_text(json.dumps(result, indent=2))
    print("CPU and local multiplayer passed", result, flush=True)
    if render or window:
        result["graphics"] = graphics(binary, work, window, kingdom, shattered)
        shutil.copytree(work / "frames", ROOT / "captures" / subdir / triple, dirs_exist_ok=True)
        output.write_text(json.dumps(result, indent=2))
        print(result["graphics"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--render", action="store_true")
    parser.add_argument("--window", action="store_true")
    games = parser.add_mutually_exclusive_group()
    games.add_argument("--shattered", action="store_true", help="build The Shattered Kingdom")
    games.add_argument("--kingdom", action="store_true", help="build The Living Kingdom")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        qualify(Path(tmp), args.render, args.window, args.kingdom, args.shattered)
