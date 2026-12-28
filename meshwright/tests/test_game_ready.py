"""Slice 19 end-to-end tests: collision shapes, LOD chain, morph targets, lightmap UV2,
instancing, market_stall example, seed library entry, and Godot 4 headless verification.
"""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._library import search_library
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
SEED_LIBRARY = REPO_ROOT / "library"
GODOT_BIN = shutil.which("godot")


def _parse_glb_json(path: Path) -> dict:
    raw = path.read_bytes()
    assert raw[:4] == b"glTF", f"not a GLB: {path}"
    json_len = struct.unpack("<I", raw[12:16])[0]
    assert raw[16:20] == b"JSON"
    return json.loads(raw[20 : 20 + json_len].decode("utf-8"))


def _run_godot_game_check(glb_path: Path) -> dict:
    assert GODOT_BIN is not None, "godot binary not found on PATH"
    proc = subprocess.run(
        [
            GODOT_BIN,
            "--headless",
            "--script",
            str(REPO_ROOT / "tools" / "godot_game_check.gd"),
            "--",
            str(glb_path),
        ],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
        timeout=60,
    )
    assert proc.returncode == 0, f"Godot check failed:\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
    json_lines = [ln.strip() for ln in proc.stdout.splitlines() if ln.strip().startswith("{")]
    assert json_lines, f"No JSON output from godot_game_check.gd:\n{proc.stdout}"
    data = json.loads(json_lines[-1])
    assert data["ok"] is True, data
    return data


def test_collision_auto_overrides_manual_and_checks(tmp_path: Path) -> None:
    script = tmp_path / "col_props.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    counter = mw.box(1.4, 0.8, 0.7, color='#7a5533', name='counter').place('bottom', at=mw.ORIGIN)\n"
        "    pole = mw.cylinder(0.06, 1.8, sides=12, color='#6a4528', name='pole').place('bottom', at=mw.Point(0.6, 0.0, 0.0)).collide('capsule')\n"
        "    rock = mw.box(0.35, 0.35, 0.35, color='#666666', name='rock').place('bottom', at=counter.at('top')).collide('mesh')\n"
        "    knob = mw.box(0.04, 0.04, 0.04, color='#b89030', name='knob').place('bottom', at=counter.at('top').move(right=0.4)).detail('fine')\n"
        "    extra = mw.box(0.3, 0.25, 0.3, color='#4a4a4a', name='extra').place('bottom', at=counter.at('top').move(left=0.4)).collide('none')\n"
        "    manual = mw.collider(mw.box(0.3, 0.25, 0.3, color='#4a4a4a').place('bottom', at=counter.at('top').move(left=0.4)), name='counter_col')\n"
        "    return mw.asset('col_props', counter, pole, rock, knob, extra, manual, style='neutral', collision='auto', budget=5000)\n",
        encoding="utf-8",
    )
    out = tmp_path / "out"
    report, _ = run_build(script, seed=0, out_dir=out, render="collision")
    assert report["ok"] is True, report
    assert report["errors"] == []
    assert report["warnings"] == []
    assert Path(report["files"]["png"]).is_file()

    col = report["collision"]
    assert col["mode"] == "auto"
    kinds = {s["type"] for s in col["shapes"]}
    assert {"box", "capsule", "mesh"}.issubset(kinds)
    assert any(s["name"] == "counter_col" for s in col["shapes"])
    assert not any("knob" in s["parts"] for s in col["shapes"])

    glb = Path(report["files"]["glb"])
    j = _parse_glb_json(glb)
    assert "OMI_physics_body" in j["extensionsUsed"]
    assert "OMI_physics_shape" in j["extensionsUsed"]

    if GODOT_BIN is not None:
        g = _run_godot_game_check(glb)
        assert g["static_bodies"] == 1
        classes = {s["shape_class"] for s in g["collision_shapes"]}
        assert {"BoxShape3D", "CapsuleShape3D", "ConcavePolygonShape3D"}.issubset(classes)


