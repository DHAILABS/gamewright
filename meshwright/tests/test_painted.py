"""Slice 9 hand-painted style tests: synthesis, unlit/lit export, atlas view, checks, examples, and Godot."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _run_cli(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-m", "meshwright.cli", *args],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )


def _read_glb_json(glb_path: Path) -> dict:
    data = glb_path.read_bytes()
    assert data[:4] == b"glTF"
    jlen = struct.unpack_from("<I", data, 12)[0]
    return json.loads(data[20 : 20 + jlen])


def _png_size(png_path: Path) -> tuple[int, int]:
    raw = png_path.read_bytes()
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def _inspect_godot(glb_path: Path) -> dict:
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"Godot failed on {glb_path}:\n{proc.stdout}\n{proc.stderr}"
    for line in reversed(proc.stdout.splitlines()):
        s = line.strip()
        if s.startswith("{") and s.endswith("}"):
            return json.loads(s)
    raise AssertionError(f"No JSON line in Godot output:\n{proc.stdout}")


def test_painted_config_api_and_validation() -> None:
    p_def = mw.painted()
    assert p_def.light == "up left front"
    assert p_def.warmth == pytest.approx(0.5)
    assert p_def.edges == pytest.approx(0.6)
    assert p_def.strokes == pytest.approx(0.5)
    assert p_def.lit is False
    assert p_def == mw.painted(light="up left front", warmth=0.5, edges=0.6, strokes=0.5, lit=False)
    assert "Painted(" in repr(p_def)

    p_lit = mw.painted(light="up_right", warmth=0.8, edges=0.3, strokes=0.7, lit=True)
    assert p_lit.light == "up right"
    assert p_lit.lit is True
    assert p_lit != p_def

    box = mw.box(0.3, 0.3, 0.3, material=mw.material("oak"), name="crate").place("bottom", at=mw.ORIGIN)
    a = mw.asset("painted_test", box, style="painted", painted=p_lit)
    assert a.triangles == 12

    with pytest.raises(ValueError):
        mw.painted(light="up down")
    with pytest.raises(ValueError):
        mw.painted(light="sideways")
    with pytest.raises(ValueError):
        mw.painted(warmth=1.5)
    with pytest.raises(ValueError):
        mw.painted(edges=-0.1)
    with pytest.raises(ValueError):
        mw.painted(strokes=2.0)
    with pytest.raises(TypeError):
        mw.asset("bad_painted", box, style="painted", painted="not_painted")  # type: ignore[arg-type]


def test_water_bucket_example_painted_sheet_maps_and_atlas(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "water_bucket.py"

    # Full sheet build (deterministic)
    out1 = tmp_path / "wb_1"
    out2 = tmp_path / "wb_2"
    rep1, _ = run_build(script, seed=0, out_dir=out1, render="sheet")
    rep2, _ = run_build(script, seed=0, out_dir=out2, render="sheet")
    assert rep1["ok"] is True
    assert rep1["errors"] == []
    assert rep1["warnings"] == []
    assert rep1["style"] == "painted"
    assert rep1["triangles"] <= 2500
    assert rep1["atlas"]["size"] == 1024
    assert rep1["atlas"]["orm_bytes"] == 0
    assert rep1["atlas"]["normal_bytes"] == 0
    assert rep1["atlas"]["base_color_bytes"] > 10_000
    assert _png_size(Path(rep1["files"]["sheet"])) == (2048, 1024)
    assert Path(rep1["files"]["glb"]).read_bytes() == Path(rep2["files"]["glb"]).read_bytes()
    assert Path(rep1["files"]["sheet"]).read_bytes() == Path(rep2["files"]["sheet"]).read_bytes()

    # Check GLB unlit contract
    g = _read_glb_json(Path(rep1["files"]["glb"]))
    assert g["extensionsUsed"] == ["KHR_materials_unlit"]
    assert len(g["images"]) == 1
    assert g["images"][0]["mimeType"] == "image/jpeg"
    assert "KHR_materials_unlit" in g["materials"][0]["extensions"]
    assert "normalTexture" not in g["materials"][0]

    # CLI --render atlas and --render maps
    out_atlas = tmp_path / "wb_atlas"
    p_atlas = _run_cli("build", str(script), "--render", "atlas", "--quality", "draft", "--out", str(out_atlas))
    assert p_atlas.returncode == 0, p_atlas.stderr
    rep_atlas = json.loads(p_atlas.stdout)
    assert rep_atlas["ok"] is True
    assert rep_atlas["warnings"] == []
    assert _png_size(Path(rep_atlas["files"]["png"])) == (1024, 1024)

    # MCP build supports style="painted" and render="atlas"
    mcp_res = mcp_build(
        script=str(script),
        out_dir=str(tmp_path / "wb_mcp"),
        render="atlas",
        style="painted",
        quality="draft",
    )
    assert len(mcp_res) == 2
    assert json.loads(mcp_res[0].text)["style"] == "painted"
    assert mcp_res[1].type == "image"


def test_potion_shelf_painted_and_realistic_side_by_side(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "potion_shelf.py"

    # Painted style (default on asset)
    rep_p, _ = run_build(script, seed=0, out_dir=tmp_path / "ps_painted", render="sheet", style="painted")
    assert rep_p["ok"] is True
    assert rep_p["errors"] == []
    assert rep_p["warnings"] == []
    assert rep_p["style"] == "painted"
    assert rep_p["atlas"]["orm_bytes"] == 0
    assert rep_p["atlas"]["normal_bytes"] == 0

    g_p = _read_glb_json(Path(rep_p["files"]["glb"]))
    assert g_p["extensionsUsed"] == ["KHR_materials_unlit"]
    assert len(g_p["images"]) == 1

    # Realistic style override via CLI/runner
    rep_r, _ = run_build(script, seed=0, out_dir=tmp_path / "ps_realistic", render="sheet", style="realistic")
    assert rep_r["ok"] is True
    assert rep_r["errors"] == []
    assert rep_r["warnings"] == []
    assert rep_r["style"] == "realistic"
    assert rep_r["atlas"]["orm_bytes"] > 0
    assert rep_r["atlas"]["normal_bytes"] > 0

    g_r = _read_glb_json(Path(rep_r["files"]["glb"]))
    assert "extensionsUsed" not in g_r
    assert len(g_r["images"]) == 3
    assert Path(rep_p["files"]["png"]).read_bytes() != Path(rep_r["files"]["png"]).read_bytes()


def test_painted_matte_lit_export_and_bad_checks_via_python(tmp_path: Path) -> None:
    # 1. Matte lit export (lit=True)
    lit_script = tmp_path / "lit_jar.py"
    lit_script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    jar = mw.cylinder(0.14, 0.30, sides=16, material=mw.material('terracotta', wear=0.3), name='jar').smooth().place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('lit_jar', jar, style='painted', painted=mw.painted(lit=True))\n",
        encoding="utf-8",
    )
    rep_lit, _ = run_build(lit_script, seed=0, out_dir=tmp_path / "lit_out", render="view", quality="draft")
    assert rep_lit["ok"] is True
    assert rep_lit["warnings"] == []
    g_lit = _read_glb_json(Path(rep_lit["files"]["glb"]))
    assert "extensionsUsed" not in g_lit
    assert len(g_lit["images"]) == 1
    m0 = g_lit["materials"][0]
    assert "extensions" not in m0
    assert "normalTexture" not in m0
    assert m0["pbrMetallicRoughness"]["roughnessFactor"] == pytest.approx(1.0)
    assert m0["pbrMetallicRoughness"]["metallicFactor"] == pytest.approx(0.0)

    if GODOT_BIN is not None:
        gd_lit = _inspect_godot(Path(rep_lit["files"]["glb"]))
        assert gd_lit["unlit_meshes"] == []
        assert gd_lit["matte_lit_meshes"] == ["jar"]
        assert gd_lit["textured_meshes"] == ["jar"]
        assert gd_lit["normal_meshes"] == []

    # 2. Bad case triggering painted_flat and painted_value
    bad_script = tmp_path / "bad_dark_flat.py"
    bad_script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    p = mw.box(0.3, 0.3, 0.3, material=mw.material('plaster', tint='#040404'), name='charcoal_cube').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('bad_dark_flat', p, style='painted', painted=mw.painted(warmth=0.0, edges=0.0, strokes=0.0))\n",
        encoding="utf-8",
    )
    rep_bad, _ = run_build(bad_script, seed=0, out_dir=tmp_path / "bad_out", render="none", quality="draft")
    codes = {w["code"] for w in rep_bad["warnings"]}
    assert "painted_flat" in codes
    assert "painted_value" in codes
    pf = next(w for w in rep_bad["warnings"] if w["code"] == "painted_flat")
    assert pf["part"] == "charcoal_cube"


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
@pytest.mark.parametrize("example_name", ["water_bucket.py", "potion_shelf.py"])
def test_godot_loads_painted_examples_unlit_with_painted_texture(
    tmp_path: Path, example_name: str
) -> None:
    out_dir = tmp_path / example_name.removesuffix(".py")
    rep, _ = run_build(
        REPO_ROOT / "examples" / example_name,
        seed=0,
        out_dir=out_dir,
        render="none",
        style="painted",
        quality="standard",
    )
    assert rep["ok"] is True
    assert rep["warnings"] == []
    assert rep["style"] == "painted"

    gd = _inspect_godot(Path(rep["files"]["glb"]))
    assert gd["triangles"] == rep["triangles"]
    all_meshes = set(gd["meshes"])
    assert len(all_meshes) == len(rep["parts"])
    assert set(gd["unlit_meshes"]) == all_meshes
    assert set(gd["textured_meshes"]) == all_meshes
    assert set(gd["uv_meshes"]) == all_meshes
    assert gd["normal_meshes"] == []
    assert gd["orm_meshes"] == []
    assert gd["tangent_meshes"] == []

    for key in ("min", "max"):
        for axis in range(3):
            assert abs(gd["aabb_m"][key][axis] - rep["bounds_m"][key][axis]) <= 0.001, (
                f"{example_name} AABB {key}[{axis}] mismatch"
            )


def test_painted_intersections_snowy_roof_strider_and_lineup_views(tmp_path: Path) -> None:
    # 1. Soft cover + cover shells in painted style (examples/snowy_roof.py --style painted)
    rep_snow, _ = run_build(
        REPO_ROOT / "examples" / "snowy_roof.py",
        seed=0,
        out_dir=tmp_path / "snow_painted",
        render="sheet",
        style="painted",
        quality="draft",
    )
    assert rep_snow["ok"] is True
    assert rep_snow["warnings"] == []
    assert rep_snow["style"] == "painted"
    assert len(rep_snow.get("cover_shells", [])) >= 1
    if GODOT_BIN is not None:
        gd_snow = _inspect_godot(Path(rep_snow["files"]["glb"]))
        assert set(gd_snow["unlit_meshes"]) == set(gd_snow["meshes"])
        assert gd_snow["normal_meshes"] == []

    # 2. Rig report + bones overlay in painted style (examples/strider.py --style painted)
    rep_rig, _ = run_build(
        REPO_ROOT / "examples" / "strider.py",
        seed=0,
        out_dir=tmp_path / "strider_painted",
        render="sheet",
        style="painted",
        quality="draft",
    )
    assert rep_rig["ok"] is True
    assert rep_rig["style"] == "painted"
    painted_warns = {w["code"] for w in rep_rig["warnings"]} & {
        "painted_flat",
        "painted_value",
        "atlas_seam",
    }
    assert painted_warns == set()
    assert "rig" in rep_rig
    assert len(rep_rig["rig"]["skeletons"]) >= 1
    assert len(rep_rig["rig"]["parts"]) == len(rep_rig["parts"])
    assert Path(rep_rig["files"]["sheet"]).is_file()

    # 3. Painted lineup views (--seeds + --lineup-view) differ from realistic
    rep_lu_p, _ = run_build(
        REPO_ROOT / "examples" / "water_bucket.py",
        seeds=[0, 1],
        out_dir=tmp_path / "wb_lu_painted",
        render="view",
        style="painted",
        quality="draft",
        lineup_view="front left",
    )
    rep_lu_r, _ = run_build(
        REPO_ROOT / "examples" / "water_bucket.py",
        seeds=[0, 1],
        out_dir=tmp_path / "wb_lu_realistic",
        render="view",
        style="realistic",
        quality="draft",
        lineup_view="front left",
    )
    assert rep_lu_p["ok"] is True
    assert rep_lu_r["ok"] is True
    lu_p_path = Path(rep_lu_p["files"]["lineup"])
    lu_r_path = Path(rep_lu_r["files"]["lineup"])
    assert _png_size(lu_p_path) == (1024, 556)
    assert _png_size(lu_r_path) == (1024, 556)
    assert lu_p_path.read_bytes() != lu_r_path.read_bytes()


def test_painted_intersections_glass_liquids_lacquer_and_cutout(tmp_path: Path) -> None:
    # 1. Painted glass + frosted glass + coloured liquids (examples/potion_bottles.py --style painted)
    rep_b_p, _ = run_build(
        REPO_ROOT / "examples" / "potion_bottles.py",
        seed=0,
        out_dir=tmp_path / "bottles_painted",
        render="sheet",
        style="painted",
        quality="draft",
    )
    rep_b_r, _ = run_build(
        REPO_ROOT / "examples" / "potion_bottles.py",
        seed=0,
        out_dir=tmp_path / "bottles_realistic",
        render="view",
        style="realistic",
        quality="draft",
    )
    assert rep_b_p["ok"] is True
    assert rep_b_p["errors"] == []
    assert rep_b_p["warnings"] == []
    assert rep_b_p["style"] == "painted"
    assert Path(rep_b_p["files"]["png"]).read_bytes() != Path(rep_b_r["files"]["png"]).read_bytes()

    if GODOT_BIN is not None:
        gd_b = _inspect_godot(Path(rep_b_p["files"]["glb"]))
        assert set(gd_b["unlit_meshes"]) == set(gd_b["meshes"])
        assert len(gd_b["blend_meshes"]) >= 3
        assert gd_b["normal_meshes"] == []
        assert gd_b["orm_meshes"] == []
        for key in ("min", "max"):
            for axis in range(3):
                assert abs(gd_b["aabb_m"][key][axis] - rep_b_p["bounds_m"][key][axis]) <= 0.001

    # 2. Painted clear glass + lacquered wood + brass cutout grille (examples/display_case.py --style painted)
    rep_c_p, _ = run_build(
        REPO_ROOT / "examples" / "display_case.py",
        seed=0,
        out_dir=tmp_path / "case_painted",
        render="sheet",
        style="painted",
        quality="draft",
    )
    assert rep_c_p["ok"] is True
    assert rep_c_p["errors"] == []
    assert rep_c_p["warnings"] == []
    assert rep_c_p["style"] == "painted"

    if GODOT_BIN is not None:
        gd_c = _inspect_godot(Path(rep_c_p["files"]["glb"]))
        assert set(gd_c["unlit_meshes"]) == set(gd_c["meshes"])
        assert len(gd_c["blend_meshes"]) >= 1
        assert len(gd_c["mask_meshes"]) >= 1
        assert len(gd_c["double_sided_meshes"]) >= 2
        assert gd_c["normal_meshes"] == []
        assert gd_c["orm_meshes"] == []
        for key in ("min", "max"):
            for axis in range(3):
                assert abs(gd_c["aabb_m"][key][axis] - rep_c_p["bounds_m"][key][axis]) <= 0.001


def test_painted_intersections_slice8b_blacking_deposits_mortarless_brick_and_stages(
    tmp_path: Path,
) -> None:
    script = tmp_path / "painted_8b.py"
    script.write_text(
        """
