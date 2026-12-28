"""Tests for Slice 7b findings: soft cover, cover shell, rig report, bones overlay, lineup views, snowy_roof."""

from __future__ import annotations

import base64
import json
import math
import shutil
import struct
import subprocess
import sys
from pathlib import Path

import pytest

from meshwright._runner import normalize_lineup_view, run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _png_size_bytes(raw: bytes) -> tuple[int, int]:
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def _parse_glb(glb_path: Path) -> dict:
    data = glb_path.read_bytes()
    assert data[:4] == b"glTF"
    chunk_len = struct.unpack("<I", data[12:16])[0]
    assert data[16:20] == b"JSON"
    return json.loads(data[20 : 20 + chunk_len].decode("utf-8"))


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


def test_soft_zero_byte_identical_and_soft_cover_triangle_limit(tmp_path: Path) -> None:
    script_plain = tmp_path / "plain.py"
    script_zero = tmp_path / "soft0.py"
    script_soft = tmp_path / "soft_on.py"

    base_code = """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"pine": "#3d5e3a", "snow": "#eef3f8"})
    bough = (
        mw.lathe([(0.42, 0.0), (0.36, 0.4), (0.20, 0.8), (0.0, 1.0)], sides=8, color=pal.pine, name="bough")
        .turn(70, about="left")
        .place("bottom", at=mw.ORIGIN)
        __COVER__
    )
    return mw.asset("bough_test", bough, palette=pal)
"""
    script_plain.write_text(
        base_code.replace("__COVER__", ".cover(pal.snow, facing='up', within=40.0, amount=0.75)"),
        encoding="utf-8",
    )
    script_zero.write_text(
        base_code.replace(
            "__COVER__",
            ".cover(pal.snow, facing='up', within=40.0, amount=0.75, soft=0.0, shell=0.0)",
        ),
        encoding="utf-8",
    )
    script_soft.write_text(
        base_code.replace("__COVER__", ".cover(pal.snow, facing='up', within=40.0, amount=0.85, soft=0.45)"),
        encoding="utf-8",
    )

    rep_plain, _ = run_build(script_plain, seed=0, out_dir=tmp_path / "out_plain", render="sheet")
    rep_zero, _ = run_build(script_zero, seed=0, out_dir=tmp_path / "out_zero", render="sheet")
    assert rep_plain["ok"] and rep_zero["ok"]
    assert Path(rep_plain["files"]["glb"]).read_bytes() == Path(rep_zero["files"]["glb"]).read_bytes()
    assert Path(rep_plain["files"]["sheet"]).read_bytes() == Path(rep_zero["files"]["sheet"]).read_bytes()

    rep_soft, _ = run_build(script_soft, seed=0, out_dir=tmp_path / "out_soft", render="sheet")
    assert rep_soft["ok"] is True
    assert rep_soft["warnings"] == []
    # Original bough has 54 tris; soft cover may split faces at most doubling triangles
    assert rep_soft["triangles"] <= rep_plain["triangles"] * 2
    gltf = _parse_glb(Path(rep_soft["files"]["glb"]))
    assert any("COLOR_0" in p["attributes"] for p in gltf["meshes"][0]["primitives"])