def test_collision_missing_and_collision_loose_warnings(tmp_path: Path) -> None:
    missing_script = tmp_path / "missing_col.py"
    missing_script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    floor = mw.box(1.6, 0.15, 1.6, color='#7a5533', name='floor').place('bottom', at=mw.ORIGIN).collide('none')\n"
        "    post = mw.box(0.15, 0.5, 0.15, color='#6a4528', name='post').place('bottom', at=floor.at('top'))\n"
        "    return mw.asset('missing_col', floor, post, style='neutral', collision='auto', budget=500)\n",
        encoding="utf-8",
    )
    rep_m, _ = run_build(missing_script, seed=0, out_dir=tmp_path / "out_m", render="none")
    assert any(w["code"] == "collision_missing" for w in rep_m["warnings"]), rep_m["warnings"]

    loose_script = tmp_path / "loose_col.py"
    loose_script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    small = mw.box(0.3, 0.3, 0.3, color='#7a5533', name='small').place('bottom', at=mw.ORIGIN).collide('none')\n"
        "    giant = mw.collider(mw.box(2.2, 2.2, 2.2, color='#7a5533').place('bottom', at=mw.ORIGIN), name='giant_col')\n"
        "    return mw.asset('loose_col', small, giant, style='neutral', budget=500)\n",
        encoding="utf-8",
    )
    rep_l, _ = run_build(loose_script, seed=0, out_dir=tmp_path / "out_l", render="none")
    assert any(w["code"] == "collision_loose" for w in rep_l["warnings"]), rep_l["warnings"]


def test_lod_chain_standalone_tile_and_separate_glbs(tmp_path: Path) -> None:
    script = tmp_path / "lod_urn.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    urn = mw.lathe([(0.22, 0.0), (0.36, 0.25), (0.34, 0.60), (0.20, 0.85)], sides=24, color='#9a5c3a', name='urn').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('lod_urn', urn, style='neutral', lod=[1.0, 0.5, 0.25, 0.1], lod_distances=[0.0, 8.0, 18.0, 35.0], budget=2000)\n",
        encoding="utf-8",
    )
    out = tmp_path / "out_lod"
    report, _ = run_build(script, seed=0, out_dir=out, render="lod")
    assert report["ok"] is True, report
    assert report["errors"] == []
    assert Path(report["files"]["png"]).is_file()
    assert Path(report["files"]["far_glb"]).is_file()
    assert "lod1" in report["files"]["lods"]
    assert "lod2" in report["files"]["lods"]
    assert Path(report["files"]["lods"]["lod1"]).is_file()
    assert Path(report["files"]["lods"]["lod2"]).is_file()

    lods = report["lod"]
    assert len(lods) == 4
    assert [l["switch_distance_m"] for l in lods] == [0.0, 8.0, 18.0, 35.0]
    assert lods[0]["triangles"] > lods[1]["triangles"] >= lods[2]["triangles"] >= lods[3]["triangles"]


def test_morph_targets_bend_scale_clip_and_tile(tmp_path: Path) -> None:
    script = tmp_path / "morph_flap.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    flap = (\n"
        "        mw.box(1.0, 0.08, 0.6, color='#b04030', name='flap')\n"
        "        .place('bottom', at=mw.ORIGIN)\n"
        "        .morph('open', lambda p: p.bend(35, along='front', toward='up'))\n"
        "        .morph('squash', scale=(1.1, 0.8, 1.1))\n"
        "    )\n"
        "    clip = mw.clip('flutter', 1.2, morphs={'open': [(0.0, 0.0), (0.6, 1.0), (1.2, 0.0)]})\n"
        "    return mw.asset('morph_flap', flap, style='neutral', clips=[clip], budget=2000)\n",
        encoding="utf-8",
    )
    out = tmp_path / "out_morph"
    report, _ = run_build(script, seed=0, out_dir=out, render="morphs")
    assert report["ok"] is True, report
    assert report["errors"] == []
    assert Path(report["files"]["png"]).is_file()
    assert len(report["morphs"]) == 2
    assert {m["target"] for m in report["morphs"]} == {"open", "squash"}

    glb = Path(report["files"]["glb"])
    j = _parse_glb_json(glb)
    assert j["meshes"][0]["extras"]["targetNames"] == ["open", "squash"]
    assert len(j["meshes"][0]["primitives"][0]["targets"]) == 2
    assert j["animations"][0]["channels"][0]["target"]["path"] == "weights"

    if GODOT_BIN is not None:
        g = _run_godot_game_check(glb)
        assert g["blend_shapes"] == [{"node": "flap", "count": 2, "names": ["open", "squash"]}]
        assert any(
            t["animation"] == "flutter" and t["track_path"].endswith(":open")
            for t in g["blend_shape_tracks"]
        ), g["blend_shape_tracks"]


