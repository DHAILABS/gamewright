"""Build the Lantern Archive and compare the exported scene to the playable layout."""

import argparse
import json
import math
import shutil
import subprocess
from pathlib import Path

from check import HERE, ROOT, load, require

ROOM = ROOT / "games/room"
VIEWS = [
    "sheet",
    "cut: top",
    "inside at=(0,1.52,3.65) look=(0,1.06,0)",
    "inside at=(0,1.52,-1.25) look=(0,1.41,-3.7)",
    "inside at=(0,1.52,-2.515) look=(1.5,1.33,-2.515)",
]


def verify(out):
    layout = json.loads((ROOM / "archive.json").read_text())
    door = json.loads((ROOM / "courtyard.json").read_text())
    report = json.loads((out / "report.json").read_text())
    require(report["ok"] and report["clean"], str(report["warnings"]))
    model, values = load(out / "archive.glb")
    clips = {clip["name"]: clip for clip in model["animations"]}
    require(len(clips) == len(layout["partitions"]), "unexpected animation count")
    for p in layout["partitions"]:
        name = p["id"] + "_gate_leaf"
        clip = clips[name + "_open"]
        (channel,) = clip["channels"]
        target = channel["target"]
        node = model["nodes"][target["node"]]
        require(node["name"] == name and target["path"] == "rotation", name)
        px, py, pz = door["pivot"]
        x, z = p["pose"]["xz"]
        a = math.radians(p["pose"].get("yaw_deg", 0))
        c, s = math.cos(a), math.sin(a)
        pivot = [x + c * px - s * pz, py, z + s * px + c * pz]
        require(math.dist(node["translation"], pivot) < 0.001, f"{name}: wrong pivot")
        sampler = clip["samplers"][channel["sampler"]]
        end = values(sampler["output"], "VEC4")[-1]
        half = math.radians(door["limit_deg"]) / 2
        require(
            math.dist(end, [0, -math.sin(half), 0, math.cos(half)]) < 0.0001,
            f"{name}: wrong hinge rotation",
        )
    relic = next(p for p in report["parts"] if p["name"] == "relic")["bounds_m"]
    center = [(a + b) / 2 for a, b in zip(relic["min"], relic["max"], strict=True)]
    x, z = layout["altar"]
    require(math.dist(center, [x, 1.41, z]) < 0.001, "misplaced relic")
    print(f"{report['triangles']} triangles, {len(clips)} hinges and relic verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("meshwright", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument(
        "--install",
        action="store_true",
        help="Update the embedded room after validation",
    )
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    build = [
        args.meshwright / ".venv/bin/meshwright",
        "build",
        HERE / "archive.py",
        "--style",
        "neutral",
    ]
    subprocess.run(
        [*build, "--out", args.out, "--render", ",".join(VIEWS)],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    verify(args.out)
    # Keep the inspection views separate from the complete, enclosed export.
    subprocess.run(
        [
            *build,
            "--out",
            args.out / "open-view",
            "--only",
            "stone_floor,inlay,north,rose,west_wall,entrance,east,altar,relic",
            "--render",
            "front left,moved: front left",
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    if args.install:
        dest = ROOT / "tools/world-viewer/src/bin/room"
        shutil.copyfile(args.out / "archive.glb", dest / "archive.glb")
        shutil.copyfile(ROOM / "archive.json", dest / "authored.json")