def test_cover_shell_and_skinned_loft_cover_in_python(tmp_path: Path) -> None:
    script = tmp_path / "skinned_cover.py"
    script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"bark": "#5a4634", "snow": "#f0f4f8", "stone": "#707478"})
    b0 = mw.bone("b0", (0.0, 0.25, 0.0), (0.0, 0.25, 0.5))
    b1 = mw.bone("b1", (0.0, 0.25, 0.5), (0.0, 0.25, 1.0), parent=b0)
    skel = mw.skeleton("rig", b0, b1, root=b0)

    body = (
        mw.loft(
            [
                mw.section((0.0, 0.25, 0.0), 0.36, 0.36, round=0.8),
                mw.section((0.0, 0.25, 0.5), 0.42, 0.42, round=0.8),
                mw.section((0.0, 0.25, 1.0), 0.32, 0.32, round=0.8),
            ],
            sides=8,
            color=pal.bark,
            name="body",
        )
        .skin(b0, b1, blend=0.15)
        .cover(pal.snow, facing="up", within=45.0, amount=0.9, soft=0.35, shell=0.035)
    )
    cap = (
        mw.box(0.20, 0.20, 0.20, color=pal.stone, name="cap")
        .place("center", at=(0.0, 0.25, 1.05))
        .on(b1)
        .cover(pal.snow, facing="up", soft=0.4)
    )
    pedestal = mw.box(0.25, 0.15, 0.25, color=pal.stone, name="pedestal").place("bottom", at=(0.0, 0.0, 0.25))
    clip = mw.clip("wag", 1.0, {0.0: mw.pose(), 0.5: mw.pose(b1=("up", 25.0))}, loop=True)
    return mw.asset("skinned_cover", skel, body, cap, pedestal, palette=pal, clips=[clip])
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="sheet")
    assert rep["ok"] is True
    assert rep["warnings"] == []
    part_names = [p["name"] for p in rep["parts"]]
    assert "body" in part_names
    assert "body_cover" in part_names
    assert "cap" in part_names

    rig = rep["rig"]
    by_part = {p["part"]: p for p in rig["parts"]}
    assert by_part["body"]["binding"] == "skinned"
    assert by_part["body_cover"]["binding"] == "skinned"
    assert "b1" in by_part["body_cover"]["bones"]
    assert by_part["cap"]["binding"] == "on_bone"
    assert by_part["cap"]["bone"] == "b1"
    assert by_part["pedestal"]["binding"] == "static"
    assert rig["clips"][0]["clip"] == "wag"
    assert rig["clips"][0]["moving_bones"][0]["bone"] == "b1"
    assert rig["clips"][0]["moving_bones"][0]["max_angle_deg"] == pytest.approx(25.0, abs=0.01)


def test_rig_report_on_strider_and_pump_jack_and_omitted_on_static(tmp_path: Path) -> None:
    strider_rep, _ = run_build(
        REPO_ROOT / "examples" / "strider.py",
        seed=0,
        out_dir=tmp_path / "strider",
        render="sheet",
    )
    assert strider_rep["ok"] is True
    assert strider_rep["warnings"] == []
    assert "rig" in strider_rep
    rig = strider_rep["rig"]
    assert rig["skeletons"][0]["name"] == "strider_rig"
    assert rig["skeletons"][0]["root"] == "pelvis"

    by_part = {p["part"]: p for p in rig["parts"]}
    assert by_part["body"]["binding"] == "skinned"
    assert set(by_part["body"]["bones"].keys()) == {"pelvis", "spine", "cab"}
    assert all(0.0 < w <= 1.0 for w in by_part["body"]["bones"].values())
    assert by_part["visor"] == {"part": "visor", "binding": "on_bone", "bone": "cab"}
    assert by_part["sole_l"] == {"part": "sole_l", "binding": "on_bone", "bone": "foot_l"}

    clips_by_name = {c["clip"]: c for c in rig["clips"]}
    assert set(clips_by_name.keys()) == {"walk", "stand"}
    walk_bones = {b["bone"]: b for b in clips_by_name["walk"]["moving_bones"]}
    assert "thigh_l" in walk_bones and walk_bones["thigh_l"]["max_angle_deg"] > 10.0
    assert "shin_l" in walk_bones and walk_bones["shin_l"]["max_angle_deg"] > 10.0
    assert "pelvis" in walk_bones and walk_bones["pelvis"]["max_move_m"] > 0.01
    stand_bones = {b["bone"]: b for b in clips_by_name["stand"]["moving_bones"]}
    assert stand_bones["spine"]["max_angle_deg"] == pytest.approx(2.0, abs=0.01)
    assert stand_bones["cab"]["max_angle_deg"] == pytest.approx(1.5, abs=0.01)

    # Pump jack has both static A-frame parts and bone-carried beam parts
    pj_rep, _ = run_build(
        REPO_ROOT / "examples" / "pump_jack.py",
        seed=0,
        out_dir=tmp_path / "pump_jack",
        render="none",
    )
    assert pj_rep["ok"] is True
    pj_bindings = {p["binding"] for p in pj_rep["rig"]["parts"]}
    assert "static" in pj_bindings
    assert "on_bone" in pj_bindings

    # Non-rigged asset omits "rig"
    bs_rep, _ = run_build(
        REPO_ROOT / "examples" / "bookshelf.py",
        seed=0,
        out_dir=tmp_path / "bookshelf",
        render="none",
    )
    assert bs_rep["ok"] is True
    assert "rig" not in bs_rep