def test_lightmap_uv_and_library_part_instancing(tmp_path: Path) -> None:
    script = tmp_path / "instanced_tops.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    make_top = mw.library().part('planked_top')\n"
        "    t1 = make_top(width=0.8, depth=0.6, thickness=0.04, boards=4, seed=0, name='top_l').place('bottom', at=mw.Point(-0.41, 0.0, 0.0))\n"
        "    t2 = make_top(width=0.8, depth=0.6, thickness=0.04, boards=4, seed=0, name='top_r').place('bottom', at=mw.Point(0.41, 0.0, 0.0))\n"
        "    base = mw.box(1.62, 0.04, 0.6, color='#6b4e33', name='base').place('top', at=mw.ORIGIN).move(up=0.04)\n"
        "    t1 = t1.move(up=0.04)\n"
        "    t2 = t2.move(up=0.04)\n"
        "    return mw.asset('instanced_tops', base, t1, t2, style='neutral', lightmap_uv=True, budget=2000)\n",
        encoding="utf-8",
    )
    out = tmp_path / "out_inst"
    report, _ = run_build(script, seed=0, out_dir=out, render="none", library_dir=SEED_LIBRARY)
    assert report["ok"] is True, report
    assert report["errors"] == []
    assert report["warnings"] == []
    assert report["lightmap_uv"]["overlaps"] == 0
    assert report["instancing"]["meshes_saved"] >= 6

    glb = Path(report["files"]["glb"])
    j = _parse_glb_json(glb)
    assert len(j["meshes"]) == report["instancing"]["unique_meshes"]
    assert all(
        "TEXCOORD_1" in p["attributes"]
        for m in j["meshes"]
        for p in m["primitives"]
    )


