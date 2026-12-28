"""Slice 28 (skeleton duel): moves on any bone, several skeletons (`rigs=`), `part.scale` and
`group.scale`, welded glbs with index buffers, `--pack web`, and the duel example."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _core
from meshwright._pack import _glb_paths
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = REPO_ROOT / "examples"
GODOT_BIN = shutil.which("godot")
SKEL_CHECK = REPO_ROOT / "tools" / "godot_skel_check.gd"
PACK_CHECK = REPO_ROOT / "tools" / "godot_pack_check.gd"

CROSSING = '''
import meshwright as mw


def figure(tag, x, z):
    hip = mw.bone(f"{tag}_hip", (x, 0.9, z), (x, 1.0, z))
    spine = mw.bone(f"{tag}_spine", (x, 1.0, z), (x, 1.5, z), parent=hip)
    rig = mw.skeleton(f"{tag}_rig", hip, spine, root=hip)
    body = mw.loft([mw.section((x, 0.0, z), 0.3, 0.2), mw.section((x, 0.9, z), 0.36, 0.24),
                    mw.section((x, 1.5, z), 0.3, 0.2)], sides=8, color="#a08060",
                   name=f"{tag}_body").skin(hip, spine)
    head = mw.box(0.2, 0.2, 0.2, color="#c0a080", name=f"{tag}_head").place(
        "bottom", at=mw.Point(x, 1.5, z)).on(spine)
    return rig, [body, head]


def build(seed=0):
    rig_a, a = figure("a", -1.0, -0.3)
    rig_b, b = figure("b", 1.0, 0.3)
    keys = {
        0.0: mw.pose(a_hip=mw.Point(0, 0, 0), b_hip=mw.Point(0, 0, 0)),
        1.0: mw.pose(a_hip=mw.Point(1, 0, 0), b_hip=mw.Point(-1, 0, 0), a_spine=mw.Point(0, 0.05, 0)),
        2.0: mw.pose(a_hip=mw.Point(2, 0, 0), b_hip=mw.Point(-2, 0, 0)),
    }
    return mw.asset("crossing", *a, *b, rigs=[rig_a, rig_b],
                    clips=[mw.clip("cross", 2.0, keys, loop=False)])
'''


def _glb_json(data: bytes) -> dict:
    j_len = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20 : 20 + j_len].decode("utf-8"))


def _godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        s = line.strip()
        if s.startswith("{") and s.endswith("}"):
            return json.loads(s)
    raise AssertionError(f"no JSON line in Godot output:\n{stdout}")


def _godot(script: Path, *args: str) -> dict:
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(script), "--", *args],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    return _godot_json(proc.stdout)


# ------------------------------------------------------------------ the Python surface
def test_rigs_add_skeletons_and_refuse_one_passed_twice() -> None:
    hip = mw.bone("solo_hip", (0, 0.9, 0), (0, 1.0, 0))
    rig = mw.skeleton("solo", hip, root=hip)
    box = mw.box(0.2, 0.2, 0.2, color="#808080", name="solo_box").place("bottom", at=mw.Point(0, 0.9, 0)).on(hip)
    asset = mw.asset("solo", box, rigs=[rig], clips=[mw.clip("bob", 1.0, {0.0: mw.pose(solo_hip=mw.Point(0, 0.1, 0))})])
    assert asset is not None
    with pytest.raises(ValueError):
        mw.asset("twice", box, rigs=[rig, rig])


def test_a_pose_takes_a_move_on_a_bone_that_is_not_the_root() -> None:
    p = mw.pose(spine=[("right", 10), mw.Point(0, -0.04, 0.01)])
    assert "spine" in p.bones


def test_part_scale_per_axis_about_a_point_and_refuses_flips() -> None:
    box = mw.box(1.0, 1.0, 1.0, color="#808080").place("bottom", at=mw.ORIGIN)
    tall = box.scale(1.0, 2.0, 0.5, around=mw.ORIGIN)
    assert tall.size == pytest.approx((1.0, 2.0, 0.5), abs=1e-9)
    assert tall.bounds[0][1] == pytest.approx(0.0, abs=1e-9)
    big = box.scale(2.0)
    assert big.size == pytest.approx((2.0, 2.0, 2.0), abs=1e-9)
    assert big.at("center").y == pytest.approx(0.5, abs=1e-9)
    with pytest.raises(ValueError):
        box.scale(-1.0, 1.0, 1.0)
    with pytest.raises(ValueError):
        box.scale(1.0, 2.0)


def test_group_scale_moves_its_parts_together() -> None:
    a = mw.box(0.5, 0.5, 0.5, color="#808080", name="ga").place("bottom", at=mw.ORIGIN)
    b = mw.box(0.5, 0.5, 0.5, color="#808080", name="gb").place("bottom", at=a.at("top"))
    g = mw.group("stack", a, b).scale(2.0, 1.0, 1.0, around=mw.ORIGIN)
    assert g.size == pytest.approx((1.0, 1.0, 0.5), abs=1e-9)


# ------------------------------------------------------------------ two skeletons in Godot
@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_two_skinned_figures_cross_each_other_exactly_in_godot(tmp_path: Path) -> None:
    script = tmp_path / "crossing.py"
    script.write_text(CROSSING)
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert report["ok"] is True, report["errors"]
    glb = report["files"]["glb"]
    doc = _glb_json(Path(glb).read_bytes())
    assert len(doc["skins"]) == 2
    moved = {doc["nodes"][c["target"]["node"]]["name"] for a in doc["animations"] for c in a["channels"]
             if c["target"]["path"] == "translation"}
    assert {"a_hip", "b_hip", "a_spine"} <= moved

    a = _godot(SKEL_CHECK, glb, "cross", "a_hip", "0,0.5,1,2")
    b = _godot(SKEL_CHECK, glb, "cross", "b_hip", "0,0.5,1,2")
    s = _godot(SKEL_CHECK, glb, "cross", "a_spine", "1")
    assert len(a["skeletons"]) == 2
    for t, x in (("0", -1.0), ("0.5", -0.5), ("1", 0.0), ("2", 1.0)):
        assert a["bone_samples"][t] == pytest.approx([x, 0.9, -0.3], abs=1e-4)
        assert b["bone_samples"][t] == pytest.approx([-x, 0.9, 0.3], abs=1e-4)
    # a figure moves 2 m; its spine's own move (5 cm up at 1 s) rides on the hip's
    assert a["bone_samples"]["2"][0] - a["bone_samples"]["0"][0] == pytest.approx(2.0, abs=1e-4)
    assert s["bone_samples"]["1"] == pytest.approx([0.0, 1.05, -0.3], abs=1e-4)


# ------------------------------------------------------------------ welded glbs
def _build_unwelded(name: str, out: Path) -> tuple[str, dict]:
    report, _ = run_build(EXAMPLES / name, out_dir=out / name.removesuffix(".py"), render="none")
    return name, report


def test_every_example_welds_to_the_same_corners_with_fewer_vertices(tmp_path: Path, monkeypatch) -> None:
    """Each example's glb, exported unwelded (MESHWRIGHT_NO_WELD=1) and then welded by the same
    code every export runs, has byte-identical triangle corners through its index buffer and stores
    fewer vertices, except where no two corners are alike. (The CPU renders never read the glb, so
    they are unchanged.)"""
    monkeypatch.setenv("MESHWRIGHT_NO_WELD", "1")
    names = sorted(p.name for p in EXAMPLES.glob("*.py"))
    assert "skeleton_duel.py" in names
    assert "strongbox.py" in names                 # slice 21's edited meshes (inset, bevel, knife...)
    with ThreadPoolExecutor(max_workers=4) as pool:
        results = list(pool.map(lambda n: _build_unwelded(n, tmp_path), names))
    checked = 0
    unshared: set[str] = set()
    for name, report in results:
        assert report["ok"] is True, (name, report["errors"])
        paths: list[str] = []
        _glb_paths(report["files"], paths)
        assert paths, name
        for p in paths:
            raw = Path(p).read_bytes()
            welded = _core._weld_glb(raw)
            cmp = _core._glb_corners(raw, welded)
            assert cmp["same"], f"{p}: welding changed a corner"
            assert cmp["vertices_b"] <= cmp["vertices_a"], (p, cmp)
            if p == report["files"]["glb"] and cmp["vertices_b"] == cmp["vertices_a"]:
                unshared.add(name)
            wdoc = _glb_json(welded)
            assert all("indices" in prim for m in wdoc["meshes"] for prim in m["primitives"]), p
            checked += 1
    # Faceted hull rocks have a normal of their own on every corner: nothing to share. Every other
    # example's main glb stores fewer vertices than before. (Far forms may also share none.)
    assert unshared == UNSHARED, unshared
    assert checked >= len(names)


UNSHARED = {"rock_pile.py"}


def test_a_hinged_lid_still_bakes_onto_its_box(tmp_path: Path) -> None:
    """Parts moved by joints (the strongbox's hinged lid) are not 'moving' for the bake: the
    strongbox's glb (its baked maps included) is the same with or without bake_onto_static=True."""
    src = (EXAMPLES / "strongbox.py").read_text()
    assert src.count("mw.asset(") == 1
    opted = tmp_path / "strongbox.py"
    opted.write_text(src.replace('style="realistic",', 'style="realistic", bake_onto_static=True,', 1))
    assert "bake_onto_static=True" in opted.read_text()
    a, _ = run_build(EXAMPLES / "strongbox.py", out_dir=tmp_path / "a", render="none")
    b, _ = run_build(opted, out_dir=tmp_path / "b", render="none")
    assert a["ok"] and b["ok"], (a["errors"], b["errors"])
    assert Path(a["files"]["glb"]).read_bytes() == Path(b["files"]["glb"]).read_bytes()


def test_exports_are_welded_by_default(tmp_path: Path) -> None:
    report, _ = run_build(EXAMPLES / "barrel.py", out_dir=tmp_path, render="none")
    data = Path(report["files"]["glb"]).read_bytes()
    doc = _glb_json(data)
    for m in doc["meshes"]:
        for prim in m["primitives"]:
            idx = doc["accessors"][prim["indices"]]
            pos = doc["accessors"][prim["attributes"]["POSITION"]]
            assert idx["componentType"] == (5123 if pos["count"] <= 65535 else 5125)
            assert pos["count"] < idx["count"]
    # welding a welded file changes nothing
    assert _core._glb_corners(data, _core._weld_glb(data))["same"]


# ------------------------------------------------------------------ --pack web
def test_cli_pack_web_reports_sizes_and_quantises(tmp_path: Path) -> None:
    out = tmp_path / "toad"
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright.cli", "build", str(EXAMPLES / "toad.py"), "--out", str(out),
         "--render", "none", "--pack", "web"],
        cwd=REPO_ROOT, capture_output=True, text=True, check=False,
    )
    assert proc.returncode == 0, proc.stderr + proc.stdout
    report = json.loads((out / "report.json").read_text())
    pack = report["pack"]
    assert pack["mode"] == "web" and pack["jpeg_quality"] == 88 and pack["positions"] == "float32"
    assert pack["bytes_after"] < pack["bytes_before"]
    data = (out / "toad.glb").read_bytes()
    assert len(data) == pack["bytes_after"]
    doc = _glb_json(data)
    assert "KHR_mesh_quantization" in doc["extensionsUsed"]
    assert "KHR_mesh_quantization" not in doc.get("extensionsRequired", [])
    normals = [doc["accessors"][p["attributes"]["NORMAL"]] for m in doc["meshes"] for p in m["primitives"]]
    assert all(a["componentType"] == 5120 and a["normalized"] for a in normals)
    for mat in doc["materials"]:
        if "normalTexture" in mat:
            img = doc["images"][doc["textures"][mat["normalTexture"]["index"]]["source"]]
            assert img["mimeType"] == "image/jpeg"