def test_lineup_views_cli_and_mcp(tmp_path: Path) -> None:
    assert normalize_lineup_view("front") == "front"
    assert normalize_lineup_view("front_left") == "front left"
    assert normalize_lineup_view("  TOP ") == "top"
    with pytest.raises(ValueError):
        normalize_lineup_view("sideways")

    # CLI --lineup-view front / "front left" / top on snowy_roof
    lineup_bytes: dict[str, bytes] = {}
    for view in ("front", "front left", "top"):
        out_dir = tmp_path / f"cli_{view.replace(' ', '_')}"
        proc = subprocess.run(
            [
                sys.executable,
                "-m",
                "meshwright.cli",
                "build",
                str(REPO_ROOT / "examples" / "snowy_roof.py"),
                "--seeds",
                "0,1,2",
                "--lineup-view",
                view,
                "--out",
                str(out_dir),
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        assert proc.returncode == 0, f"CLI failed for view={view}:\n{proc.stderr}\n{proc.stdout}"
        summary = json.loads(proc.stdout)
        assert summary["ok"] is True
        assert summary["flagged_seeds"] == []
        p = Path(summary["files"]["lineup"])
        assert p.is_file()
        raw = p.read_bytes()
        w, h = _png_size_bytes(raw)
        assert w > h
        lineup_bytes[view] = raw

    assert lineup_bytes["front"] != lineup_bytes["front left"]
    assert lineup_bytes["front"] != lineup_bytes["top"]
    assert lineup_bytes["front left"] != lineup_bytes["top"]

    # Invalid CLI --lineup-view returns exit code 2
    bad_proc = subprocess.run(
        [
            sys.executable,
            "-m",
            "meshwright.cli",
            "build",
            str(REPO_ROOT / "examples" / "snowy_roof.py"),
            "--seeds",
            "0,1",
            "--lineup-view",
            "invalid",
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    assert bad_proc.returncode == 2

    # MCP build(..., seeds=[0, 1], lineup_view="front left") and lineup_view="top"
    res_fl = mcp_build(
        script=str(REPO_ROOT / "examples" / "snowy_roof.py"),
        seeds=[0, 1],
        lineup_view="front left",
        out_dir=str(tmp_path / "mcp_fl"),
    )
    assert len(res_fl) == 2
    assert json.loads(res_fl[0].text)["ok"] is True
    assert res_fl[1].type == "image"
    fl_w, fl_h = _png_size_bytes(base64.b64decode(res_fl[1].data))
    assert fl_w == 1024 and fl_h == 512 + 44

    res_top = mcp_build(
        script=str(REPO_ROOT / "examples" / "snowy_roof.py"),
        seeds=[0, 1],
        lineup_view="top",
        out_dir=str(tmp_path / "mcp_top"),
    )
    assert len(res_top) == 2
    assert json.loads(res_top[0].text)["ok"] is True
    assert res_top[1].data != res_fl[1].data

    res_bad = mcp_build(
        script=str(REPO_ROOT / "examples" / "snowy_roof.py"),
        seeds=[0, 1],
        lineup_view="upside_down",
        out_dir=str(tmp_path / "mcp_bad"),
    )
    assert len(res_bad) == 1
    assert "lineup_view" in res_bad[0].text


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_snowy_roof_example_with_cover_shells_and_vertex_colors(tmp_path: Path) -> None:
    out_dir = tmp_path / "snowy_roof"
    report, _ = run_build(
        REPO_ROOT / "examples" / "snowy_roof.py",
        seed=0,
        out_dir=out_dir,
        render="sheet",
    )
    assert report["ok"] is True
    assert report["warnings"] == []
    part_names = [p["name"] for p in report["parts"]]
    assert "roof_front_cover" in part_names
    assert "roof_back_cover" in part_names

    glb_path = Path(report["files"]["glb"])
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"Godot failed:\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
    gd = _parse_godot_json(proc.stdout)

    assert gd["triangles"] == report["triangles"]
    assert gd["meshes"] == part_names
    assert "roof_front_cover" in gd["vertex_color_meshes"]
    assert "roof_back_cover" in gd["vertex_color_meshes"]
    assert "icicles_front" in gd["vertex_color_meshes"]

    for key in ("min", "max"):
        for axis in range(3):
            assert abs(gd["aabb_m"][key][axis] - report["bounds_m"][key][axis]) <= 0.001

    # Round 2 checks on snowy_roof: bench under roof is sheltered (no vertex colors on bench_seat),
    # and cover_shells is reported in report.json.
    assert "bench_seat" not in gd["vertex_color_meshes"]
    assert "cover_shells" in report
    shell_by_part = {s["part"]: s for s in report["cover_shells"]}
    assert "roof_front_cover" in shell_by_part
    assert "roof_back_cover" in shell_by_part
    assert shell_by_part["roof_front_cover"]["triangles"] == 12


def test_round2_patches_shelter_and_shell_budget_end_to_end(tmp_path: Path) -> None:
    # 1. Single large flat up-facing top gets patchy soft cover with internal splits (<= 2x tris)
    #    and a box directly underneath a roof gets zero cover unless sheltered=False.
    script = tmp_path / "shelter_check.py"
    script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"wood": "#7a5436", "roof": "#4c392c", "snow": "#eef3f8"})
    bench_sheltered = (
        mw.box(0.8, 0.3, 0.4, color=pal.wood, name="bench_sheltered")
        .place("bottom", at=(0.0, 0.0, 0.0))
        .cover(pal.snow, facing="up", amount=0.8, soft=0.35, grain=0.2)
    )
    bench_forced = (
        mw.box(0.6, 0.3, 0.4, color=pal.wood, name="bench_forced")
        .place("bottom", at=(0.0, 0.0, -0.5))
        .cover(pal.snow, facing="up", amount=0.8, soft=0.35, grain=0.2, sheltered=False)
    )
    post = mw.box(0.12, 1.4, 0.12, color=pal.wood, name="post").place("bottom", at=(0.9, 0.0, 0.0))
    roof = (
        mw.box(2.4, 0.12, 1.8, color=pal.roof, name="roof")
        .place("bottom", at=(0.0, 1.4, -0.2))
        .cover(pal.snow, facing="up", amount=0.6, soft=0.35, grain=0.2)
    )
    return mw.asset("shelter_check", bench_sheltered, bench_forced, post, roof, palette=pal)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out_sh", render="none")
    assert rep["ok"] is True
    gltf = _parse_glb(Path(rep["files"]["glb"]))
    mesh_by_name = {m["name"]: m for m in gltf["meshes"]}
    assert not any("COLOR_0" in p["attributes"] for p in mesh_by_name["bench_sheltered"]["primitives"])
    assert any("COLOR_0" in p["attributes"] for p in mesh_by_name["bench_forced"]["primitives"])
    assert any("COLOR_0" in p["attributes"] for p in mesh_by_name["roof"]["primitives"])
    # Roof started at 12 tris; soft splitting stays strictly <= 24 tris and splits top face (> 12)
    roof_part = next(p for p in rep["parts"] if p["name"] == "roof")
    assert 12 < roof_part["triangles"] <= 24

    # 2. Shell triangle budget on many isolated boughs stays <= ceil(1.5 * covered_faces)
    shell_script = tmp_path / "bough_shell.py"
    shell_script.write_text(
        """
import math
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"pine": "#4b6b38", "snow": "#eef3f8"})
    trunk = mw.cylinder(0.12, 4.0, sides=6, color=pal.pine, name="trunk").place("bottom", at=mw.ORIGIN)
    arms = []
    for i in range(48):
        ang = i * 1.15
        y = 0.8 + i * 0.06
        r = 0.8
        arms.append(mw.rod((0.0, y, 0.0), (r * math.cos(ang), y - 0.05, r * math.sin(ang)), 0.06, sides=3, color=pal.pine))
    boughs = mw.merge("boughs", *arms).cover(pal.snow, facing="up", within=30.0, shell=0.02)
    return mw.asset("bough_shell", trunk, boughs, palette=pal)
""",
        encoding="utf-8",
    )
    rep_sh, _ = run_build(shell_script, seed=0, out_dir=tmp_path / "out_bough_shell", render="none")
    assert rep_sh["ok"] is True
    assert "cover_shells" in rep_sh
    cs = rep_sh["cover_shells"][0]
    assert cs["part"] == "boughs_cover"
    assert cs["source_part"] == "boughs"
    assert cs["triangles"] <= math.ceil(cs["covered_faces"] * 1.5)


def test_slice7_merge_textured_chipped_forms_tile_shelter_and_lineup_views(tmp_path: Path) -> None:
    """Slice 7 x Slice 7b intersections:
    1. Soft cover & cover shells on textured + chipped blocks (COLOR_0 + TEXCOORD_0 + Godot check).
    2. FORMS with per-form cover and per-form shelter + --lineup-view on forms lineups (CLI & MCP).
    3. Shelter with tile= across tile boundaries.
    4. Textured rigged creature with rig report, bones overlay, and Godot verification.
    """
    # 1. Soft cover + cover shell on textured & chipped parts, verified in Godot
    tex_cover_script = tmp_path / "tex_chip_cover.py"
    tex_cover_script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"stone": "#7e7a72", "wood": "#755032", "snow": "#f0f4f8"})
    base = (
        mw.box(1.4, 0.5, 1.2, color=pal.stone, name="plinth")
        .place("bottom", at=mw.ORIGIN)
        .texture("stone")
        .chip(0.03, seed=seed)
        .cover(pal.snow, facing="up", within=35.0, amount=0.7, soft=0.25, grain=0.2, seed=seed)
    )
    cap = (
        mw.box(0.8, 0.3, 0.8, color=pal.wood, name="cap")
        .place("bottom", at=base.at("top"))
        .texture("wood")
        .chip(0.02, seed=seed + 1)
        .cover(pal.snow, facing="up", within=35.0, amount=1.0, soft=0.15, shell=0.03, seed=seed)
    )
    return mw.asset("tex_chip_cover", base, cap, palette=pal)
