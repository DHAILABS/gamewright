#!/usr/bin/env python3
"""Unattended local engine checks."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import tempfile

from visual_history import History

ROOT = Path(__file__).resolve().parents[1]
VIEW = ROOT / "tools/world-viewer"
GROUND = ROOT / "examples/ground"
OUT = ROOT / "target/engine-check"
VISUAL = History(OUT, ROOT)
CAPTURES = {}
CARGO = ["cargo", "test", "--offline", "--locked", "--quiet"]


def require(ok, message):
    if not ok:
        raise ValueError(message)


def run(argv, cwd=ROOT, timeout=600, **env):
    base = dict(os.environ)
    base.pop("GW_FRAME_PROBE", None)
    base.pop("GW_FRAME_TRACE", None)
    base.pop("GW_FRAME_TIMELINE", None)
    base.pop("GW_GROUND_DIR", None)
    base.pop("GW_GROUND_PACK", None)
    base["GW_MATERIAL_CACHE"] = str(OUT / "material-cache")
    base.pop("GW_FONT_PREVIEWS", None)
    base.pop("GW_LIGHT_PREVIEWS", None)
    base.pop("GW_PAINT_PREVIEWS", None)
    base.pop("GW_SHADOW_PREVIEWS", None)
    base.pop("GW_DISTANCE_PREVIEWS", None)
    base.pop("GW_DETAIL_PREVIEWS", None)
    base.pop("GW_SHAPE_PREVIEWS", None)
    base.pop("GW_BUTTON_PREVIEWS", None)
    base.pop("GW_OCCLUSION_PREVIEWS", None)
    base.pop("GW_ART_PREVIEWS", None)
    base.pop("GW_EFFECT_PREVIEWS", None)
    base.pop("GW_CUT_PREVIEWS", None)
    return subprocess.run(argv, cwd=cwd, env={**base, **env}, capture_output=True,
                          timeout=timeout, check=True).stdout


def verify_png(path, size, stable=True):
    data = path.read_bytes()
    require(data[:8] == b"\x89PNG\r\n\x1a\n" and data[-8:-4] == b"IEND", "incomplete PNG")
    require(tuple(int.from_bytes(data[i:i+4], "big") for i in (16, 20)) == size, "wrong dimensions")
    if stable:
        CAPTURES[path.name] = VISUAL.archive(data)
        return CAPTURES[path.name]
    return hashlib.sha256(data).hexdigest()


def cook():
    source = VIEW / "src/bin/room/archive.glb"
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        def load():
            data = run(["cargo","run","--quiet","--locked","--offline","--","cook",tmp,source])
            return json.loads(data)["models"][str(source)]
        first = load()
        warm = load()
        require(not first["hit"] and warm["hit"] and first["id"] == warm["id"], "cache failed to warm")
        entry = Path(tmp) / (first["id"] + ".gwr")
        original = entry.read_bytes()
        entry.write_bytes(original[:-1])
        require(load() == first and entry.read_bytes() == original, "truncated mesh not repaired")
        return first


def thumbnails():
    png = OUT / "thumbnails.png"
    png.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        cmd = ["cargo", "run", "--quiet", "--locked", "--offline", "--", "preview",
               directory, "256", png, VIEW / "src/bin/room/archive.glb", VIEW / "examples/tide/wheel.glb"]
        initial = json.loads(run(cmd))
        require([m["cache"] for m in initial["models"]] == ["Built", "Built"], "expected uncached previews")
        original = png.read_bytes()
        warm = json.loads(run(cmd))
        require(all(m["cache"] == "Hit" for m in warm["models"]) and png.read_bytes() == original,
                "warm preview differs")
        cache = Path(directory) / (initial["models"][0]["id"] + ".gwb")
        damaged = bytearray(cache.read_bytes())
        damaged[42] ^= 1
        cache.write_bytes(damaged)
        repaired = json.loads(run(cmd))
        require([m["cache"] for m in repaired["models"]] == ["Built", "Hit"] and png.read_bytes() == original,
                "corrupt preview did not rebuild selectively")
        verify_png(png, (512, 256))
        return {"ids": [m["id"] for m in repaired["models"]]}


def bundle():
    import struct
    gw = ["cargo", "run", "--quiet", "--offline", "--locked", "--"]
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        root = Path(directory)
        original = VIEW / "src/bin/room/archive.glb"
        contents = original.read_bytes()
        size, = struct.unpack_from("<I", contents, 12)
        doc = json.loads(contents[20:20+size])
        model = root / "archive.gltf"
        vertices = root / "room geometry.bin"
        vertices.write_bytes(contents[28+size:])
        doc["buffers"][0]["uri"] = "room%20geometry.bin"
        texture = root / "cover.jpg"
        shutil.copyfile(GROUND / "rock_normal.jpg", texture)
        doc["images"] = [{"uri": texture.name}]
        model.write_text(json.dumps(doc))
        plan = root / "assets.json"
        plan.write_text(json.dumps({"version": 1, "nodes": {
            "hall": {"kind": "gltf", "files": {"scene": model.name}},
            "village": {"kind": "prefab", "children": {"hall": "hall"}},
            "neighbour": {"kind": "separate", "files": {"mesh": vertices.name}}
        }}))
        previous = root / "before.json"
        before = json.loads(run(gw + ["assets", plan]))
        previous.write_text(json.dumps(before))
        require(before["discovered"]["hall"] == {"scene/buffers/0": vertices.name,
                "scene/images/0": texture.name}, "missing model references")
        shutil.copyfile(GROUND / "grass_normal.jpg", texture)
        diff = json.loads(run(gw + ["assets", plan, previous]))
        require(diff["changed"] == ["hall", "village"], "texture did not propagate selectively")
        output = root / "packed.glb"
        args = gw + ["bundle", root, model.name, output]
        report = json.loads(run(args))
        packed = output.read_bytes()
        release = root / "release"
        publish = gw + ["assets","build",plan,release]
        built = json.loads(run(publish))
        objects = release / "objects"
        index = json.loads((objects / built["generation"]).read_bytes())
        blob = index["nodes"]["hall"]["files"]["scene"]
        require((objects / blob).read_bytes() == packed, "release lost bundled model resources")
        texture.write_bytes(b"invalid image")
        failed = subprocess.run(publish, cwd=ROOT, capture_output=True, timeout=60)
        require(failed.returncode != 0 and (release / "current").read_text() == built["generation"],
                "failed import changed the current package")
        vertices.unlink()
        texture.unlink()
        require(json.loads(run(gw + ["assets","verify",release]))["files"] == 2,
                "model required loose source files")
        source = json.loads(run(gw + ["inspect", original]))
        result = json.loads(run(gw + ["inspect", output]))
        require(source == result and len(result["clips"]) > 0, "round trip changed the model")
        require(contents[28+size:28+size+doc["buffers"][0]["byteLength"]] in packed,
                "geometry or animation bytes changed")
        failed = subprocess.run(args, cwd=ROOT, capture_output=True, timeout=60)
        require(failed.returncode != 0 and output.read_bytes() == packed, "failed bundle replaced good output")
        return {"bytes": report["bytes"], "nodes": len(result["nodes"]), "clips": result["clips"],
                "invalidated": diff["changed"]}


def network_recovery():
    run(["cargo", "run", "--quiet", "--locked", "--offline",
         "-p", "gw-replica", "--example", "bridge_session"])
    data = run(["cargo", "run", "--quiet", "--locked", "--offline", "--",
                "network", "verify", "examples/network/recovery.json"])
    trace = json.loads(data)
    require(trace["dropped"] == 1 and trace["gaps"] == 1 and trace["through"] == 45,
            "unexpected recovery summary")
    require([(event["at_ms"], event["result"], event["through"]) for event in trace["events"]] == [
        (0, "ready", 40), (5, "gap", None), (7, "waiting", None), (9, "waiting", None),
        (35, "incomplete", None), (41, "stale", None), (72, "replayed", 44),
        (82, "ignored", 44), (93, "applied", 45)], "incomplete or stale state published")
    (OUT / "network.json").write_bytes(data)
    return {"gaps": trace["gaps"], "through": trace["through"]}


def scene_merge():
    cmd = ["cargo", "run", "--quiet", "--offline", "--locked", "--", "scene"]
    base = ROOT / "games/room/instances.json"
    original = base.read_bytes()
    with tempfile.TemporaryDirectory() as tmp:
        a, b, result = [Path(tmp) / name for name in ("a.json", "b.json", "merged.json")]
        for file, root, x in [(a, "east", 2.6), (b, "entrance", 0.25)]:
            file.write_bytes(run([*cmd, "set-local", base, root, json.dumps({"position":[x,0,0]})]))
        result.write_bytes(run([*cmd, "merge", base, a, b]))
        require(result.read_bytes() == run([*cmd, "merge", base, b, a]), "merge depends on branch order")
        diff = json.loads(run([*cmd, "diff", base, result]))
        nodes = {e["path"]: e["after"]["world"]["position"] for e in diff["resolved"]}
        require(len(nodes) == 6 and abs(nodes["east/frame/gate"][0] - 2.6) < 1e-6 and
                nodes["entrance/frame/gate"][0] == 0.25, "lost nested transform")
        b.write_bytes(run([*cmd, "set-local", base, "east", '{"position":[1,0,0]}']))
        try:
            run([*cmd, "merge", base, a, b])
        except subprocess.CalledProcessError as error:
            require(not error.stdout and b"/instances/by_id/east/local/position" in error.stderr,
                    "missing identity conflict")
        else:
            raise ValueError("two edits to the same position must conflict")
    require(base.read_bytes() == original, "source scene changed")
    (OUT / "scene-diff.json").write_text(json.dumps(diff, indent=2))
    return {"entities":len(nodes), "changes":diff["authored"]}


def navmesh():
    """Bake the two-storey sample level and ask it four route questions."""
    image = OUT / "navmesh.png"
    image.unlink(missing_ok=True)
    data = json.loads(run(["cargo", "run", "--quiet", "--locked", "--offline", "--",
                           "navmesh", "games/room/navmesh.json", "--image", image]))
    door, detour, stairs, roof = data["routes"]
    require(data["pieces"] == 4 and data["rectangles"] < 200 and data["floor_cells"] > 15000,
            "unexpected floor layout")
    require(door["ok"] and 35 < door["length"] < 37.5 and abs(door["points"][-1][1]-3) < 0.11,
            "route through the door to the upper deck is wrong")
    require(any(abs(p[0]) < 0.8 and abs(p[2]) < 1 for p in door["points"]), "route missed the door")
    require(detour["ok"] and 53 < detour["length"] < 57 and
            any(abs(p[0]) < 0.8 and 10 < p[2] < 12 for p in detour["points"]),
            "a closed door did not send the route through the far doorway")
    require(stairs["ok"] and abs(stairs["points"][-1][1]-1.2) < 0.11 and stairs["length"] < 31,
            "route up the stairs is wrong")
    require(roof == {"ok": False, "reason": "Unreachable", "ms": roof["ms"]}, "a pillar top was reachable")
    verify_png(image, tuple(data["image_size"]))


def physics():
    data = run(["cargo", "run", "--quiet", "--locked", "--offline", "--",
                "physics", "verify", "games/room/physics.json"])
    samples = {s["tick"]: s for s in json.loads(data)["checkpoints"]}
    require({"bodies": ["crate", "landing"], "sensor": True} in samples[30]["pairs"],
            "falling crate missed landing sensor")
    for name, height in [("crate", 0.5), ("ball", 0.15)]:
        state = samples[300]["states"][name]
        require(state["sleeping"] and abs(state["position"][1]-height) < 0.01,
                f"{name} did not settle on the floor")
    require(samples[0]["hits"][0]["fraction"] < samples[300]["hits"][0]["fraction"],
            "probe did not track the falling crate")
    require(abs(samples[300]["states"]["leaf"]["position"][1]-1.5) < 0.015,
            "hinge did not stop at its angular limit")
    require([hit["id"] for hit in samples[300]["hits"][1:]] == ["leaf", "floor"],
            "masked probes did not distinguish gate from floor")
    require("landing" not in samples[335]["states"] and samples[335]["states"]["crate"]["position"][1] > 2,
            "time-ordered actions did not wake the crate and remove the sensor")
    transitions = [event["entered"] for event in json.loads(data)["contacts"]
                   if 300 < event["tick"] < 335 and event["pair"]["bodies"] == ["crate", "landing"]]
    require(transitions == [True, False], "missed a sensor crossing between checkpoints")
    (OUT / "physics.json").write_bytes(data)
    joints = run(["cargo", "run", "--quiet", "--locked", "--offline", "--",
                  "physics", "verify", "examples/joints.json"])
    frames = {f["tick"]: f["states"] for f in json.loads(joints)["checkpoints"]}
    require(abs(frames[90]["weight"]["position"][1] - 2.55) < 0.01
            and frames[120]["weight"]["position"][1] < 1.5, "slider or release failed")
    require(3.3 < frames[120]["chime"]["position"][1] < 3.4
            and 3 < frames[30]["bell"]["position"][1] < 3.2, "spring or ball failed")
    (OUT / "joints.json").write_bytes(joints)
    return {"sha256": hashlib.sha256(data).hexdigest(), "ticks": max(samples)}


def turntable():
    data = run(["cargo", "run", "--quiet", "--locked", "--offline", "--",
                "physics", "verify", "games/room/turntable.json"])
    samples = {c["tick"]: c["characters"] for c in json.loads(data)["checkpoints"]}
    outer = {i: c["outer"] for i, c in samples.items()}
    require(all(abs(a-b) < 0.001 for a,b in zip(outer[2]["movement"]["feet"], [0.5, 0.005, 1.])),
            "passenger did not turn with support")
    require(outer[3]["carry_blocked"] and outer[3]["penetrating"] == ["lift"]
            and outer[3]["platform"] is None and "beam" in outer[3]["movement"]["contacts"],
            "missing blocked lift report")
    require(not outer[4]["penetrating"] and outer[4]["movement"]["feet"][1] > 0.18
            and outer[25]["platform"] == "lift" and not outer[25]["penetrating"],
            "passenger did not recover after lift descent")
    require(all(c["center"]["platform"] == "lift" and not c["center"]["penetrating"]
                and not c["center"]["carry_blocked"] for c in samples.values()),
            "obstruction affected the wrong passenger")
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        protected = Path(directory) / "lift.json"
        case = json.loads((ROOT / "games/room/turntable.json").read_text())
        protected.write_text(json.dumps(dict(case, protect_passengers=["lift"])))
        safe = run(["cargo", "run", "--quiet", "--locked", "--offline", "--",
                    "physics", "verify", protected])
    replay = json.loads(safe)
    require(replay["holds"] == [{"tick": 3, "platform": "lift", "blocked":
            {"passenger": "outer", "contacts": ["beam"]}}], "incorrect lift hold reason")
    require(all(not c["penetrating"] and c["platform"] == "lift"
                for frame in replay["checkpoints"] for c in frame["characters"].values()),
            "lift moved through a protected passenger")
    (OUT / "turntable-protected.json").write_bytes(safe)
    (OUT / "turntable.json").write_bytes(data)
    return {"sha256": hashlib.sha256(data).hexdigest(), "ticks": max(samples)}


def planar():
    command = ["cargo", "run", "--quiet", "--locked", "--offline", "--", "physics2d"]
    scene = "examples/station/dynamics.json"
    result = json.loads(run([*command, "verify", scene]))
    replay = run([*command, "trace", scene])
    trace = json.loads(replay)
    frames = trace["checkpoints"]
    require(len(frames)==106 and trace["tile_boxes"] == len(trace["tiles"]) == 34, "station geometry changed")
    require(result["contacts"] == trace["contacts"] and
            all(frames[s["tick"]] == s for s in result["checkpoints"]), "2D sampling changed physics")
    scanner = [(e["tick"], e["entered"]) for e in trace["contacts"] if e["pair"]["sensor"]]
    require(scanner == [(8, True), (15, False), (49, True), (56, False)], "scanner events differ")
    hit = frames[0]["hits"][0]
    require(hit["id"]=="tile/17" and abs(hit["fraction"]-.1875)<.0001, "station sweep missed wall")
    require(abs(frames[39]["states"]["cargo"]["position"][0]-4.75)<.002 and
            abs(frames[-1]["states"]["cargo"]["position"][0]-.25)<.002, "cargo escaped map")
    require(frames[25]["states"]["crate"]["position"][1]<7, "platform did not move crate")
    folder = ROOT / "target/physics-replays"
    folder.mkdir(exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=folder, delete=False) as stream:
        stream.write(replay)
    Path(stream.name).replace(folder/"station.json")
    return {"sha256":hashlib.sha256(replay).hexdigest(), "events":len(trace["contacts"]),
            "frames":len(frames), "viewer":"http://127.0.0.1:7463/physics#station/24"}


def passenger():
    data = run(["cargo", "run", "--quiet", "--locked", "--offline", "--",
                "physics", "verify", "games/room/ferry.json"])
    frames = {c["tick"]: c["characters"]["traveller"] for c in json.loads(data)["checkpoints"]}
    def feet(tick):
        return frames[tick]["movement"]["feet"]
    require(frames[2]["platform"] == "ferry" and abs(feet(2)[0]-1) < 0.002,
            "passenger did not travel with the platform")
    require(not frames[26]["movement"]["grounded"] and 0.83 < feet(26)[1] < 0.87,
            "jump arc missed its expected height")
    require("pier" in frames[60]["movement"]["contacts"] and abs(feet(60)[0]-3.9) < 0.01,
            "passenger lost speed at the seam")
    require("wall" in frames[90]["movement"]["contacts"] and 4.62 < feet(100)[0] < 4.65,
            "passenger failed to stop at the wall")
    (OUT / "ferry.json").write_bytes(data)
    return {"sha256": hashlib.sha256(data).hexdigest(), "ticks": max(frames)}


def packages():
    import game_package as package
    run([sys.executable, "tools/test_game_package.py"])
    run([sys.executable, "-m", "unittest", "discover", "-s", "tools", "-p", "test_frame_budget.py"])
    reports = {}
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        work = Path(directory)
        for game in ("room",):
            root = work / ("install " + game)
            spec = ROOT / "games" / game / "package.json"
            binary = VIEW / "target/debug" / game
            archive = work / (game + ".zip")
            info = package.build(spec, binary, archive)
            active = package.manage(root, "install", archive)
            require(info["build"] == active["build"], "installed build mismatch")
            reports[game] = active["build"]
            play = root / "current/play"
            run([play, "--demo", "--verify-only", "--checkpoint", "50", "--out", "before"], work)
            update = json.loads(spec.read_bytes())
            update["version"] += "-update"
            update["files"] = {k: str(spec.parent / v) for k, v in update["files"].items()}
            update["files"]["levels/courtyard.json"] = str(spec.parent / "courtyard.json")
            updated = work / "update.json"
            updated.write_text(json.dumps(update))
            package.build(updated, binary, archive)
            changed = package.manage(root, "install", archive)
            require(changed["build"] != active["build"], "missing content update")
            for phase in ("after", "restored"):
                if phase == "restored":
                    require(package.manage(root, "rollback") == active, "failed to restore release")
                run([play, "--demo", "--verify-only", "--resume", "before/checkpoint-50.json",
                     "--out", phase], work)
                expected = (work / "before/recording.jsonl").read_bytes().splitlines()[51:]
                actual = (work / phase / "recording.jsonl").read_bytes().splitlines()[1:]
                require(actual == expected, f"{phase} save changed the route")
    return reports


def room_replay():
    with tempfile.TemporaryDirectory(dir=OUT) as directory:
        evidence = Path(directory) / "screenshots"
        run([sys.executable, "tools/room-check.py", "--binary", VIEW/"target/debug/room",
             "--evidence", evidence])
        shots = sorted(evidence.glob("room-*.png"))
        require(len(shots) == 14, "expected 14 replay images")
        for path in shots:
            verify_png(path, (1008, 630))
            path.replace(OUT / path.name)
    return {"ticks": 420, "matched_images": len(shots)}


def typography():
    paths = [OUT / f"names-{scale}x.png" for scale in [1, 2]]
    for path in paths:
        path.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "typography"], VIEW, GW_FONT_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 1 passed;") == 1, "expected typography test")
    for scale, path in enumerate(paths, 1):
        verify_png(path, (840 * scale, 530 * scale))


def opengl():
    run(CARGO + ["--test", "resolution", "--", "--test-threads=5"], VIEW, WGPU_BACKEND="gl")
    # The GLSL translator treats comparison samplers differently from raw
    # depth reads. Exercise both in real draws, including the HDR chain.
    run(CARGO + ["--test", "lighting", "--test", "paint", "--test", "effects",
                 "--test", "world_scenes", "--test", "detail", "--test", "shadows",
                 "--", "--test-threads=1", "terrain_ridge", "generated_levels",
                 "block_textures", "cooked_dds", "thin_scattering",
                 "rectangular_light", "projected_decals_and_advanced_layers_restore_pixels",
                 "material_decals", "painted_decals",
                 "trimmed_sun_maps_match_full_maps", "live_gpu_trace_tracks_optional_passes",
                 "screen_space_indirect", "baked_emitter_survives_offscreen", "opaque_screen_reflections",
                 "lens_history_focus_and_cuts", "volume_depth_respects_painted_holes"],
        VIEW, WGPU_BACKEND="gl")


def lighting():
    """Local lights, their shadows, flames, interiors, the post chain and the open air's palette on real pixels."""
    names = {"overhead-point.png": (1008, 630), "overhead-spot.png": (1008, 630),
             "night-unlit.png": (1008, 630), "night-lights.png": (1008, 630),
             "night-post.png": (1008, 630), "night-post-2016.png": (2016, 1260),
             "interior.png": (1008, 630), "overhead-shadows.png": (1008, 630),
             "hearth-shadows.png": (1008, 630), "palette.png": (1920, 800),
             "static-probe.png": (1008, 630), "polished-floor.png": (1008, 630),
             "haze.png": (1920, 600), "hearth-fire.png": (1920, 480)}
    names.update({f"{name}.png": (1008, 630) for name in ("probe", "probe-blend", "soft-cascades", "contact", "shaft", "lake", "sun", "moon", "puddles", "rain", "winter", "weathering", "focus")})
    names.update({f"bounce-{kind}.png": (385, 241) for kind in ("off", "red", "blue", "barrier")})
    names["tilt-shift.png"] = (320, 200)
    names["streamed-terrain.png"] = (400, 250)
    names["ground-tints.png"] = (800, 450)
    names["baked-land.png"] = (480, 300)
    names["film-night.png"] = (480, 300)
    names.update({f"assembly-{stage}.png": (480, 300) for stage in ("mid", "end", "wheel")})
    for name in names:
        (OUT / name).unlink(missing_ok=True)
    data = run(CARGO + ["--test", "lighting"], VIEW, GW_LIGHT_PREVIEWS=str(OUT))
    counts = re.findall(rb"test result: ok\. (\d+) passed; 0 failed;", data)
    require(len(counts) == 1 and int(counts[0]) >= 26, "expected at least 26 lighting tests")
    for name, size in names.items():
        verify_png(OUT / name, size)


