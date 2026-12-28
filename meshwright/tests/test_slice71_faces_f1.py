"""Slice 71 (faces F1) end-to-end Python, report, points.json, Godot retarget, and timing tests."""

from __future__ import annotations

import json
import subprocess
import time
from pathlib import Path

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent


def _run_script(tmp_path: Path, name: str, code: str) -> tuple[dict, Path]:
    script = tmp_path / f"{name}.py"
    script.write_text(code, encoding="utf-8")
    out_dir = tmp_path / f"out_{name}"
    rep, _ = run_build(script, out_dir=out_dir, render="none", timeout=120)
    assert rep["ok"], rep.get("errors")
    return rep, out_dir


def test_face_bones_under_head_and_slice69_dials_move_them():
    base = mw.person("female", age=25, detail="medium")
    by = {b.name: b for b in base.rig.bones}
    for bname in ("LeftEye", "RightEye", "Jaw"):
        assert bname in by, f"missing face bone {bname}"
        assert by[bname].parent == "Head", f"{bname} parent={by[bname].parent!r}, expected 'Head'"
    # Eyes point forward along +Z rest gaze and carry per-socket gaze clamps
    for ename in ("LeftEye", "RightEye"):
        b = by[ename]
        dz = b.tail.z - b.head.z
        assert dz > 0.010, f"{ename} tail must point along +Z rest gaze (dz={dz:.4f})"
        gc = b.gaze_clamp
        assert gc is not None and len(gc) == 3, f"{ename} missing gaze_clamp: {gc}"
        assert gc[0] >= 18.0 and gc[1] >= 6.0 and gc[2] >= 6.0, f"{ename} invalid gaze_clamp {gc}"
    assert by["Jaw"].gaze_clamp is None

    # Over-rotated gaze pose is clamped on export to the bone's safe gaze cone
    over = mw.pose(LeftEye=("up", 60.0), RightEye=("up", -60.0))
    clip = mw.clip("gaze_over", 1.0, {0.0: over, 1.0: over})
    arts = mw._core._build_asset_artifacts(
        mw.asset("gaze_clamp_check", base, clips=[clip], style="neutral"),
        "none",
        None,
        None,
        "front",
        "neutral",
        "standard",
        None,
    )
    import math, struct
    glb = bytes(arts["glb"])
    jlen, _ = struct.unpack_from("<II", glb, 12)
    gl = json.loads(glb[20 : 20 + jlen])
    blob = glb[28 + jlen :]
    anim = gl["animations"][0]
    gc_yaw = by["LeftEye"].gaze_clamp[0]
    for ch in anim["channels"]:
        node_name = gl["nodes"][ch["target"]["node"]]["name"]
        if node_name in ("LeftEye", "RightEye"):
            sampler = anim["samplers"][ch["sampler"]]
            acc = gl["accessors"][sampler["output"]]
            bv = gl["bufferViews"][acc["bufferView"]]
            off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
            qx, qy, qz, qw = struct.unpack_from("<4f", blob, off)
            # Rotate +Z by q: (2*(xz+wy), 2*(yz-wx), 1-2*(xx+yy))
            dx = 2.0 * (qx * qz + qw * qy)
            dz = 1.0 - 2.0 * (qx * qx + qy * qy)
            yaw_deg = math.degrees(math.atan2(dx, dz))
            assert abs(abs(yaw_deg) - gc_yaw) < 0.2, (
                f"{node_name} yaw {yaw_deg:.2f} deg did not clamp to +/-{gc_yaw:.2f} deg"
            )
    # Jaw starts at TMJ hinge behind mouth and ends forward/down at chin tip
    jaw = by["Jaw"]
    assert jaw.tail.z > jaw.head.z + 0.030 and jaw.tail.y < jaw.head.y - 0.020

    # Slice 69 eye dials move LeftEye/RightEye bones
    eyes_moved = mw.person(
        "female",
        age=25,
        detail="medium",
        regions={"eyes": {"move": (0.004, 0.0, 0.0), "depth": 1.35}},
    )
    by_e = {b.name: b for b in eyes_moved.rig.bones}
    assert abs(by_e["LeftEye"].head.x - by["LeftEye"].head.x) > 0.001
    assert by_e["LeftEye"].head.z - by["LeftEye"].head.z < -0.002

    # Slice 69 chin/jaw dials move Jaw bone tail
    jaw_moved = mw.person(
        "female",
        age=25,
        detail="medium",
        regions={"chin": {"length": 1.35, "depth": 1.35}, "jaw": {"square": 0.8}},
    )
    by_j = {b.name: b for b in jaw_moved.rig.bones}
    d_tail = (
        (by_j["Jaw"].tail.x - jaw.tail.x) ** 2
        + (by_j["Jaw"].tail.y - jaw.tail.y) ** 2
        + (by_j["Jaw"].tail.z - jaw.tail.z) ** 2
    ) ** 0.5
    assert d_tail > 0.002, f"chin/jaw dials moved Jaw tail by only {d_tail*1000:.2f} mm"