""",
        encoding="utf-8",
    )
    rep_tc, _ = run_build(tex_cover_script, seed=0, out_dir=tmp_path / "out_tc", render="sheet")
    assert rep_tc["ok"] is True, rep_tc
    assert rep_tc["warnings"] == []
    assert len(rep_tc["textures"]) >= 2
    assert rep_tc["cover_shells"][0]["part"] == "cap_cover"
    glb_tc = Path(rep_tc["files"]["glb"])
    gltf_tc = _parse_glb(glb_tc)
    meshes_tc = {m["name"]: m for m in gltf_tc["meshes"]}
    assert any(
        "COLOR_0" in p["attributes"] and "TEXCOORD_0" in p["attributes"]
        for p in meshes_tc["plinth"]["primitives"]
    )
    assert all("TEXCOORD_0" in p["attributes"] for p in meshes_tc["cap_cover"]["primitives"])

    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_tc)],
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed:\n{proc.stdout}\n{proc.stderr}"
        gdata = _parse_godot_json(proc.stdout)
        assert gdata["triangles"] == rep_tc["triangles"]
        assert "plinth" in gdata["vertex_color_meshes"]
        assert "plinth" in gdata["textured_meshes"]
        assert "cap" in gdata["textured_meshes"]
        assert "cap_cover" in gdata["uv_meshes"]

    # 2. FORMS with per-form cover & per-form shelter + --lineup-view on forms lineups
    forms_script = tmp_path / "snow_forms.py"
    forms_script.write_text(
        """