def level():
    """Validate solid geometry, round-trip bindings, and replay the playable level."""
    run(CARGO + ["-p", "gw-assets", "blockout::"])
    run(CARGO + ["--example", "tide"], VIEW)
    cargo = ["cargo", "run", "--quiet", "--offline", "--locked"]
    gw = cargo + ["--", "level"]
    with tempfile.TemporaryDirectory(dir=OUT) as folder:
        work = Path(folder)
        compiled = work / "packed level.glb"
        scene = json.loads(run(gw + [VIEW / "examples/tide/vault.json", compiled]))
        require(scene["colliders"] and scene["markers"] and scene == json.loads(run(gw + [compiled])),
                "the packed level lost scene bindings")
        bundled = work / "bundled.glb"
        run(cargo + ["--", "bundle", work, compiled.name, bundled])
        require(json.loads(run(gw + [bundled])) == scene, "bundling lost colliders or markers")
        trace = work / "trace.jsonl"
        run(cargo + ["--example", "tide", "--", "--trace", trace, "--record", work / "frames",
                     "--frames", "18", "--fps", "1"], VIEW)
        states = [json.loads(row)["detail"] for row in trace.read_text().splitlines()[1:]]
        require(len(states) == 18 and sorted(set(s["collected"] for s in states)) == [0, 1, 2, 3]
                and all(s["gate"] == 0 for s in states if s["collected"] < 3)
                and states[-1]["gate"] == 1 and states[-1]["escaped"], "incomplete Tide Vault route")
        shots = []
        for i in [0, 5, 10, 14, 17]:
            name = f"tide-{i:02}.png"
            shutil.copyfile(work / "frames" / f"{i:05}.png", OUT / name)
            shots.append(verify_png(OUT / name, (1280, 800)))
        require(len(set(shots)) == len(shots), "duplicate Tide Vault images")