def test_market_stall_example_neutral_painted_deterministic_and_godot(tmp_path: Path) -> None:
    stall_script = REPO_ROOT / "examples" / "market_stall.py"
    out_n1 = tmp_path / "neutral_1"
    out_n2 = tmp_path / "neutral_2"
    out_p = tmp_path / "painted"

    r_n1, _ = run_build(stall_script, seed=0, out_dir=out_n1, render="sheet", timeout=120)
    assert r_n1["ok"] is True, r_n1
    assert r_n1["errors"] == []
    assert r_n1["warnings"] == []
    assert r_n1["style"] == "neutral"
    assert len(r_n1["collision"]["shapes"]) <= 16
    assert len(r_n1["lod"]) == 4
    assert r_n1["morphs"] == [{"part": "awning", "target": "wind", "max_displacement_m": pytest.approx(r_n1["morphs"][0]["max_displacement_m"], abs=1e-4)}]
    assert r_n1["morphs"][0]["max_displacement_m"] > 0.04
    assert r_n1["lightmap_uv"]["overlaps"] == 0
    assert r_n1["instancing"]["meshes_saved"] >= 100
    assert Path(r_n1["files"]["sheet"]).is_file()
    assert Path(r_n1["files"]["films"]["breeze"]).is_file()
    assert Path(r_n1["files"]["far_glb"]).is_file()
    assert Path(r_n1["files"]["lods"]["lod1"]).is_file()
    assert Path(r_n1["files"]["lods"]["lod2"]).is_file()

    # Determinism across repeated builds
    r_n2, _ = run_build(stall_script, seed=0, out_dir=out_n2, render="none", timeout=120)
    assert r_n2["ok"] is True
    assert Path(r_n1["files"]["glb"]).read_bytes() == Path(r_n2["files"]["glb"]).read_bytes()
    assert Path(r_n1["files"]["far_glb"]).read_bytes() == Path(r_n2["files"]["far_glb"]).read_bytes()

    # Painted style also builds completely clean with 0 warnings
    r_p, _ = run_build(stall_script, seed=0, out_dir=out_p, render="sheet", style="painted", timeout=120)
    assert r_p["ok"] is True, r_p
    assert r_p["errors"] == []
    assert r_p["warnings"] == []
    assert r_p["style"] == "painted"
    assert r_p["triangles"] == r_n1["triangles"]

    # Godot 4 headless verification on BOTH neutral and painted exports
    if GODOT_BIN is not None:
        for label, rep in [("neutral", r_n1), ("painted", r_p)]:
            g = _run_godot_game_check(Path(rep["files"]["glb"]))
            assert g["static_bodies"] == 1, f"{label}: {g}"
            assert len(g["collision_shapes"]) == len(rep["collision"]["shapes"]), f"{label}: {g}"
            classes = {s["shape_class"] for s in g["collision_shapes"]}
            assert "BoxShape3D" in classes and "ConvexPolygonShape3D" in classes, f"{label}: {g}"
            assert g["blend_shapes"] == [{"node": "awning", "count": 1, "names": ["wind"]}], f"{label}: {g}"
            assert len(g["blend_shape_tracks"]) == 1, f"{label}: {g}"
            assert g["blend_shape_tracks"][0]["animation"] == "breeze"
            assert g["uv2"]["meshes_with_uv2"] == g["uv2"]["meshes_total"] > 0, f"{label}: {g}"
            assert g["instancing"]["unique_mesh_ids"] < g["instancing"]["mesh_nodes"], f"{label}: {g}"
            assert g["instancing"]["meshes_saved"] == rep["instancing"]["meshes_saved"], f"{label}: {g}"
            assert len(g["lods"]) == 4, f"{label}: {g}"
            assert all(l["loaded_ok"] for l in g["lods"]), f"{label}: {g}"
            lod_tris = [l["visible_triangles"] for l in g["lods"]]
            assert lod_tris[0] > lod_tris[1] > lod_tris[2] > lod_tris[3] > 0, f"{label}: {lod_tris}"


def test_seed_library_market_stall_searchable_and_clean(tmp_path: Path) -> None:
    for kw in ("market stall", "collision", "lod", "morph", "lightmap", "instancing"):
        res = search_library(kw, library_dir=SEED_LIBRARY)
        assert res["ok"] is True
        names = [h["name"] for h in res["results"]]
        assert "market_stall" in names, f"keyword {kw!r} did not return market_stall: {names}"

    entry_script = SEED_LIBRARY / "market_stall" / "asset.py"
    rep, _ = run_build(entry_script, seed=0, out_dir=tmp_path / "lib_stall", render="none", library_dir=SEED_LIBRARY)
    assert rep["ok"] is True, rep
    assert rep["errors"] == []
    assert rep["warnings"] == []


def test_earlier_examples_unchanged_without_game_features(tmp_path: Path) -> None:
    # Bookshelf has no Slice 19 flags -> no collision/lod/morphs/lightmap_uv keys, deterministic GLB
    bookshelf = REPO_ROOT / "examples" / "bookshelf.py"
    r1, _ = run_build(bookshelf, seed=0, out_dir=tmp_path / "b1", render="none")
    r2, _ = run_build(bookshelf, seed=0, out_dir=tmp_path / "b2", render="none")
    assert r1["ok"] is True and r1["errors"] == [] and r1["warnings"] == []
    assert "collision" not in r1
    assert "lod" not in r1
    assert "morphs" not in r1
    assert "lightmap_uv" not in r1
    assert Path(r1["files"]["glb"]).read_bytes() == Path(r2["files"]["glb"]).read_bytes()