import meshwright as mw

FORMS = ["roofed", "open"]

def build(seed: int = 0, form: str = "roofed") -> mw.Asset:
    pal = mw.palette({"stone": "#7a7870", "wood": "#704d30", "snow": "#eef3f8"})
    pad = mw.box(2.0, 0.14, 1.4, color=pal.stone, name="pad").place("bottom", at=mw.ORIGIN).texture("stone")
    bench = (
        mw.box(0.8, 0.42, 0.5, color=pal.wood, name="bench")
        .place("bottom", at=pad.at("top"))
        .texture("wood")
        .cover(pal.snow, facing="up", within=35.0, amount=1.0, soft=0.2, shell=0.03, seed=seed)
    )
    parts = [pad, bench]
    if form == "roofed":
        p_l = mw.box(0.14, 1.6, 0.14, color=pal.wood, name="post_l").place("bottom", at=pad.at("top").move(left=0.82))
        p_r = mw.box(0.14, 1.6, 0.14, color=pal.wood, name="post_r").place("bottom", at=pad.at("top").move(right=0.82))
        roof = (
            mw.box(2.1, 0.14, 1.5, color=pal.wood, name="roof")
            .place("bottom", at=p_l.at("top").move(right=0.82))
            .cover(pal.snow, facing="up", within=35.0, amount=1.0, soft=0.2, shell=0.04, seed=seed)
        )
        parts.extend([p_l, p_r, roof])
    return mw.asset("snow_forms", *parts, palette=pal)