def painted():
    """Materials on rigid and skinned models, on real pixels: maps, cutouts, glow, see-through and rounded shading."""
    run(CARGO + ["--test", "texture_cli"], VIEW)
    pictures = ["painted-models.png", "surface-kinds.png", "surface-kinds-night.png"]
    panels = ["rect-polished.png", "rect-matte.png"]
    for name in pictures + panels + ["layered-panel.png", "cooked-models.png"]:
        (OUT / name).unlink(missing_ok=True)
    data = run(CARGO + ["--test", "paint"], VIEW, GW_PAINT_PREVIEWS=str(OUT))
    counts = re.findall(rb"test result: ok\. (\d+) passed; 0 failed;", data)
    require(len(counts) == 1 and int(counts[0]) >= 23, "expected at least 23 material tests")
    verify_png(OUT / "cooked-models.png", (320, 200))
    require(len({verify_png(OUT / name, (321, 201)) for name in panels}) == 2,
            "panel roughness did not change the highlight")
    verify_png(OUT / "layered-panel.png", (320, 200))
    for name in pictures:
        verify_png(OUT / name, (960, 600))


def shapes():
    """Shape keys and hide masks on skinned models: a weight shows at the next update, moved joints take the skeleton along, light follows the new shape, and a worn part hides what it covers."""
    pictures = ["shape-keys.png", "hide-mask.png"]
    for name in pictures:
        (OUT / name).unlink(missing_ok=True)
    data = run(CARGO + ["--test", "shape"], VIEW, GW_SHAPE_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 5 passed; 0 failed; 1 ignored;") == 1, "expected five shape tests")
    for name in pictures:
        verify_png(OUT / name, (960, 600))


def shadows():
    """Sun shadows at a distance in up to three cascades: far casters, byte-identical default, snapped edges, no acne, seamless joins and a side-by-side preview."""
    path = OUT / "far-shadows.png"
    path.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "shadows"], VIEW, GW_SHADOW_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 8 passed; 0 failed; 1 ignored;") == 1, "expected eight shadow tests")
    verify_png(path, (1920, 600))