def test_report_person_face_and_points_json_old_to_new(tmp_path: Path):
    rep, out_dir = _run_script(
        tmp_path,
        "f1_woman",
        """
import meshwright as mw

def build(seed):
    p = mw.person("female", age=25, detail="medium")
    return mw.asset("f1_woman", p)
""",
    )
    face = rep["person"]["face"]
    assert face["face_map_islands"] == 1
    assert face["bones"] == ["LeftEye", "RightEye", "Jaw"]
    assert face["eye_clearance_mm"] >= 0.50
    assert face["ear_standoff_mm"] >= 8.0
    assert face["ear_groove_depth_mm"] >= 4.0
    assert face["ear_lobe_free_mm"] >= 3.0
    assert face["rest_pupil_visible"] >= 0.999
    assert face["rest_iris_visible"] >= 0.65
    assert face["gaze_clamp_yaw_deg"] >= 18.0
    assert face["teeth_visible_at_rest"] == 0.0

    pts_path = Path(rep["files"]["points"])
    assert pts_path.exists()
    pts = json.loads(pts_path.read_text(encoding="utf-8"))
    o2n = pts.get("old_to_new")
    bp_count = int(pts["body_point_count"])
    assert isinstance(o2n, list) and len(o2n) > 6000
    assert all(isinstance(v, int) and 0 <= v < bp_count for v in o2n)
    # Unchanged navel (832) and nipple (17) keep identical _BODY_POINT IDs
    assert o2n[832] == 832
    assert o2n[17] == 17
    # L2 ("high") old_to_new map is also available and valid across all pre-F1 L2 body points
    o2n_hi = list(mw._core._person_old_to_new_body_points("high"))
    assert len(o2n_hi) > 25000
    assert o2n_hi[832] == 832 and o2n_hi[17] == 17
    assert all(0 <= v < 29265 for v in o2n_hi)


def test_godot_skeleton_profile_humanoid_maps_face_bones_and_retargets(tmp_path: Path):
    rep_m, _ = _run_script(
        tmp_path,
        "f1_man",
        """
import meshwright as mw

def build(seed):
    p = mw.person("male", age=25, detail="medium")
    return mw.asset("f1_man", p, style="neutral", clips=[p.clip("walk")])
""",
    )
    rep_f, _ = _run_script(
        tmp_path,
        "f1_woman",
        """
import meshwright as mw

def build(seed):
    p = mw.person("female", age=25, detail="medium")
    return mw.asset("f1_woman", p, style="neutral")
""",
    )
    man_glb = Path(rep_m["files"]["glb"])
    wom_glb = Path(rep_f["files"]["glb"])
    r = subprocess.run(
        [
            "godot",
            "--headless",
            "--script",
            str(REPO_ROOT / "tools" / "godot_rig_check.gd"),
            "--",
            str(man_glb),
            str(wom_glb),
            "walk",
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    assert r.returncode == 0, r.stdout + r.stderr
    lines = [ln for ln in r.stdout.splitlines() if ln.strip().startswith("{")]
    assert lines, r.stdout + r.stderr
    data = json.loads(lines[-1])
    for fname, prof in data["profiles"].items():
        assert prof["missing"] == [], f"{fname} missing required bones: {prof['missing']}"
        for fbone in ("LeftEye", "RightEye", "Jaw"):
            assert fbone not in prof["optional_missing"], (
                f"{fname}: Godot SkeletonProfileHumanoid did not map {fbone}: {prof['optional_missing']}"
            )
    assert data["retarget"]["ok"], data["retarget"]


def test_default_l1_build_under_1_2s():
    # Warm static caches (person_body.bin.z, canonical face map, subdiv topo) once.
    _ = mw.person("female", age=25, detail="medium")
    t0 = time.perf_counter()
    p = mw.person("female", age=25, detail="medium")
    t_person = time.perf_counter() - t0
    a = mw.asset("f1_timing", p, style="neutral")
    arts = mw._core._build_asset_artifacts(
        a, "none", None, None, "front", "neutral", "standard", None
    )
    t_neutral = time.perf_counter() - t0
    print(f"[timing] person={t_person:.3f}s, neutral_glb={t_neutral:.3f}s")
    assert len(bytes(arts["glb"])) > 10_000
    assert t_neutral < 1.2, f"default L1 person build took {t_neutral:.3f}s (>= 1.2s bar)"