import meshwright as mw

def build(seed=0):
    pal = mw.palette({
        "mortar": "#d8d0c0",
        "brick_red": "#a84e36",
        "plaster_wall": "#d6cbb8",
        "dark_iron": "#2e3034",
    })
    hearth = mw.box(
        0.72, 0.06, 0.36,
        material=mw.material("plaster", tint=pal.mortar, wear=0.05, grime=0.03),
        bevel=0.004,
        name="hearth_pad",
    ).place("bottom", at=mw.ORIGIN)
    top_y = hearth.at("top").y
    stove_box = mw.box(
        0.20, 0.18, 0.16,
        material=mw.material("cast_iron", coating="blacking", wear=0.50),
        bevel=0.006,
        name="blacked_box",
    ).place("bottom", at=mw.Point(-0.18, top_y, 0.06))
    flue = mw.cylinder(
        0.042, 0.08, sides=18,
        material=mw.material("cast_iron", tint=pal.dark_iron, wear=0.45),
        name="flue_collar",
    ).place("bottom", at=stove_box.at("top").move(back=0.02))
    boss = mw.cylinder(
        0.035, 0.04, sides=16,
        material=mw.material("brass", wear=0.25),
        name="drain_boss",
    ).turn(90, "left").place("back", at=mw.Point(0.18, top_y + 0.24, -0.055))
    mat_wall = mw.material(
        "plaster",
        tint=pal.plaster_wall,
        wear=0.08,
        grime=0.03,
        deposits=[
            mw.near(flue, "soot", radius=0.12, amount=0.92, above=0.16),
            mw.near(boss, "rust", radius=0.09, amount=0.90, above=0.04),
        ],
    )
    wall = mw.box(
        0.68, 0.42, 0.05,
        material=mat_wall,
        bevel=0.004,
        name="back_wall",
    ).place("bottom", at=mw.Point(0.0, top_y, -0.08))
    mat_single = mw.material("brick", tint=pal.brick_red, wear=0.10, grime=0.03, mortar=False)
    brick = mw.box(
        0.20, 0.072, 0.10,
        material=mat_single,
        bevel=0.004,
        name="single_brick",
    ).place("bottom", at=mw.Point(0.18, top_y, 0.06))
    return mw.asset(
        "painted_8b",
        hearth,
        wall,
        stove_box,
        flue,
        boss,
        brick,
        palette=pal,
        style="painted",
        budget=2500,
    )