""",
        encoding="utf-8",
    )
    out_f_front = tmp_path / "out_f_front"
    out_f_top = tmp_path / "out_f_top"
    rep_ff, _ = run_build(forms_script, seed=0, out_dir=out_f_front, render="sheet", lineup_view="front")
    rep_ft, _ = run_build(forms_script, seed=0, out_dir=out_f_top, render="sheet", lineup_view="top")
    assert rep_ff["ok"] is True and rep_ft["ok"] is True
    by_form = {f["form"]: f for f in rep_ff["forms"]}
    # In 'roofed', bench is sheltered -> only roof_cover exists; in 'open', bench_cover exists!
    roofed_shells = [cs["part"] for cs in by_form["roofed"].get("cover_shells", [])]
    open_shells = [cs["part"] for cs in by_form["open"].get("cover_shells", [])]
    assert "roof_cover" in roofed_shells and "bench_cover" not in roofed_shells
    assert "bench_cover" in open_shells
    lu_front_bytes = Path(rep_ff["files"]["lineup"]).read_bytes()
    lu_top_bytes = Path(rep_ft["files"]["lineup"]).read_bytes()
    assert lu_front_bytes != lu_top_bytes

    # CLI & MCP --lineup-view on tiled FORMS example (bookcase_module.py)
    out_bc_top = tmp_path / "out_bc_top"
    proc_cli = subprocess.run(
        [
            sys.executable,
            "-m",
            "meshwright.cli",
            "build",
            str(REPO_ROOT / "examples" / "bookcase_module.py"),
            "--forms",
            "full,empty",
            "--lineup-view",
            "top",
            "--out",
            str(out_bc_top),
        ],
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert proc_cli.returncode == 0, proc_cli.stderr
    rep_bc_top = json.loads(proc_cli.stdout)
    assert rep_bc_top["ok"] is True
    bc_top_bytes = Path(rep_bc_top["files"]["lineup"]).read_bytes()

    mcp_res_front = mcp_build(
        script=str(REPO_ROOT / "examples" / "bookcase_module.py"),
        forms=["full", "empty"],
        out_dir=str(tmp_path / "out_bc_mcp_front"),
        render="sheet",
        lineup_view="front",
    )
    assert json.loads(mcp_res_front[0].text)["ok"] is True
    assert len(mcp_res_front) == 3  # report + sheet + lineup
    bc_front_bytes = base64.b64decode(mcp_res_front[2].data)
    assert bc_top_bytes != bc_front_bytes

    # 3. Shelter with tile= across tile boundaries
    tile_shelter_script = tmp_path / "tile_shelter.py"
    tile_shelter_script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"stone": "#75726b", "wood": "#6e4b30", "snow": "#eef3f8"})
    base = mw.box(2.0, 0.2, 1.0, color=pal.stone, name="base").place("bottom", at=mw.ORIGIN)
    post = mw.box(0.16, 1.5, 0.16, color=pal.wood, name="post").place("bottom", at=(-0.85, 0.2, 0.0))
    eave = mw.box(1.0, 0.12, 0.9, color=pal.wood, name="eave").place("bottom", at=(-1.05, 1.7, 0.0))
    bench_edge = (
        mw.box(0.36, 0.25, 0.36, color=pal.wood, name="bench_edge")
        .place("bottom", at=(0.78, 0.2, 0.0))
        .cover(pal.snow, facing="up", within=35.0, amount=1.0, soft=0.25, seed=seed)
    )
    bench_open = (
        mw.box(0.36, 0.25, 0.36, color=pal.wood, name="bench_open")
        .place("bottom", at=(0.05, 0.2, 0.0))
        .cover(pal.snow, facing="up", within=35.0, amount=1.0, soft=0.25, seed=seed)
    )
    return mw.asset("tile_shelter", base, post, eave, bench_edge, bench_open, palette=pal, tile=2.0, overhang=["eave"])
""",
        encoding="utf-8",
    )
    rep_ts, _ = run_build(tile_shelter_script, seed=0, out_dir=tmp_path / "out_ts", render="none")
    assert rep_ts["ok"] is True
    gltf_ts = _parse_glb(Path(rep_ts["files"]["glb"]))
    ts_meshes = {m["name"]: m for m in gltf_ts["meshes"]}
    assert not any("COLOR_0" in p["attributes"] for p in ts_meshes["bench_edge"]["primitives"])
    assert any("COLOR_0" in p["attributes"] for p in ts_meshes["bench_open"]["primitives"])

    # 4. Textured rigged creature: rig report, parts tile bones overlay, and Godot check
    tex_rig_script = tmp_path / "tex_rig.py"
    tex_rig_script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"hide": "#6b472d", "cloth": "#355c7d"})
    root = mw.bone("root", (0.0, 0.4, 0.0), (0.0, 0.9, 0.0))
    neck = mw.bone("neck", (0.0, 0.9, 0.0), (0.0, 1.3, 0.0), parent=root)
    skel = mw.skeleton("skel", root, neck, root=root)
    body = (
        mw.loft(
            [
                mw.section((0.0, 0.0, 0.0), 0.24, 0.20, round=0.8),
                mw.section((0.0, 0.5, 0.0), 0.28, 0.24, round=0.8),
                mw.section((0.0, 1.0, 0.0), 0.20, 0.18, round=0.8),
            ],
            sides=8,
            color=pal.hide,
            name="body",
        )
        .texture("leather")
        .skin(root, neck)
    )
    hat = (
        mw.box(0.26, 0.26, 0.26, color=pal.cloth, name="hat")
        .place("bottom", at=(0.0, 0.98, 0.0))
        .texture("cloth")
        .on(neck)
    )
    nod = mw.clip(
        "nod",
        1.0,
        {0.0: mw.pose(), 0.5: mw.pose(neck=("left", 18.0))},
        loop=True,
    )
    return mw.asset("tex_rig", skel, body, hat, palette=pal, clips=[nod])
