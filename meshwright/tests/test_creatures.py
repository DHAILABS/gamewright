"""End-to-end tests for Slice 6: bones, skeletons, lofts, skinning, clips, walk IK, filmstrips, checks, and Godot."""

from __future__ import annotations

import base64
import importlib.util
import json
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._core import _sample_bone_world_position
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_CHECK_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_SKEL_SCRIPT = REPO_ROOT / "tools" / "godot_skel_check.gd"
GODOT_BIN = shutil.which("godot")


def _parse_glb(path: Path) -> tuple[dict, bytes]:
    raw = path.read_bytes()
    assert raw[:4] == b"glTF"
    jlen = struct.unpack("<I", raw[12:16])[0]
    gltf = json.loads(raw[20 : 20 + jlen].decode("utf-8"))
    bin_off = 20 + jlen
    blen = struct.unpack("<I", raw[bin_off : bin_off + 4])[0]
    bin_chunk = raw[bin_off + 8 : bin_off + 8 + blen]
    return gltf, bin_chunk


def _png_size(raw: bytes) -> tuple[int, int]:
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        s = line.strip()
        if s.startswith("{") and s.endswith("}"):
            return json.loads(s)
    raise AssertionError(f"No JSON line in Godot output:\n{stdout}")


def test_bones_skeleton_namespace_and_at() -> None:
    root = mw.bone("pelvis", (0.0, 0.8, 0.0), (0.0, 1.0, 0.0))
    upper = mw.bone("upper", root.tail, (0.0, 1.4, 0.0), parent=root)
    assert root.at(0.0) == mw.Point(0.0, 0.8, 0.0)
    assert root.at(0.5) == mw.Point(0.0, 0.9, 0.0)
    assert root.at(1.0) == mw.Point(0.0, 1.0, 0.0)

    skel = mw.skeleton("rig", upper, root)  # out-of-order input should topologically sort
    assert skel.root == root
    assert [b.name for b in skel.bones] == ["pelvis", "upper"]
    assert skel["upper"] == upper

    # Bone names share the asset namespace with parts/groups
    part_collision = mw.box(0.2, 0.2, 0.2, color="#775533", name="upper")
    with pytest.raises(ValueError, match="duplicate"):
        mw.asset("dup", skel, part_collision)


def test_loft_sections_round_caps_triangle_counts_and_skin_validation() -> None:
    secs = [
        mw.section((0.0, 0.0, 0.0), 0.4, 0.3, round=0.0),
        mw.section((0.0, 0.0, 0.5), 0.5, 0.4, round=0.5),
        mw.section((0.0, 0.0, 1.0), 0.3, 0.25, round=1.0),
    ]
    capped = mw.loft(secs, sides=10, color="#667788", caps=True, name="hull")
    uncapped = mw.loft(secs, sides=10, color="#667788", caps=False, name="hull_open")

    a_cap = mw.asset("a_cap", capped)
    a_open = mw.asset("a_open", uncapped)
    assert a_cap.triangles == 2 * 2 * 10 + 2 * (10 - 2)
    assert a_open.triangles == 2 * 2 * 10

    # Out-of-order sections rejected
    with pytest.raises(ValueError, match="order"):
        mw.loft(
            [
                mw.section((0.0, 0.0, 0.0), 0.4, 0.4),
                mw.section((0.0, 0.0, 0.8), 0.4, 0.4),
                mw.section((0.0, 0.0, 0.2), 0.4, 0.4),
            ],
            color="#667788",
        )

    # Crossing sections rejected
    with pytest.raises(ValueError, match="cross"):
        mw.loft(
            [
                mw.section((0.0, 0.0, 0.0), 2.0, 2.0),
                mw.section((0.0, 0.0, 0.15), 2.0, 2.0),
                mw.section((0.0, 0.15, 0.20), 2.0, 2.0),
            ],
            color="#667788",
        )

    # skin() only valid on loft
    b = mw.bone("b0", (0, 0, 0), (0, 1, 0))
    plain_box = mw.box(0.2, 0.2, 0.2, color="#667788")
    with pytest.raises(TypeError, match="loft"):
        plain_box.skin(b)