def distance():
    """Long views: walk camera near plane and skipping bounded instances too small to see in the camera and sun maps."""
    path = OUT / "long-view.png"
    path.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "distance"], VIEW, GW_DISTANCE_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 6 passed; 0 failed; 1 ignored;") == 1, "expected six distance tests")
    verify_png(path, (1920, 600))


def detail():
    """Lower-detail stand-in models for small instances in camera and sun passes, picking, and a side-by-side preview."""
    path = OUT / "stand-ins.png"
    path.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "detail"], VIEW, GW_DETAIL_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 10 passed; 0 failed; 1 ignored;") == 1, "expected ten detail tests")
    verify_png(path, (1920, 600))
def buttons():
    """Styled button faces for normal, hover, pressed and disabled states across clickable engine controls, with byte-identical default output."""
    picture = OUT / "button-states.png"
    picture.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "buttons"], VIEW, GW_BUTTON_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 5 passed; 0 failed; 0 ignored;") == 1, "expected five button tests")
    verify_png(picture, (960, 600))
def world_scenes():
    """Render two linked gates, test triggers and verify pixel and mixer cleanup."""
    picture = OUT / "waygates.png"
    picture.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "world_scenes"], VIEW, GW_WORLD_PREVIEWS=str(OUT))
    require(b"test result: ok." in data, "world scene tests failed")
    verify_png(picture, (1280, 800))