def test_pack_rejects_unknown_modes(tmp_path: Path) -> None:
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright.cli", "build", str(EXAMPLES / "barrel.py"), "--out", str(tmp_path),
         "--pack", "tiny"],
        cwd=REPO_ROOT, capture_output=True, text=True, check=False,
    )
    assert proc.returncode != 0


def test_mcp_build_takes_pack(tmp_path: Path) -> None:
    res = mcp_build(script=str(EXAMPLES / "barrel.py"), seed=0, out_dir=str(tmp_path), render="none", pack="web")
    rep = json.loads(res[0].text)
    assert rep["ok"] is True
    report = json.loads((tmp_path / "report.json").read_text())
    assert report["pack"]["bytes_after"] < report["pack"]["bytes_before"]
    # without pack= the report has no "pack" entry (the worker's output only grows by addition)
    plain = tmp_path / "plain"
    mcp_build(script=str(EXAMPLES / "barrel.py"), seed=0, out_dir=str(plain), render="none")
    assert "pack" not in json.loads((plain / "report.json").read_text())


# ------------------------------------------------------------------ the duel
def test_the_duel_is_clean_fast_small_and_uses_what_the_slice_added(tmp_path: Path) -> None:
    totals = []
    for i in range(3):                           # best of three when the server is loaded
        report, _ = run_build(EXAMPLES / "skeleton_duel.py", out_dir=tmp_path / f"d{i}", pack="web")
        assert report["ok"] is True and report["clean"] is True, report["warnings"]
        totals.append(report["timings_ms"]["total"])
        if min(totals) < 3000.0:
            break
    assert min(totals) < 3000.0, totals          # standard quality, sheet and film included
    assert report["pack"]["bytes_after"] < 3.5e6
    doc = _glb_json(Path(report["files"]["glb"]).read_bytes())
    assert len(doc["skins"]) == 2
    names = {n.get("name") for n in doc["nodes"]}
    assert {"tall_root", "broad_root", "tall_pelvis", "broad_pelvis"} <= names
    moved = {doc["nodes"][c["target"]["node"]]["name"] for a in doc["animations"] for c in a["channels"]
             if c["target"]["path"] == "translation"}
    assert {"tall_pelvis", "broad_pelvis"} <= moved            # a move on a bone that is not the root
    assert [c["name"] for c in report["clips"]] == ["fight"]
    assert Path(report["files"]["films"]["fight"]).is_file()


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_the_packed_duel_as_the_plain_one(tmp_path: Path) -> None:
    plain, _ = run_build(EXAMPLES / "skeleton_duel.py", out_dir=tmp_path / "plain", render="none")
    packed, _ = run_build(EXAMPLES / "skeleton_duel.py", out_dir=tmp_path / "packed", render="none", pack="web")
    cmp = _godot(PACK_CHECK, plain["files"]["glb"], packed["files"]["glb"])
    assert cmp["triangles"][0] == cmp["triangles"][1] == plain["triangles"]
    assert cmp["max_position_m"] <= 1e-6
    assert cmp["max_normal_deg"] < 1.0
    assert cmp["max_uv"] < 2e-5
    assert cmp["max_weight"] < 0.005
    skel = _godot(SKEL_CHECK, packed["files"]["glb"], "fight", "broad_pelvis", "0,1.7")
    assert len(skel["skeletons"]) == 2 and skel["animations"] == {"fight": 6.0}