""",
        encoding="utf-8",
    )
    rep, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / "out_8b",
        render="sheet",
        style="painted",
        quality="draft",
    )
    assert rep["ok"] is True
    assert rep["errors"] == []
    assert rep["warnings"] == []
    assert rep["style"] == "painted"
    notes = rep.get("notes") or []
    assert any(n["code"] == "metal_tint_blacking" for n in notes)
    stages = rep["timings_ms"].get("bake_stages") or {}
    for key in ("atlas", "bvh", "edges", "raster", "masks", "compose", "dilate", "encode"):
        assert key in stages and stages[key] >= 0.0

    if GODOT_BIN is not None:
        gd = _inspect_godot(Path(rep["files"]["glb"]))
        assert set(gd["unlit_meshes"]) == set(gd["meshes"])
        assert gd["normal_meshes"] == []
        assert gd["orm_meshes"] == []
        for key in ("min", "max"):
            for axis in range(3):
                assert abs(gd["aabb_m"][key][axis] - rep["bounds_m"][key][axis]) <= 0.001


def test_painted_intersections_slice10_glow_bloom_detail_tags_and_no_toon_outlines(
    tmp_path: Path,
) -> None:
    # 1. Glowing rocket exhaust in painted style: unlit + emissive + bloom, zero toon outlines
    rep_r, _ = run_build(
        REPO_ROOT / "examples" / "toy_rocket.py",
        seed=0,
        out_dir=tmp_path / "rocket_painted",
        render="sheet",
        style="painted",
        quality="draft",
    )
    assert rep_r["ok"] is True
    assert rep_r["errors"] == []
    assert rep_r["warnings"] == []
    assert rep_r["style"] == "painted"
    assert rep_r["triangles"] == 2340
    assert "toon" not in rep_r
    assert "omitted_parts" not in rep_r

    glb_bytes = Path(rep_r["files"]["glb"]).read_bytes()
    json_len = struct.unpack_from("<I", glb_bytes, 12)[0]
    gltf = json.loads(glb_bytes[20 : 20 + json_len].decode("utf-8"))
    assert "KHR_materials_unlit" in gltf.get("extensionsUsed", [])
    assert "KHR_materials_emissive_strength" in gltf.get("extensionsUsed", [])
    assert any("emissiveFactor" in m for m in gltf["materials"])
    assert all("extras" not in m for m in gltf["materials"])

    if GODOT_BIN is not None:
        gd_r = _inspect_godot(Path(rep_r["files"]["glb"]))
        assert set(gd_r["unlit_meshes"]) == set(gd_r["meshes"])
        assert gd_r["normal_meshes"] == []
        assert gd_r["orm_meshes"] == []
        for key in ("min", "max"):
            for axis in range(3):
                assert abs(gd_r["aabb_m"][key][axis] - rep_r["bounds_m"][key][axis]) <= 0.001

    # 2. `.detail("fine")` rivets are kept in painted style (omitted only in toon) with zero outlines
    rep_m, _ = run_build(
        REPO_ROOT / "examples" / "mailbox.py",
        seed=0,
        out_dir=tmp_path / "mailbox_painted",
        render="view",
        style="painted",
        quality="draft",
    )
    assert rep_m["ok"] is True
    assert rep_m["style"] == "painted"
    assert rep_m["triangles"] == 1282
    assert "omitted_parts" not in rep_m
    assert "toon" not in rep_m

    # 3. `--render atlas` works in toon style via shared atlas outline tile
    rep_ta, _ = run_build(
        REPO_ROOT / "examples" / "toy_rocket.py",
        seed=0,
        out_dir=tmp_path / "rocket_toon_atlas",
        render="atlas",
        style="toon",
        quality="draft",
    )
    assert rep_ta["ok"] is True
    assert _png_size(Path(rep_ta["files"]["png"])) == (1024, 1024)