def ui_scenes():
    """Load, lay out and interact with the reusable inventory panel. Check rendered scroll clipping."""
    picture = OUT / "inventory.png"
    picture.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "ui_scenes"], VIEW, GW_UI_PREVIEWS=str(OUT))
    require(b"test result: ok." in data, "UI scene tests failed")
    verify_png(picture, (1440, 900))


def occlusion():
    """Screen-space ambient occlusion in the post chain: contacts and corners, open surfaces and sky, no halos, distance fade, byte-identical off, MSAA, HUD, fire, holding still under a drifting camera, and a side-by-side preview."""
    path = OUT / "ambient-occlusion.png"
    path.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "occlusion"], VIEW, GW_OCCLUSION_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 10 passed; 0 failed; 1 ignored;") == 1, "expected ten occlusion tests")
    verify_png(path, (1920, 600))


def art():
    """HUD picture sets larger than a device's texture-array layer limit, tiled across layers with byte-identical untiled output."""
    picture = OUT / "art-set.png"
    picture.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "art"], VIEW, GW_ART_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 6 passed; 0 failed; 0 ignored;") == 1, "expected six art tests")
    verify_png(picture, (960, 600))
def ability_effects():
    """World-space ability effects: beams, ribbon trails, sprite sheets and travelling arcs, depth/haze/bloom/blending, determinism, bounded pools and a three-panel preview."""
    path = OUT / "ability-effects.png"
    path.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "effects"], VIEW, GW_EFFECT_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 19 passed; 0 failed; 2 ignored;") == 1, "expected nineteen ability effect tests")
    verify_png(path, (1920, 600))