def test_strider_and_pump_jack_build_gltf_and_filmstrips(tmp_path: Path) -> None:
    # Build strider with default sheet render
    s_dir = tmp_path / "strider"
    s_rep, _ = run_build(REPO_ROOT / "examples" / "strider.py", seed=0, out_dir=s_dir, render="sheet")
    assert s_rep["ok"] is True
    assert s_rep["warnings"] == []
    assert s_rep["errors"] == []

    # Clips reported with length, keys, loop, and check values
    clips_by_name = {c["name"]: c for c in s_rep["clips"]}
    assert set(clips_by_name.keys()) == {"walk", "stand"}
    assert clips_by_name["walk"]["seconds"] == 1.2
    assert clips_by_name["walk"]["loop"] is True
    assert clips_by_name["walk"]["keys"] == 30
    assert clips_by_name["walk"]["foot_slide_m"] <= 0.02
    assert clips_by_name["walk"]["below_ground_m"] <= 0.01
    assert clips_by_name["walk"]["floating_clusters"] == 1
    assert clips_by_name["stand"]["foot_slide_m"] is None

    # Sheet stays 3x2 (1536x1024); clips do not add a sheet column
    sheet_bytes = Path(s_rep["files"]["sheet"]).read_bytes()
    assert _png_size(sheet_bytes) == (1536, 1024)

    # Filmstrips exist for both clips (2048x768)
    assert set(s_rep["files"]["films"].keys()) == {"walk", "stand"}
    walk_film = Path(s_rep["files"]["films"]["walk"]).read_bytes()
    assert _png_size(walk_film) == (2048, 768)

    # Verify --render "film walk" renders only the walk filmstrip identically
    f_dir = tmp_path / "strider_film"
    f_rep, _ = run_build(
        REPO_ROOT / "examples" / "strider.py", seed=0, out_dir=f_dir, render="film walk"
    )
    assert f_rep["ok"] is True
    assert "sheet" not in f_rep["files"]
    assert "png" not in f_rep["files"]
    assert list(f_rep["files"]["films"].keys()) == ["walk"]
    assert Path(f_rep["files"]["films"]["walk"]).read_bytes() == walk_film

    # Verify glTF skin, inverseBindMatrices, JOINTS_0, WEIGHTS_0, and animation channels
    gltf, bin_chunk = _parse_glb(Path(s_rep["files"]["glb"]))
    assert len(gltf["skins"]) == 1
    skin = gltf["skins"][0]
    assert len(skin["joints"]) == 9
    ibm_acc = gltf["accessors"][skin["inverseBindMatrices"]]
    assert ibm_acc["type"] == "MAT4"
    assert ibm_acc["count"] == 9
    assert len(gltf["meshes"]) == 1  # single merged skinned mesh under skeleton
    for prim in gltf["meshes"][0]["primitives"]:
        j_acc = gltf["accessors"][prim["attributes"]["JOINTS_0"]]
        w_acc = gltf["accessors"][prim["attributes"]["WEIGHTS_0"]]
        vcount = j_acc["count"]
        w_off = gltf["bufferViews"][w_acc["bufferView"]]["byteOffset"]
        weights = struct.unpack(f"<{vcount * 4}f", bin_chunk[w_off : w_off + vcount * 16])
        for v in range(vcount):
            w_sum = sum(weights[v * 4 : v * 4 + 4])
            assert abs(w_sum - 1.0) < 1e-5
    anim_names = {a["name"] for a in gltf["animations"]}
    assert anim_names == {"walk", "stand"}

    # Build pump_jack (mix of unskinned structure + skinned beam)
    p_dir = tmp_path / "pump_jack"
    p_rep, _ = run_build(REPO_ROOT / "examples" / "pump_jack.py", seed=0, out_dir=p_dir, render="sheet")
    assert p_rep["ok"] is True
    assert p_rep["warnings"] == []
    assert list(p_rep["files"]["films"].keys()) == ["pump"]
    p_gltf, _ = _parse_glb(Path(p_rep["files"]["glb"]))
    assert len(p_gltf["skins"]) == 1
    assert len(p_gltf["meshes"]) > 1  # unskinned structure meshes + 1 skinned rocker mesh
    assert [a["name"] for a in p_gltf["animations"]] == ["pump"]


