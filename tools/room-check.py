"""Exercise the packaged room through a clean working directory, including negative checks."""

import argparse
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(*args, fails=False):
    process = subprocess.run(
        ["./room", *args],
        cwd=work,
        check=False,
        capture_output=True,
        text=True,
        timeout=45,
    )
    if (process.returncode != 0) != fails or process.returncode < 0:
        raise RuntimeError(f"{args}: exit {process.returncode} {process.stderr}")
    return process


def require(ok, message):
    if not ok:
        raise ValueError(message)


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--evidence", type=Path, help="new folder for the verified original images")
parser.add_argument("--binary", type=Path, default=ROOT / "tools/world-viewer/target/release/room")
args = parser.parse_args()
with tempfile.TemporaryDirectory() as scratch:
    work = Path(scratch)
    shutil.copy2(args.binary, work / "room")
    run("--demo", "--headless", "--checkpoint", "50", "--out", "sample")
    result = json.loads((work / "sample/run.json").read_text())
    require(result["build"] == result["dependencies"]["id"], "build and dependency manifest disagree")
    require(result["return_path"]["state"] == "ready", "no return route through open gate")
    for module in ("sweep.rs", "graph.rs", "navigation.rs", "triggers.rs", "actions.rs", "save.rs"):
        require(any(name.endswith("/"+module) for name in result["dependencies"]["inputs"]), "missing " + module)
    recording = "sample/recording.jsonl"
    trace = (work / recording).read_text().splitlines()
    require(len(trace) == 422, "incomplete record")
    changes = [e for line in trace[1:-1] for e in json.loads(line)["observed"]["proximity"]]
    for edge in ("enter", "exit"):
        require(any(edge in e for e in changes), "missing proximity " + edge)
    for step, event in [
        (45, "request_open"),
        (57, "refused"),
        (107, "accepted"),
        (249, "collected"),
        (325, "request_open"),
        (337, "accepted"),
    ]:
        require(json.loads(trace[step])["observed"]["events"] == [event], event)
    shots = sorted((work / "sample").glob("tick-*.png"))
    require(
        len(shots) == 13 and len({p.read_bytes() for p in shots}) >= 7,
        "missing or frozen images",
    )
    ticks = ",".join(path.stem.split("-")[1] for path in shots)
    run("--replay", recording, "--headless", "--shot", ticks, "--out", "replayed")
    for path in [*shots, work / "sample/final.png", work / recording]:
        require(
            path.read_bytes() == (work / "replayed" / path.name).read_bytes(), path.name
        )
    saved = "sample/checkpoint-50.json"
    old_slot = ROOT / "games/room/tests/legacy-50.json"
    run("--demo", "--verify-only", "--resume", old_slot, "--checkpoint", "51", "--out", "upgrade")
    upgraded = json.loads((work / "upgrade/checkpoint-51.json").read_text())
    require(upgraded["version"] == 4 and upgraded["hz"] == 60, "save migration")
    require((work / "upgrade/recording.jsonl").read_text().splitlines()[1:] == trace[51:],
            "migrated pending action diverged")
    require(upgraded["simulation"] == result["simulation"]["id"], "simulation identity missing")
    legacy3 = ROOT / "games/room/tests/legacy-v3-50.json"
    run("--demo","--verify-only","--resume",legacy3,"--out","upgrade3")
    require((work / "upgrade3/recording.jsonl").read_text().splitlines()[1:] == trace[51:],
            "previous version changed the pending door request")
    visuals = json.loads((work / saved).read_text())
    visuals["build"] = "f" * 64
    (work / "new-renderer").write_text(json.dumps(visuals))
    run("--demo","--verify-only","--resume","new-renderer","--out","compatible")
    require((work / "compatible/recording.jsonl").read_text().splitlines()[1:] == trace[51:],
            "a presentation-only change disturbed the simulation")
    visuals["simulation"] = "0" * 64
    (work / "new-rules").write_text(json.dumps(visuals))
    run("--demo","--verify-only","--resume","new-rules","--out","bad-rules",fails=True)
    upgraded["hz"] = 30
    (work / "wrong-rate").write_text(json.dumps(upgraded))
    run("--demo", "--verify-only", "--resume", "wrong-rate", "--out", "bad-rate", fails=True)
    run("--demo", "--headless", "--resume", saved, "--out", "restored")
    suffix = (work / "restored/recording.jsonl").read_text().splitlines()
    require(suffix[1:] == trace[51:], "resume diverged")
    for path in (work / "restored").glob("*.png"):
        require(
            path.read_bytes() == (work / "sample" / path.name).read_bytes(), path.name
        )
    run("--replay", "restored/recording.jsonl", "--verify-only", "--out", "suffix")
    graph = json.loads((ROOT / "games/room/instances.json").read_text())
    authored = work / "instances.json"
    authored.write_text(json.dumps(graph))
    run("--demo", "--headless", "--only-shots", "--shot", "320", "--scene", authored, "--out", "prefab")
    require((work / "sample/tick-00320.png").read_bytes() ==
            (work / "prefab/tick-00320.png").read_bytes(), "prefab geometry differs")
    graph["graph"]["instances"][1]["local"]["position"][0] = 2.6
    authored.write_text(json.dumps(graph))
    run("--demo", "--headless", "--only-shots", "--shot", "320", "--scene", authored, "--out", "relocated")
    doors = json.loads((work / "relocated/run.json").read_text())["last"]["doors"]
    require(doors["entrance/frame/gate"]["open"] and not doors["east/frame/gate"]["open"],
            "parent transform left stale door target")
    # Move the east wall beyond reach. The same input must now miss.
    layout = json.loads((work / "sample/scene.json").read_text())
    layout["partitions"][1]["pose"]["xz"][0] = 2.6
    scene = work / "edit.json"
    scene.write_text(json.dumps(layout))
    run("--demo", "--headless", "--only-shots", "--shot", "320", "--scene", scene, "--resume", saved, "--out", "moved")
    for folder in ("moved", "prefab", "relocated"):
        require({p.name for p in (work / folder).glob("*.png")} == {"tick-00320.png", "final.png"},
                "unexpected captures in " + folder)
    scene.unlink()
    moved = json.loads((work / "moved/run.json").read_text())["last"]
    require(moved["doors"]["entrance"]["open"] and not moved["doors"]["east"]["open"], "stale target")
    shot = "tick-00320.png"
    require((work / "relocated" / shot).read_bytes() == (work / "moved" / shot).read_bytes(),
            "parent transform left stale geometry")
    require((work / "sample" / shot).read_bytes() != (work / "moved" / shot).read_bytes(), "stale geometry")
    run("--replay", "moved/recording.jsonl", "--headless", "--shot", "320", "--out", "edited")
    require((work / "edited" / shot).read_bytes() == (work / "moved" / shot).read_bytes(), "scene replay")
    run("--replay", recording, "--verify-only", "--checkpoint", "331", "--out", "east")
    second = "east/checkpoint-331.json"
    layout["partitions"][1]["pose"]["xz"][0] = 1.5
    layout["partitions"].reverse()
    scene.write_text(json.dumps(layout))
    run("--demo", "--verify-only", "--resume", second, "--scene", scene, "--out", "pending")
    resumed = (work / "pending/recording.jsonl").read_text().splitlines()
    require(resumed[1:] == trace[332:], "per-door state changed after reordering")
    for i, name in enumerate(["renamed", "entrance"]):
        layout["partitions"][0]["id"] = name
        scene.write_text(json.dumps(layout))
        run("--demo", "--verify-only", "--scene", scene, "--resume", second, "--out", f"invalid-{i}", fails=True)
    (work / "old").write_text('{"type":"start","version":1,"hz":60}')
    old = run("--replay", "old", "--verify-only", "--out", "legacy", fails=True)
    require("unsupported room format version 1" in old.stderr, "legacy format error")
    invalid = json.loads((work / saved).read_text())
    invalid["build"] = "wrong"
    (work / "stale").write_text(json.dumps(invalid))
    run("--demo", "--verify-only", "--resume", "stale", "--out", "bad-save", fails=True)
    run("--replay", recording, "--verify-only", "--out", "logic")
    run("--replay", recording, "--verify-only", "--out", "logic", fails=True)
    (work / "short").write_text("\n".join(trace[:-1]))
    result = run(
        "--replay", "short", "--verify-only", "--out", "incomplete", fails=True
    )
    require("missing end" in result.stderr, "truncated trace accepted")
    step = json.loads(trace[57])
    step["input"]["yaw"] += 15
    trace[57] = json.dumps(step)
    (work / "changed").write_text("\n".join(trace))
    run("--replay", "changed", "--verify-only", "--out", "mismatch", fails=True)
    failure = json.loads((work / "mismatch/run.json").read_text())
    require(failure["tick"] == 57 and failure["status"] == "failed", "wrong divergence")
    require(failure["first_difference"] == "/yaw_mrad", "incorrect divergent field")
    if args.evidence:
        args.evidence.mkdir(parents=True)
        for path in [*shots, work / "sample/final.png"]:
            shutil.copyfile(path, args.evidence / ("room-" + path.name))
    print(
        "Room passed: 420 ticks, 14 matched images, both pending requests restored, edited scene replayed, stale saves and invalid replays rejected."
    )