def cuts():
    """Screen-space window and upright roof cut for seeing the hero inside buildings, on real pixels."""
    path = OUT / "building-cuts.png"
    path.unlink(missing_ok=True)
    data = run(CARGO + ["--test", "cuts"], VIEW, GW_CUT_PREVIEWS=str(OUT))
    require(data.count(b"test result: ok. 10 passed; 0 failed; 1 ignored;") == 1, "expected ten building cut tests")
    verify_png(path, (1920, 600))


def starter(window=False):
    with tempfile.TemporaryDirectory(prefix="gw project ") as tmp:
        game = Path(tmp) / "signal"
        create = ["cargo", "run", "--offline", "--locked", "--quiet", "--", "new", game]
        info = json.loads(run(create))
        require(info["template"] == "arcade", "unexpected project type")
        inspector = ROOT / "target/debug/gw"
        inspect = [inspector, "project", game]
        metadata = json.loads(run(inspect))
        case = metadata["checks"]["complete_route"]
        require(case["ticks"] == 320 and len(case["assertions"]) == 7, "invalid starter metadata")
        source = game / "src/main.rs"
        source.write_text(source.read_text() + "\n// local edit\n")
        require(json.loads(run(inspect))["sha256"]["src/main.rs"] != metadata["sha256"]["src/main.rs"],
                "starter source edit not detected")
        try:
            run(create)
        except subprocess.CalledProcessError:
            require(source.read_text().endswith("// local edit\n"), "starter overwrote local edits")
        else:
            raise AssertionError("starter reused an existing directory")
        env = {"CARGO_TARGET_DIR": str(VIEW / "target")}
        run(["cargo","test","--offline","--quiet"],game,**env)
        cmd = ["cargo","run","--locked","--offline","--quiet","--","--check","route.json"]
        report = json.loads(run(cmd + ["frames"],game,**env))
        require(report["passed"] and len(report["frames"]) == 5, "starter route failed")
        images = []
        for row in report["frames"]:
            path = OUT / ("starter-" + row["image"])
            shutil.copyfile(game / "frames" / row["image"], path)
            images.append(verify_png(path, (2016,1260)))
        require(len(set(images)) == 5, "starter frames repeat")
        if window:
            run(["bash","tools/starter-window.sh",VIEW / "target/debug/gw-signal", inspector], timeout=45)
        route = game / "route.json"
        case = json.loads(route.read_text())
        case["frames"][1]["expect"]["/linked"] = 7
        route.write_text(json.dumps(case))
        try:
            run(cmd,game,**env)
        except subprocess.CalledProcessError as error:
            diff = json.loads(error.stdout)["failures"]
            require(diff == [{"index":1,"tick":80,"path":"/linked","expected":7,"actual":1,"missing":False}],
                    "starter lost failure context")
        else:
            raise AssertionError("starter accepted incorrect route")
        for invalid in ['{"version":1,"frames":[{"ticks":1,"expect":{"/bad":0}}]}',
                        '{"version":1,"frames":[{"ticks":1,"stick":[2,0]}]}']:
            route.write_text(invalid)
            try:
                run(inspect)
            except subprocess.CalledProcessError:
                continue
            raise AssertionError("invalid project case accepted")
        return report