def test_clip_checks_fire_on_bad_cases(tmp_path: Path) -> None:
    # 1. clip_loop error (looping clip end != start, naming differing bone)
    bad_loop_script = tmp_path / "bad_loop.py"
    bad_loop_script.write_text(
        """
import meshwright as mw
def build(seed=0):
    b0 = mw.bone("base_b", (0, 0.5, 0), (0, 1.0, 0))
    b1 = mw.bone("arm_b", (0, 1.0, 0), (0, 1.5, 0), parent=b0)
    rig = mw.skeleton("rig", b0, b1)
    p0 = mw.box(0.4, 1.0, 0.4, color="#7a5230", name="p0").place("bottom", at=mw.ORIGIN).on(b0)
    p1 = mw.box(0.2, 0.5, 0.2, color="#8a6240", name="p1").place("bottom", at=(0, 1.0, 0)).on(b1)
    c = mw.clip("bad", 1.0, {0.0: mw.pose(), 1.0: mw.pose(arm_b=("left", 35))}, loop=True)
    return mw.asset("bad_loop", rig, p0, p1, clips=[c])
""",
        encoding="utf-8",
    )
    rep_loop, _ = run_build(bad_loop_script, out_dir=tmp_path / "o_loop", render="none")
    assert rep_loop["ok"] is False
    loop_errs = [e for e in rep_loop["errors"] if e["code"] == "clip_loop"]
    assert len(loop_errs) == 1
    assert "arm_b" in loop_errs[0]["message"]

    # 2. clip_below_ground warning
    dip_script = tmp_path / "dip.py"
    dip_script.write_text(
        """
import meshwright as mw
def build(seed=0):
    b0 = mw.bone("root", (0, 0.5, 0), (0, 1.0, 0))
    rig = mw.skeleton("rig", b0)
    p0 = mw.box(0.4, 1.0, 0.4, color="#7a5230", name="p0").place("bottom", at=mw.ORIGIN).on(b0)
    c = mw.clip("dip", 1.0, {0.0: mw.pose(), 0.5: mw.pose(root=mw.Point(0, -0.08, 0))}, loop=True)
    return mw.asset("dip_test", rig, p0, clips=[c])
""",
        encoding="utf-8",
    )
    rep_dip, _ = run_build(dip_script, out_dir=tmp_path / "o_dip", render="none")
    assert rep_dip["ok"] is True
    assert any(w["code"] == "clip_below_ground" for w in rep_dip["warnings"])
    assert rep_dip["clips"][0]["below_ground_m"] >= 0.07

    # 3. clip_foot_slide warning (unreachable huge stride forces IK clamp and foot slide > 2 cm)
    slide_script = tmp_path / "slide.py"
    slide_script.write_text(
        """
import meshwright as mw
def build(seed=0):
    pelvis = mw.bone("pelvis", (0, 0.9, 0), (0, 1.1, 0))
    u = mw.bone("u_l", (0.2, 0.9, 0), (0.2, 0.5, 0.1), parent=pelvis)
    l = mw.bone("l_l", u.tail, (0.2, 0.1, 0), parent=u)
    f = mw.bone("f_l", l.tail, (0.2, 0.1, 0.2), parent=l)
    rig = mw.skeleton("rig", pelvis, u, l, f)
    body = mw.box(0.5, 0.3, 0.3, color="#667788", name="body").place("center", at=(0, 0.95, 0)).on(pelvis)
    up = mw.rod(u.head, u.tail, 0.05, color="#445566", name="up").on(u)
    lo = mw.rod(l.head, l.tail, 0.05, color="#445566", name="lo").on(l)
    ft = mw.box(0.14, 0.10, 0.22, color="#333333", name="ft").place("bottom", at=(0.2, 0.0, 0.05)).on(f)
    w = mw.walk(rig, legs=[mw.leg(u, l, f)], seconds=1.0, stride=2.2, lift=0.10, lands={"u_l": 0.0}, down=0.7)
    return mw.asset("slide_test", rig, body, up, lo, ft, clips=[w])
""",
        encoding="utf-8",
    )
    rep_slide, _ = run_build(slide_script, out_dir=tmp_path / "o_slide", render="none")
    assert rep_slide["ok"] is True
    assert any(w["code"] == "clip_foot_slide" for w in rep_slide["warnings"])
    assert rep_slide["clips"][0]["foot_slide_m"] > 0.02

    # 4. floating_when_moved warning on a clip
    float_script = tmp_path / "float_clip.py"
    float_script.write_text(
        """
import meshwright as mw
def build(seed=0):
    b0 = mw.bone("root", (0, 0.5, 0), (0, 1.0, 0))
    rig = mw.skeleton("rig", b0)
    fixed = mw.box(0.4, 0.5, 0.4, color="#7a5230", name="fixed").place("bottom", at=mw.ORIGIN)
    rider = mw.box(0.3, 0.3, 0.3, color="#9a7250", name="rider").place("bottom", at=(0, 0.5, 0)).on(b0)
    c = mw.clip("hop", 1.0, {0.0: mw.pose(), 0.5: mw.pose(root=mw.Point(0, 0.35, 0))}, loop=True)
    return mw.asset("float_test", rig, fixed, rider, clips=[c])
""",
        encoding="utf-8",
    )
    rep_float, _ = run_build(float_script, out_dir=tmp_path / "o_float", render="none")
    assert rep_float["ok"] is True
    assert any(w["code"] == "floating_when_moved" for w in rep_float["warnings"])
    assert rep_float["clips"][0]["floating_clusters"] == 2