""",
        encoding="utf-8",
    )
    rep_tr, _ = run_build(tex_rig_script, seed=0, out_dir=tmp_path / "out_tr", render="parts")
    assert rep_tr["ok"] is True, rep_tr
    assert rep_tr["warnings"] == []
    assert len(rep_tr["textures"]) == 2
    assert "rig" in rep_tr
    assert any(p["part"] == "body" and p["binding"] == "skinned" for p in rep_tr["rig"]["parts"])
    assert any(p["part"] == "hat" and p["binding"] == "on_bone" for p in rep_tr["rig"]["parts"])
    assert _png_size_bytes(Path(rep_tr["files"]["png"]).read_bytes()) == (1024, 1024)

    if GODOT_BIN is not None:
        skel_script = REPO_ROOT / "tools" / "godot_skel_check.gd"
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(skel_script), "--", rep_tr["files"]["glb"]],
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        assert proc.returncode == 0, f"Godot skel check failed:\n{proc.stdout}\n{proc.stderr}"
        gskel = _parse_godot_json(proc.stdout)
        assert gskel["triangles"] == rep_tr["triangles"]
        assert len(gskel["skeletons"]) == 1
        assert gskel["skeletons"][0]["bones"] == ["root", "neck"]
        assert "nod" in gskel["animations"]
        # Also verify textures + UVs on the rigged creature in Godot
        proc_tex = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", rep_tr["files"]["glb"]],
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        assert proc_tex.returncode == 0, f"Godot check failed:\n{proc_tex.stdout}\n{proc_tex.stderr}"
        gtex = _parse_godot_json(proc_tex.stdout)
        assert "skel_mesh" in gtex["textured_meshes"]
        assert "skel_mesh" in gtex["uv_meshes"]