def effects():
    cue = VIEW / "effects/arrival.json"
    run(["cargo", "build", "--locked", "--offline", "--bin", "effect"], VIEW)
    binary = VIEW / "target/debug/effect"

    def simulate(*opts):
        return json.loads(run([binary, cue, *opts]))

    path = OUT / "arrival-26.png"
    path.unlink(missing_ok=True)
    frame = simulate("--ticks", "26", "--png", path)
    verify_png(path, (1440, 900))
    require(frame["alive"] == 78 and frame["dropped"] == 0, "incorrect particle birth timing")
    low = simulate("--ticks", "26", "--budget", "8")
    require(low["alive"] == 8 and low["dropped"] == 70, "particle budget violation")
    for rate in (30, 60, 120):
        end = simulate("--hz", str(rate), "--ticks", str(2 * rate))
        require(not end["emitting"] and end["alive"] == 0 and end["peak"] == 82,
                f"cue lifetime varies at {rate} Hz")
    return {"cue": frame, "limited": low}


def source_snapshot():
    """Fingerprint local code and checked-in inputs including untracked work."""
    roots = [ROOT / "crates", ROOT / "games", ROOT / "tools"]
    files = [ROOT / "Cargo.toml", ROOT / "Cargo.lock", ROOT / "examples/station/station.txt"]
    files.extend((ROOT / "crates/gw/templates/arcade" / name for name in ("README.md","Cargo.toml.in")))
    for root in roots:
        for folder, dirs, names in os.walk(root):
            dirs[:] = [d for d in dirs if d not in ("target", ".git", "__pycache__", ".godot", "node_modules")]
            for name in names:
                path = Path(folder) / name
                if not path.is_symlink() and path.suffix in {
                    ".rs", ".wgsl", ".py", ".sh", ".toml", ".lock", ".json", ".yaml",
                    ".glb", ".gltf", ".bin", ".jpeg", ".jpg", ".png", ".ttf", ".ogg", ".wav", ".js", ".css", ".html",
                }:
                    files.append(path)
    return {str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(files) if path.is_file()}