def test_mcp_build_returns_filmstrip_paths_and_single_film(tmp_path: Path) -> None:
    script = str(REPO_ROOT / "examples" / "strider.py")
    res_sheet = mcp_build(script=script, seed=0, out_dir=str(tmp_path / "mcp_s"), render="sheet")
    assert len(res_sheet) == 2
    rep = json.loads(res_sheet[0].text)
    assert rep["ok"] is True
    assert set(rep["files"]["films"].keys()) == {"walk", "stand"}
    assert Path(rep["files"]["films"]["walk"]).is_file()

    res_film = mcp_build(script=script, seed=0, out_dir=str(tmp_path / "mcp_f"), render="film walk")
    assert len(res_film) == 2
    assert res_film[1].type == "image"
    raw_png = base64.b64decode(res_film[1].data)
    assert _png_size(raw_png) == (2048, 768)


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_strider_and_pump_jack_and_matches_walk_foot_positions(tmp_path: Path) -> None:
    # Build both examples
    s_rep, _ = run_build(
        REPO_ROOT / "examples" / "strider.py", seed=0, out_dir=tmp_path / "strider", render="none"
    )
    p_rep, _ = run_build(
        REPO_ROOT / "examples" / "pump_jack.py", seed=0, out_dir=tmp_path / "pump_jack", render="none"
    )
    assert s_rep["ok"] is True and s_rep["warnings"] == []
    assert p_rep["ok"] is True and p_rep["warnings"] == []

    # 1. Verify strider skeleton, animations, triangle count, and animated foot_l global positions
    sample_times = [0.0, 0.2, 0.4, 0.6, 0.85, 1.0, 1.2]
    times_arg = ",".join(str(t) for t in sample_times)
    proc_s = subprocess.run(
        [
            GODOT_BIN,
            "--headless",
            "--script",
            str(GODOT_SKEL_SCRIPT),
            "--",
            s_rep["files"]["glb"],
            "walk",
            "foot_l",
            times_arg,
        ],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc_s.returncode == 0, f"Godot failed:\n{proc_s.stdout}\n{proc_s.stderr}"
    gd_s = _parse_godot_json(proc_s.stdout)

    assert gd_s["triangles"] == s_rep["triangles"]
    assert len(gd_s["skeletons"]) == 1
    assert set(gd_s["skeletons"][0]["bones"]) == {
        "pelvis",
        "spine",
        "cab",
        "thigh_l",
        "shin_l",
        "foot_l",
        "thigh_r",
        "shin_r",
        "foot_r",
    }
    assert set(gd_s["animations"].keys()) == {"walk", "stand"}

    # Compare Godot's live foot_l global position directly against meshwright's FK evaluator!
    spec = importlib.util.spec_from_file_location("_test_strider_mod", REPO_ROOT / "examples" / "strider.py")
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    # Build identical strider skeleton + walk clip directly to sample expected positions
    import random

    rng = random.Random(0)
    stride = 0.56 + rng.uniform(-0.02, 0.02)
    pelvis = mw.bone("pelvis", (0.0, 0.88, -0.04), (0.0, 1.08, 0.00))
    spine = mw.bone("spine", pelvis.tail, (0.0, 1.32, 0.04), parent=pelvis)
    cab = mw.bone("cab", spine.tail, (0.0, 1.58, 0.08), parent=spine)
    thigh_l = mw.bone("thigh_l", (0.25, 0.88, 0.00), (0.25, 0.48, 0.14), parent=pelvis)
    shin_l = mw.bone("shin_l", thigh_l.tail, (0.25, 0.10, 0.00), parent=thigh_l)
    foot_l = mw.bone("foot_l", shin_l.tail, (0.25, 0.10, 0.22), parent=shin_l)
    thigh_r = mw.bone("thigh_r", (-0.25, 0.88, 0.00), (-0.25, 0.48, 0.14), parent=pelvis)
    shin_r = mw.bone("shin_r", thigh_r.tail, (-0.25, 0.10, 0.00), parent=thigh_r)
    foot_r = mw.bone("foot_r", shin_r.tail, (-0.25, 0.10, 0.22), parent=shin_r)
    rig = mw.skeleton(
        "strider_rig",
        pelvis,
        spine,
        cab,
        thigh_l,
        shin_l,
        foot_l,
        thigh_r,
        shin_r,
        foot_r,
        root=pelvis,
    )
    walk_clip = mw.walk(
        rig,
        legs=[mw.leg(thigh_l, shin_l, foot_l), mw.leg(thigh_r, shin_r, foot_r)],
        seconds=1.2,
        stride=stride,
        lift=0.12,
        lands={"thigh_l": 0.0, "thigh_r": 0.5},
        down=0.60,
        body_bob=0.025,
        body_roll=2.5,
        name="walk",
    )

    # Foot must actually move across the cycle AND match engine positions within 5 mm
    gd_positions = []
    for t in sample_times:
        expected = _sample_bone_world_position(rig, walk_clip, "foot_l", t)
        actual = gd_s["bone_samples"][str(t)]
        gd_positions.append(actual)
        for axis in range(3):
            assert abs(actual[axis] - expected[axis]) <= 0.005, (
                f"strider foot_l mismatch at t={t} axis {axis}: godot={actual} vs engine={tuple(expected)}"
            )
    # Confirm non-trivial horizontal stride and vertical lift occurred in Godot
    zs = [p[2] for p in gd_positions]
    ys = [p[1] for p in gd_positions]
    assert max(zs) - min(zs) > 0.25
    assert max(ys) - min(ys) > 0.08

    # 2. Verify pump_jack loads cleanly with skeleton and pump animation
    proc_p = subprocess.run(
        [
            GODOT_BIN,
            "--headless",
            "--script",
            str(GODOT_SKEL_SCRIPT),
            "--",
            p_rep["files"]["glb"],
            "pump",
            "beam",
            "0.0,1.0,2.0",
        ],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc_p.returncode == 0, f"Godot failed on pump_jack:\n{proc_p.stdout}\n{proc_p.stderr}"
    gd_p = _parse_godot_json(proc_p.stdout)
    assert gd_p["triangles"] == p_rep["triangles"]
    assert len(gd_p["skeletons"]) == 1
    assert gd_p["skeletons"][0]["bones"] == ["beam"]
    assert set(gd_p["animations"].keys()) == {"pump"}
    assert abs(gd_p["animations"]["pump"] - 2.0) < 0.01


def test_pose_multi_turns_walk_clip_editing_and_group_socket_on_bone(tmp_path: Path) -> None:
    pelvis = mw.bone("pelvis", (0.0, 0.9, 0.0), (0.0, 1.1, 0.0))
    head = mw.bone("head", pelvis.tail, (0.0, 1.35, 0.0), parent=pelvis)
    u = mw.bone("u_l", (0.2, 0.9, 0.0), (0.2, 0.5, 0.1), parent=pelvis)
    l = mw.bone("l_l", u.tail, (0.2, 0.1, 0.0), parent=u)
    f = mw.bone("f_l", l.tail, (0.2, 0.1, 0.2), parent=l)
    rig = mw.skeleton("rig", pelvis, head, u, l, f)

    # Multi-turn pose applied in order, merged onto a walk clip's keys
    w = mw.walk(
        rig,
        legs=[mw.leg(u, l, f)],
        seconds=1.0,
        stride=0.45,
        lift=0.10,
        lands={"u_l": 0.0},
        down=0.65,
    )
    assert len(w.keys) == 25  # 24 fps -> 24 intervals + closing key
    extra = mw.pose(head=[("up", 10.0), ("right", 5.0)])
    edited_keys = {t: p.merge(extra) for t, p in w.keys.items()}
    w_edited = w.with_keys(edited_keys)
    assert w_edited.name == "walk"
    assert len(w_edited.keys) == 25

    # Group.on(bone) and Socket.on(bone)
    head_grp = mw.group(
        "head_grp",
        mw.box(0.24, 0.24, 0.24, color="#556677", name="head_box").place("bottom", at=head.head),
        mw.socket("crest", head.tail, facing="up"),
    ).on(head)
    body = mw.box(0.45, 0.25, 0.25, color="#556677", name="torso").place("bottom", at=(0.0, 0.85, 0.0)).on(pelvis)
    up = mw.rod(u.head, u.tail, 0.05, color="#334455", name="up").on(u)
    lo = mw.rod(l.head, l.tail, 0.05, color="#334455", name="lo").on(l)
    ft = mw.box(0.14, 0.10, 0.22, color="#222222", name="ft").place("bottom", at=(0.2, 0.0, 0.05)).on(f)

    asset_obj = mw.asset("edited_walker", rig, body, head_grp, up, lo, ft, clips=[w_edited])
    assert asset_obj.triangles > 0

    # Verify CLI --render "film:pump"
    proc = subprocess.run(
        [
            "uv",
            "run",
            "meshwright",
            "build",
            str(REPO_ROOT / "examples" / "pump_jack.py"),
            "--render",
            "film:pump",
            "--out",
            str(tmp_path / "cli_film"),
        ],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    cli_rep = json.loads(proc.stdout)
    assert cli_rep["ok"] is True
    assert list(cli_rep["files"]["films"].keys()) == ["pump"]
    assert Path(cli_rep["files"]["films"]["pump"]).is_file()


def test_intersection_creature_with_far_form_and_clips(tmp_path: Path) -> None:
    script = tmp_path / "walker_with_far.py"
    script.write_text(
        """
import meshwright as mw

PAL = mw.palette({
    "hull": "#557183",
    "trim": "#c99a3c",
    "foot": "#2f353b",
})

def _shared_dims(seed: int):
    rng = mw.Random(seed)
    return 0.52 + rng.uniform(-0.02, 0.02)

def build(seed: int = 0) -> mw.Asset:
    stride = _shared_dims(seed)
    pelvis = mw.bone("pelvis", (0.0, 0.88, 0.0), (0.0, 1.12, 0.0))
    spine = mw.bone("spine", pelvis.tail, (0.0, 1.48, 0.0), parent=pelvis)
    thigh_l = mw.bone("thigh_l", (0.24, 0.88, 0.0), (0.24, 0.48, 0.12), parent=pelvis)
    shin_l = mw.bone("shin_l", thigh_l.tail, (0.24, 0.10, 0.0), parent=thigh_l)
    foot_l = mw.bone("foot_l", shin_l.tail, (0.24, 0.10, 0.22), parent=shin_l)
    thigh_r = mw.bone("thigh_r", (-0.24, 0.88, 0.0), (-0.24, 0.48, 0.12), parent=pelvis)
    shin_r = mw.bone("shin_r", thigh_r.tail, (-0.24, 0.10, 0.0), parent=thigh_r)
    foot_r = mw.bone("foot_r", shin_r.tail, (-0.24, 0.10, 0.22), parent=shin_r)
    rig = mw.skeleton("rig", pelvis, spine, thigh_l, shin_l, foot_l, thigh_r, shin_r, foot_r, root=pelvis)

    torso = mw.loft(
        [
            mw.section((0.0, 0.82, 0.0), 0.56, 0.44, round=0.6),
            mw.section((0.0, 1.15, 0.0), 0.60, 0.46, round=0.6),
            mw.section((0.0, 1.50, 0.0), 0.48, 0.38, round=0.5),
        ],
        sides=8,
        color=PAL.hull,
        name="torso",
    ).skin(pelvis, spine, blend=0.14)

    crest = mw.box(0.24, 0.12, 0.24, color=PAL.trim, name="crest").place("bottom", at=(0.0, 1.48, 0.0)).on(spine)
    leg_l = mw.group(
        "leg_l",
        mw.rod(thigh_l.head, thigh_l.tail, 0.075, sides=8, color=PAL.hull, name="ul").on(thigh_l),
        mw.rod(shin_l.head, shin_l.tail, 0.065, sides=8, color=PAL.hull, name="ll").on(shin_l),
        mw.box(0.16, 0.12, 0.32, color=PAL.foot, name="fl").place("bottom", at=(0.24, 0.0, 0.04)).on(foot_l),
    )
    leg_r = mw.group(
        "leg_r",
        mw.rod(thigh_r.head, thigh_r.tail, 0.075, sides=8, color=PAL.hull, name="ur").on(thigh_r),
        mw.rod(shin_r.head, shin_r.tail, 0.065, sides=8, color=PAL.hull, name="lr").on(shin_r),
        mw.box(0.16, 0.12, 0.32, color=PAL.foot, name="fr").place("bottom", at=(-0.24, 0.0, 0.04)).on(foot_r),
    )
    walk = mw.walk(
        rig,
        legs=[mw.leg(thigh_l, shin_l, foot_l), mw.leg(thigh_r, shin_r, foot_r)],
        seconds=1.2,
        stride=stride,
        lift=0.11,
        lands={"thigh_l": 0.0, "thigh_r": 0.5},
        down=0.60,
        body_bob=0.02,
        name="walk",
    )
    return mw.asset("scout_rig", rig, torso, crest, leg_l, leg_r, budget=600, palette=PAL, clips=[walk])

def far(seed: int = 0) -> mw.Asset:
    _shared_dims(seed)
    torso = mw.box(0.56, 0.70, 0.44, color=PAL.hull, name="far_torso").place("bottom", at=(0.0, 0.82, 0.0))
    crest = mw.box(0.24, 0.12, 0.24, color=PAL.trim, name="far_crest").place("bottom", at=torso.at("top"))
    leg_l = mw.box(0.15, 0.78, 0.16, color=PAL.hull, name="far_leg_l").place("bottom", at=(0.24, 0.10, 0.05))
    leg_r = mw.box(0.15, 0.78, 0.16, color=PAL.hull, name="far_leg_r").place("bottom", at=(-0.24, 0.10, 0.05))
    foot_l = mw.box(0.16, 0.12, 0.32, color=PAL.foot, name="far_foot_l").place("bottom", at=(0.24, 0.0, 0.04))
    foot_r = mw.box(0.16, 0.12, 0.32, color=PAL.foot, name="far_foot_r").place("bottom", at=(-0.24, 0.0, 0.04))
    return mw.asset("scout_rig_far", torso, crest, leg_l, leg_r, foot_l, foot_r, budget=100, palette=PAL)
""",
        encoding="utf-8",
    )

    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "sheet", render="sheet")
    assert rep["ok"] is True, rep["errors"]
    assert rep["warnings"] == [], rep["warnings"]
    assert Path(rep["files"]["glb"]).is_file()
    assert Path(rep["files"]["far_glb"]).is_file()
    assert _png_size(Path(rep["files"]["sheet"]).read_bytes()) == (2048, 1024)
    assert "walk" in rep["files"]["films"]
    assert _png_size(Path(rep["files"]["films"]["walk"]).read_bytes()) == (2048, 768)
    assert rep["far"]["outline_iou_front"] >= 0.80
    assert rep["far"]["outline_iou_left"] >= 0.80
    assert rep["far"]["colour_diff"] < 0.12
    assert len(rep["clips"]) == 1 and rep["clips"][0]["name"] == "walk"

    # Single-mode film and single-mode far both succeed cleanly
    rep_film, _ = run_build(script, seed=0, out_dir=tmp_path / "film", render="film walk")
    assert rep_film["ok"] is True
    assert _png_size(Path(rep_film["files"]["films"]["walk"]).read_bytes()) == (2048, 768)
    assert Path(rep_film["files"]["far_glb"]).is_file()

    rep_far, _ = run_build(script, seed=0, out_dir=tmp_path / "far", render="far")
    assert rep_far["ok"] is True
    assert _png_size(Path(rep_far["files"]["png"]).read_bytes()) == (1024, 1024)


def test_intersection_gradient_and_cover_on_loft_and_skinned_geometry_with_godot(tmp_path: Path) -> None:
    script = tmp_path / "skinned_vc.py"
    script.write_text(
        """
import meshwright as mw

PAL = mw.palette({
    "iron": "#4b5560",
    "copper": "#c87a42",
    "frost": "#dbe4ec",
    "slate": "#2e353d",
})

def build(seed: int = 0) -> mw.Asset:
    b0 = mw.bone("base", (0.0, 0.0, 0.0), (0.0, 0.6, 0.0))
    b1 = mw.bone("upper", b0.tail, (0.0, 1.2, 0.0), parent=b0)
    rig = mw.skeleton("rig", b0, b1, root=b0)

    # Order 1: gradient -> cover -> skin
    hull_a = (
        mw.loft(
            [
                mw.section((-0.24, 0.0, 0.0), 0.34, 0.34, round=0.8),
                mw.section((-0.24, 0.6, 0.0), 0.30, 0.30, round=0.8),
                mw.section((-0.24, 1.2, 0.0), 0.24, 0.24, round=0.8),
            ],
            sides=8,
            color=PAL.iron,
            name="hull_a",
        )
        .gradient(PAL.iron, PAL.copper, along="up")
        .cover(PAL.frost, facing="up", within=35.0, amount=1.0)
        .skin(b0, b1, blend=0.15)
    )

    # Order 2: skin -> gradient -> cover
    hull_b = (
        mw.loft(
            [
                mw.section((0.24, 0.0, 0.0), 0.34, 0.34, round=0.8),
                mw.section((0.24, 0.6, 0.0), 0.30, 0.30, round=0.8),
                mw.section((0.24, 1.2, 0.0), 0.24, 0.24, round=0.8),
            ],
            sides=8,
            color=PAL.iron,
            name="hull_b",
        )
        .skin(b0, b1, blend=0.15)
        .gradient(PAL.iron, PAL.copper, along="up")
        .cover(PAL.frost, facing="up", within=35.0, amount=1.0)
    )

    # Rigid .on(bone) bridge with gradient
    bridge = (
        mw.box(0.56, 0.14, 0.26, color=PAL.slate, name="bridge")
        .place("bottom", at=(0.0, 0.53, 0.0))
        .on(b0)
        .gradient(PAL.slate, PAL.copper, along="left")
    )

    sway = mw.clip(
        "sway",
        1.0,
        {0.0: mw.pose(), 0.5: mw.pose(upper=("front", 10.0))},
        loop=True,
    )
    return mw.asset("skinned_vc", rig, hull_a, hull_b, bridge, budget=500, palette=PAL, clips=[sway])
""",
        encoding="utf-8",
    )

    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="sheet")
    assert rep["ok"] is True, rep["errors"]
    assert rep["warnings"] == [], rep["warnings"]
    assert "sway" in rep["files"]["films"]

    glb_path = Path(rep["files"]["glb"])
    gltf, _ = _parse_glb(glb_path)
    assert len(gltf["skins"]) == 1
    assert len(gltf["meshes"]) == 1
    prims = gltf["meshes"][0]["primitives"]
    vc_prims = [p for p in prims if "COLOR_0" in p["attributes"]]
    flat_prims = [p for p in prims if "COLOR_0" not in p["attributes"]]
    assert len(vc_prims) == 1
    assert "JOINTS_0" in vc_prims[0]["attributes"]
    assert "WEIGHTS_0" in vc_prims[0]["attributes"]
    assert gltf["materials"][vc_prims[0]["material"]]["name"] == "vertex_color"
    assert len(flat_prims) >= 1  # frost cover faces
    for fp in flat_prims:
        assert "JOINTS_0" in fp["attributes"] and "WEIGHTS_0" in fp["attributes"]

    # Verify headless Godot loads BOTH the vertex colours (vertex_color_use_as_albedo) and the skeleton/animation
    if GODOT_BIN is not None:
        proc_vc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_CHECK_SCRIPT), "--", str(glb_path)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc_vc.returncode == 0, f"Godot check failed:\n{proc_vc.stdout}\n{proc_vc.stderr}"
        gd_vc = _parse_godot_json(proc_vc.stdout)
        assert gd_vc["triangles"] == rep["triangles"]
        assert len(gd_vc["vertex_color_meshes"]) >= 1, f"Expected vertex_color_meshes in {gd_vc}"

        proc_sk = subprocess.run(
            [
                GODOT_BIN,
                "--headless",
                "--script",
                str(GODOT_SKEL_SCRIPT),
                "--",
                str(glb_path),
                "sway",
                "upper",
                "0.0,0.5,1.0",
            ],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc_sk.returncode == 0, f"Godot skel check failed:\n{proc_sk.stdout}\n{proc_sk.stderr}"
        gd_sk = _parse_godot_json(proc_sk.stdout)
        assert gd_sk["triangles"] == rep["triangles"]
        assert len(gd_sk["skeletons"]) == 1
        assert "sway" in gd_sk["animations"]


def test_intersection_multi_seed_on_script_with_clips(tmp_path: Path) -> None:
    # 1. Clean multi-seed build of examples/strider.py (has walk + stand clips)
    out_dir = tmp_path / "strider_seeds"
    rep, _ = run_build(REPO_ROOT / "examples" / "strider.py", seeds=[0, 1, 2], out_dir=out_dir)
    assert rep["ok"] is True
    assert rep["flagged_seeds"] == []
    assert len(rep["variants"]) == 3
    assert Path(rep["files"]["lineup"]).is_file()
    for s in [0, 1, 2]:
        assert Path(rep["files"]["glbs"][str(s)]).is_file()
        s_rep = json.loads(Path(rep["files"]["reports"][str(s)]).read_text(encoding="utf-8"))
        assert s_rep["ok"] is True
        assert {c["name"] for c in s_rep["clips"]} == {"walk", "stand"}
    for v in rep["variants"]:
        assert {c["name"] for c in v["clips"]} == {"walk", "stand"}

    # 2. MCP multi-seed on strider returns summary JSON + lineup PNG
    mcp_res = mcp_build(
        script=str(REPO_ROOT / "examples" / "strider.py"),
        seeds=[0, 1],
        out_dir=str(tmp_path / "mcp_strider_seeds"),
    )
    assert len(mcp_res) == 2
    assert json.loads(mcp_res[0].text)["flagged_seeds"] == []
    assert mcp_res[1].type == "image"

    # 3. Multi-seed catches a clip warning on only one seed and flags that seed
    dip_script = tmp_path / "seeded_clip.py"
    dip_script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    b0 = mw.bone("root", (0.0, 0.25, 0.0), (0.0, 0.55, 0.0))
    rig = mw.skeleton("rig", b0)
    body = mw.box(0.4, 0.5, 0.4, color="#556677", name="body").place("bottom", at=mw.ORIGIN).on(b0)
    drop = 0.0 if seed == 0 else -0.06
    c = mw.clip("bob", 1.0, {0.0: mw.pose(), 0.5: mw.pose(root=mw.Point(0.0, drop, 0.0))}, loop=True)
    return mw.asset("seeded_bob", rig, body, clips=[c])
""",
        encoding="utf-8",
    )
    rep_dip, _ = run_build(dip_script, seeds=[0, 1], out_dir=tmp_path / "dip_seeds")
    assert rep_dip["ok"] is True
    assert [f["seed"] for f in rep_dip["flagged_seeds"]] == [1]
    assert any(w["code"] == "clip_below_ground" for w in rep_dip["flagged_seeds"][0]["warnings"])


def test_intersection_merge_on_bones_same_allowed_different_refused(tmp_path: Path) -> None:
    b0 = mw.bone("base", (0.0, 0.0, 0.0), (0.0, 0.6, 0.0))
    b1 = mw.bone("head", b0.tail, (0.0, 1.0, 0.0), parent=b0)
    rig = mw.skeleton("rig", b0, b1, root=b0)

    a = mw.box(0.30, 0.20, 0.30, color="#667788", name="head_main").place("bottom", at=b1.head).on(b1)
    b = mw.box(0.14, 0.14, 0.14, color="#ccaa44", name="head_visor").place("bottom", at=a.at("top")).on(b1)
    same_merged = mw.merge("head_unit", a, b)
    assert same_merged.name == "head_unit"

    # Different bones refused, naming parts and bones
    lower_part = mw.box(0.36, 0.60, 0.36, color="#445566", name="base_col").place("bottom", at=mw.ORIGIN).on(b0)
    with pytest.raises(ValueError) as exc_diff:
        mw.merge("bad_diff", a, lower_part)
    msg_diff = str(exc_diff.value)
    assert "head_main" in msg_diff and "base_col" in msg_diff
    assert "head" in msg_diff and "base" in msg_diff

    # Mixed bound and unbound refused, naming them
    loose = mw.box(0.2, 0.2, 0.2, color="#888888", name="loose_part")
    with pytest.raises(ValueError) as exc_mix:
        mw.merge("bad_mix", a, loose)
    msg_mix = str(exc_mix.value)
    assert "head_main" in msg_mix and "loose_part" in msg_mix and "head" in msg_mix

    # Merging a .skin() chain refused, naming it
    skinned_loft = mw.loft(
        [mw.section((0, 0, 0), 0.3, 0.3), mw.section((0, 0.6, 0), 0.3, 0.3)],
        sides=6,
        color="#667788",
        name="flex_tube",
    ).skin(b0, b1)
    with pytest.raises(ValueError) as exc_skin:
        mw.merge("bad_skin", skinned_loft, a)
    assert "flex_tube" in str(exc_skin.value)

    # End-to-end build confirms same-bone merged part exports rigidly bound to b1
    script = tmp_path / "merged_on_bone.py"
    script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    b0 = mw.bone("base", (0.0, 0.0, 0.0), (0.0, 0.6, 0.0))
    b1 = mw.bone("head", b0.tail, (0.0, 1.0, 0.0), parent=b0)
    rig = mw.skeleton("rig", b0, b1, root=b0)
    col = mw.box(0.36, 0.62, 0.36, color="#445566", name="base_col").place("bottom", at=mw.ORIGIN).on(b0)
    a = mw.box(0.30, 0.22, 0.30, color="#667788", name="head_main").place("bottom", at=(0.0, 0.58, 0.0)).on(b1)
    b = mw.box(0.14, 0.14, 0.14, color="#ccaa44", name="head_visor").place("bottom", at=a.at("top")).on(b1)
    head_unit = mw.merge("head_unit", a, b)
    nod = mw.clip("nod", 1.0, {0.0: mw.pose(), 0.5: mw.pose(head=("right", 18.0))}, loop=True)
    return mw.asset("merged_bone_bot", rig, col, head_unit, clips=[nod])
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "mb_out", render="none")
    assert rep["ok"] is True, rep["errors"]
    assert rep["warnings"] == [], rep["warnings"]
    head_part = next(p for p in rep["parts"] if p["name"] == "head_unit")
    assert head_part["triangles"] == 24

    gltf, bin_chunk = _parse_glb(Path(rep["files"]["glb"]))
    assert len(gltf["meshes"]) == 1
    assert len(gltf["skins"]) == 1
    # Find the gold visor primitive and confirm every JOINTS_0 points to bone 1 ("head") with weight 1.0
    visor_mat = next(
        i for i, m in enumerate(gltf["materials"]) if m["name"] == "color_ccaa44"
    )
    visor_prim = next(p for p in gltf["meshes"][0]["primitives"] if p["material"] == visor_mat)
    j_acc = gltf["accessors"][visor_prim["attributes"]["JOINTS_0"]]
    j_bv = gltf["bufferViews"][j_acc["bufferView"]]
    j_off = j_bv["byteOffset"]
    joints = struct.unpack(f"<{j_acc['count'] * 4}H", bin_chunk[j_off : j_off + j_acc["count"] * 8])
    for vi in range(j_acc["count"]):
        assert joints[vi * 4] == 1, f"visor vertex {vi} bound to bone {joints[vi * 4]}, expected 1 (head)"