def select(stages, requested):
    available = {name: needs for name, _, needs in stages}
    wanted = set(requested or available.keys())
    missing = wanted - available.keys()
    if missing:
        raise ValueError(f"unavailable checks {sorted(missing)}")
    for name, _, needs in reversed(stages):
        if name in wanted:
            wanted.update(needs)
    return [stage for stage in stages if stage[0] in wanted]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--logic-only", action="store_true", help="omit GPU captures and room image replay")
    parser.add_argument("--gl", action="store_true", help="also test OpenGL resizing, lighting and effects")
    parser.add_argument("--window", action="store_true", help="also exercise the starter's window inside Xvfb")
    parser.add_argument("--only", action="append", metavar="CHECK", help="run a stage and its prerequisites, repeatable")
    parser.add_argument("--characters", action="store_true",
                        help="qualify the eight character systems and playable tavern together")
    parser.add_argument("--list", action="store_true", help="show selected stages and prerequisites without running")
    parser.add_argument("--baseline", type=Path, help="compare deterministic captures against a completed report")
    parser.add_argument("--identical", action="store_true", help="fail if selected captures differ, are absent or missing from the baseline")
    args = parser.parse_args()
    if args.characters and (args.only or args.logic_only):
        parser.error("--characters requires the full character selection")
    if (args.window or args.gl) and args.logic_only:
        parser.error("--window and --gl need graphics")
    if args.identical and not args.baseline:
        parser.error("--identical requires --baseline")
    report = {"started_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "checks": {}}

    history = OUT / "history"
    archive = history / f"{time.time_ns()}-{os.getpid()}.json"
    report.update(archive=str(archive.relative_to(ROOT)), visual_version=1)

    def save():
        for path in [archive, OUT / "run.json"]:
            tmp = path.with_suffix(f".{os.getpid()}.tmp")
            tmp.write_text(json.dumps(report, indent=2) + "\n")
            tmp.replace(path)

    stages = []

    def check(name, fn, needs=()):
        stages.append((name, fn, needs))

    def execute(name, fn, needs):
        CAPTURES.clear()
        item = report["checks"][name] = {"status": "running"}
        save()
        before = time.monotonic()
        try:
            failed = [n for n in needs if report["checks"][n]["status"] != "passed"]
            if failed:
                item.update(status="blocked", dependencies=failed)
                return
            result = fn()
            item["status"] = "passed"
            if isinstance(result, dict):
                item["evidence"] = result
        except subprocess.CalledProcessError as exc:
            item.update(status="failed", exit_code=exc.returncode, command=list(map(str, exc.cmd)))
            sys.stderr.write((exc.stdout + exc.stderr)[-2500:].decode(errors="replace"))
        except (subprocess.TimeoutExpired, OSError, ValueError, KeyError) as exc:
            item.update(status="failed", reason=str(exc))
        except Exception as exc:
            item.update(status="failed", reason=type(exc).__name__)
            raise
        finally:
            if CAPTURES:
                item["captures"] = CAPTURES.copy()
            item["seconds"] = round(time.monotonic()-before, 3)
            print(name, item["status"], item["seconds"], flush=True)
            save()

    check("disk", lambda: require(shutil.disk_usage(ROOT).free > 1_500_000_000, "insufficient build space"))
    check("frame-report", lambda: run([sys.executable,"-m","unittest","test_frame_report"], ROOT / "tools"), ["disk"])
    check("visual-history", lambda: run([sys.executable,"-m","unittest","test_visual_history"], ROOT / "tools"), ["disk"])
    check("core", lambda: run(CARGO + ["--workspace"]), ["disk"])
    check("typography", typography, ["disk"])
    check("save-interruption", lambda: run(CARGO + ["--test","interrupted"], VIEW), ["core"])
    check("network-recovery", network_recovery, ["core"])
    check("scene-merge", scene_merge, ["core"])
    check("navmesh", navmesh, ["core"])
    check("physics2d", planar, ["core"])
    check("physics", physics, ["core"])
    check("passenger", passenger, ["core"])
    check("turntable", turntable, ["core"])
    check("cook", cook, ["core"])
    check("bundle", bundle, ["core"])
    check("thumbnails", thumbnails, ["core"])
    render_cases = [] if args.logic_only else ["--test", "resolution"]
    check("renderer", lambda: run(CARGO + ["--lib", "--bin", "room", "--test", "timeline"] + render_cases, VIEW), ["disk"])
    if not args.logic_only:
        if args.gl:
            check("opengl", opengl, ["disk"])
        check("lighting", lighting, ["renderer"])
        check("painted", painted, ["renderer"])
        check("level", level, ["disk"])
        check("shapes", shapes, ["renderer"])
        check("shadows", shadows, ["renderer"])
        check("distance", distance, ["renderer"])
        check("detail", detail, ["renderer"])
        check("buttons", buttons, ["renderer"])
        check("ui-scenes", ui_scenes, ["renderer"])
        check("world-scenes", world_scenes, ["renderer"])
        check("occlusion", occlusion, ["renderer"])
        check("art", art, ["renderer"])
        check("ability-effects", ability_effects, ["renderer"])
        check("cuts", cuts, ["renderer"])
        check("starter", lambda: starter(args.window), ["renderer","core"])
        check("forest", lambda: run([sys.executable, "-B", "tools/qualify_forest.py", "--render"]),
              ["renderer", "core"])
        check("long-road", lambda: run([sys.executable, "-B", "tools/road_package.py", "--render"],
                                     timeout=1200, CARGO_NET_OFFLINE="true"), ["renderer", "core"])
        check("preview-install", lambda: run([sys.executable, "-B", "tools/test_preview_install.py"]))
        check("adapter-report", lambda: run([sys.executable, "-B", "tools/test_shattered_hardware.py"]))
        check("kingdom", lambda: run([sys.executable, "-B", "tools/road_package.py", "--kingdom", "--render"],
                                   timeout=1200, CARGO_NET_OFFLINE="true"), ["renderer", "core", "preview-install"])
        check("shattered", lambda: run([sys.executable, "-B", "tools/road_package.py", "--shattered", "--render"],
                                     timeout=1200, CARGO_NET_OFFLINE="true"), ["renderer", "core", "preview-install", "adapter-report"])
        check("sample-build", lambda: run(["cargo","build","--locked","--offline","--bin","room"],VIEW), ["disk"])
        check("packages", packages, ["sample-build"])
        check("sample-replay", room_replay, ["sample-build"])
    if not args.logic_only:
        check("effects", effects, ["renderer"])
    if args.characters:
        import character_checks
        check("cast-foundations", lambda: character_checks.foundations(run))
        import character_scenarios
        character_scenarios.register(check, run, verify_png, ROOT, OUT / "cast" / archive.stem)
        args.only = [name for name, _, _ in stages if name.startswith("cast-")]
    try:
        selected = select(stages, args.only)
    except ValueError as exc:
        parser.error(str(exc))
    if args.list:
        for name, _, needs in selected:
            print(name, *needs, sep="\t")
        return 0
    if args.baseline:
        try:
            baseline = json.loads(args.baseline.read_text())
            require(isinstance(baseline, dict) and baseline.get("visual_version") == 1 and
                    baseline.get("passed") is True and not baseline.get("changed_during_run"),
                    "expected a successful report with stable sources and visual history")
            require(isinstance(baseline["checks"], dict), "invalid checks")
            for check_data in baseline["checks"].values():
                require(isinstance(check_data, dict) and isinstance(check_data.get("captures", {}), dict),
                        "invalid capture list")
                require(all(isinstance(d, str) and re.fullmatch("[a-f0-9]{64}", d)
                            for d in check_data.get("captures", {}).values()), "invalid baseline digest")
        except (OSError, ValueError, KeyError) as error:
            parser.error(str(error))
    history.mkdir(parents=True, exist_ok=True)
    before = source_snapshot()
    report.update(selected=[stage[0] for stage in selected],
                  source_sha256=hashlib.sha256(json.dumps(before,sort_keys=True).encode()).hexdigest())
    for stage in selected:
        execute(*stage)
    after = source_snapshot()
    report["changed_during_run"] = sorted(key for key in before.keys() | after.keys() if before.get(key) != after.get(key))
    if report["changed_during_run"]:
        print("Source changes during run", *report["changed_during_run"], sep="\n")
    report["finished_utc"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    report["passed"] = all(i["status"]=="passed" for i in report["checks"].values())
    if args.characters:
        issues = character_checks.assess(report["checks"], ROOT / "docs/character-reviews")
        report["character_issues"] = issues
        for area, problems in issues.items():
            print(f"{area} open — {', '.join(problems)}")
        if issues or report["changed_during_run"]:
            report["passed"] = False
    if args.baseline:
        try:
            diff = VISUAL.compare(baseline["checks"], report["checks"])
            diff["source_sha256"] = baseline.get("source_sha256")
            report["visual_comparison"] = diff
            print(f'{diff["identical"]} identical captures, {len(diff["changes"])} changed')
            for change in diff["changes"]:
                print(change["name"], change.get("url", "missing from one run"))
                metrics = change.get("difference", {})
                if metrics.get("status") == "measured":
                    print(f'  {metrics["changed"]}/{metrics["pixels"]} pixels, max delta {metrics["max_delta"]}, '
                          f'{metrics["above_one"]} above one level', metrics.get("url", ""))
            if args.identical and (diff["changes"] or not diff["identical"] or report["changed_during_run"]):
                report["passed"] = False
        except (ValueError, OSError) as error:
            report.update(passed=False, comparison_error=str(error))
            print(error, file=sys.stderr)
    save()
    print(archive)
    print(OUT / "run.json")
    return int(not report["passed"])


if __name__ == "__main__":
    raise SystemExit(main())
