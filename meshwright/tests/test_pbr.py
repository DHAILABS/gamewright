"""Slice 8 realistic PBR tests: materials, styles, baking, views, checks, CLI, MCP, and examples."""

from __future__ import annotations

import json
import struct
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent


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


def test_materials_catalog_and_api() -> None:
    lines = mw.materials()
    assert isinstance(lines, list)
    assert len(lines) >= 22  # 16 bases + 6 coatings
    joined = "\n".join(lines)
    for base in (
        "oak",
        "pine",
        "weathered_wood",
        "bark",
        "granite",
        "sandstone",
        "brick",
        "plaster",
        "terracotta",
        "glazed_ceramic",
        "cast_iron",
        "steel",
        "brass",
        "copper",
        "leather",
        "linen",
    ):
        assert base in joined, f"missing base {base} in mw.materials()"
    for coat in ("paint", "varnish", "rust", "soot", "verdigris", "enamel"):
        assert coat in joined, f"missing coating {coat} in mw.materials()"

    mat = mw.material(
        "steel",
        coating="paint",
        coating_tint="#9e2b24",
        wear=0.4,
        grime=0.2,
        scale=1.2,
        seed=7,
    )
    assert mat.base == "steel"
    assert mat.coating == "paint"
    assert mat.wear == pytest.approx(0.4)
    assert mat.grime == pytest.approx(0.2)

    # material= accepted on primitives and .material() method works on Part & Group
    b = mw.box(0.4, 0.3, 0.2, material=mat, name="b")
    c = mw.cylinder(0.1, 0.3, material=mw.material("brass"), name="c")
    g = mw.group("g", b, c).material(mw.material("oak"))
    a = mw.asset("test_mat", g, style="realistic", unique_uv=False, textures=1024)
    assert a.triangles > 0

    with pytest.raises(ValueError):
        mw.material("unobtanium")
    with pytest.raises(ValueError):
        mw.material("oak", coating="chrome")
    with pytest.raises(ValueError):
        mw.material("oak", wear=1.5)


def test_toolbox_example_builds_clean_in_both_styles(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "toolbox.py"

    # Realistic (default declared on asset)
    out_real = tmp_path / "toolbox_real"
    rep_real, _ = run_build(script, seed=0, out_dir=out_real, render="sheet")
    assert rep_real["ok"] is True
    assert rep_real["errors"] == []
    assert rep_real["warnings"] == []
    assert rep_real["style"] == "realistic"
    assert rep_real["atlas"]["size"] == 1024
    assert rep_real["atlas"]["gutter_px"] >= 4
    assert rep_real["atlas"]["packing_efficiency"] > 0.5
    assert rep_real["atlas"]["shared_groups"] >= 1
    assert rep_real["timings_ms"]["bake"] > 0.0
    assert rep_real["timings_ms"]["render"] > 0.0
    assert Path(rep_real["files"]["glb"]).stat().st_size < 3 * 1024 * 1024
    assert Path(rep_real["files"]["png"]).is_file()
    assert Path(rep_real["files"]["sheet"]).is_file()

    # Check GLB structure: 3 embedded images (JPEG albedo, JPEG ORM shared, PNG normal) + TANGENT
    g = _read_glb_json(Path(rep_real["files"]["glb"]))
    assert len(g["images"]) == 3
    assert [img["mimeType"] for img in g["images"]] == ["image/jpeg", "image/jpeg", "image/png"]
    mat0 = g["materials"][0]
    assert mat0["occlusionTexture"]["index"] == mat0["pbrMetallicRoughness"]["metallicRoughnessTexture"]["index"]
    for mesh in g["meshes"]:
        for prim in mesh["primitives"]:
            assert "TANGENT" in prim["attributes"]
            assert "TEXCOORD_0" in prim["attributes"]

    # Flat style override via CLI
    out_flat = tmp_path / "toolbox_flat"
    p_flat = _run_cli("build", str(script), "--style", "flat", "--out", str(out_flat), "--render", "sheet")
    assert p_flat.returncode == 0, p_flat.stderr
    rep_flat = json.loads(p_flat.stdout)
    assert rep_flat["ok"] is True
    assert rep_flat["warnings"] == []
    assert rep_flat.get("style", "flat") == "flat"
    assert "atlas" not in rep_flat


def test_park_bench_example_builds_clean_and_renders_maps_and_pbr_views(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "park_bench.py"

    out_sheet = tmp_path / "bench_sheet"
    rep, _ = run_build(script, seed=0, out_dir=out_sheet, render="sheet")
    assert rep["ok"] is True
    assert rep["errors"] == []
    assert rep["warnings"] == []
    assert rep["style"] == "realistic"
    assert Path(rep["files"]["glb"]).stat().st_size < 3 * 1024 * 1024

    # --render maps
    out_maps = tmp_path / "bench_maps"
    p_maps = _run_cli("build", str(script), "--out", str(out_maps), "--render", "maps", "--quality", "draft")
    assert p_maps.returncode == 0, p_maps.stderr
    rep_maps = json.loads(p_maps.stdout)
    assert rep_maps["ok"] is True
    assert rep_maps["warnings"] == []
    assert rep_maps["atlas"]["size"] == 512
    assert Path(rep_maps["files"]["png"]).is_file()

    # --render "pbr front left"
    out_pbr = tmp_path / "bench_pbr"
    p_pbr = _run_cli("build", str(script), "--out", str(out_pbr), "--render", "pbr front left", "--quality", "draft")
    assert p_pbr.returncode == 0, p_pbr.stderr
    rep_pbr = json.loads(p_pbr.stdout)
    assert rep_pbr["ok"] is True
    assert rep_pbr["warnings"] == []
    assert Path(rep_pbr["files"]["png"]).is_file()


def test_quality_tiers_and_mcp_build_style_override(tmp_path: Path) -> None:
    script = tmp_path / "mini_prop.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    b = mw.box(0.3, 0.3, 0.3, material=mw.material('oak', wear=0.3), name='crate').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('mini_prop', b, style='realistic')\n",
        encoding="utf-8",
    )

    # Draft (512) and Final (2048) via CLI
    p_draft = _run_cli("build", str(script), "--quality", "draft", "--render", "none", "--out", str(tmp_path / "q_draft"))
    assert p_draft.returncode == 0, p_draft.stderr
    assert json.loads(p_draft.stdout)["atlas"]["size"] == 512

    p_final = _run_cli("build", str(script), "--quality", "final", "--render", "none", "--out", str(tmp_path / "q_final"))
    assert p_final.returncode == 0, p_final.stderr
    assert json.loads(p_final.stdout)["atlas"]["size"] == 2048

    # MCP build accepts style= and quality=
    mcp_items = mcp_build(
        script=str(script),
        out_dir=str(tmp_path / "mcp_out"),
        render="maps",
        style="realistic",
        quality="draft",
    )
    mcp_res = json.loads(mcp_items[0].text)
    assert mcp_res["ok"] is True
    assert mcp_res["style"] == "realistic"
    assert mcp_res["atlas"]["size"] == 512


def test_pbr_checks_metal_tint_texture_budget_and_uv_stretch_via_python(tmp_path: Path) -> None:
    # 1. metal_tint & texture_budget
    s1 = tmp_path / "bad_metal.py"
    s1.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    m = mw.material('steel', tint='#060606')\n"
        "    p = mw.box(0.3, 0.3, 0.3, material=m, name='dark_bar').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('bad_metal', p, style='realistic', textures=512)\n",
        encoding="utf-8",
    )
    rep1, _ = run_build(s1, seed=0, out_dir=tmp_path / "o1", render="none", quality="standard")
    codes1 = {w["code"] for w in rep1["warnings"]}
    assert "metal_tint" in codes1
    assert "texture_budget" in codes1
    mt = next(w for w in rep1["warnings"] if w["code"] == "metal_tint")
    assert mt["part"] == "dark_bar"

    # 2. uv_stretch on twisted cylinder
    s2 = tmp_path / "bad_stretch.py"
    s2.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    c = mw.cylinder(0.20, 0.50, sides=16, material=mw.material('copper'), name='twisted_col').twist(200, along='up').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('bad_stretch', c, style='realistic')\n",
        encoding="utf-8",
    )
    rep2, _ = run_build(s2, seed=0, out_dir=tmp_path / "o2", render="none", quality="draft")
    uv_ws = [w for w in rep2["warnings"] if w["code"] == "uv_stretch"]
    assert len(uv_ws) == 1
    assert uv_ws[0]["part"] == "twisted_col"


def test_slice7_tiled_example_upgrades_cleanly_to_realistic_style(tmp_path: Path) -> None:
    rep, _ = run_build(
        REPO_ROOT / "examples" / "bookcase_module.py",
        seed=0,
        out_dir=tmp_path / "bc_real",
        render="tiled",
        style="realistic",
        quality="draft",
    )
    assert rep["ok"] is True
    assert rep["style"] == "realistic"
    assert rep["atlas"]["size"] == 512
    assert Path(rep["files"]["png"]).is_file()


def test_slice7b_merge_snowy_roof_strider_and_lineup_views_in_realistic_style(tmp_path: Path) -> None:
    # 1. snowy_roof.py (soft cover + closed snow cover shells + shelter) in realistic style
    out_sr = tmp_path / "snowy_real"
    rep_sr, _ = run_build(
        REPO_ROOT / "examples" / "snowy_roof.py",
        seed=0,
        out_dir=out_sr,
        render="sheet",
        style="realistic",
        quality="draft",
    )
    assert rep_sr["ok"] is True
    assert rep_sr["style"] == "realistic"
    assert rep_sr["warnings"] == []
    assert len(rep_sr.get("cover_shells", [])) == 2
    assert Path(rep_sr["files"]["sheet"]).is_file()

    # 2. strider.py (rigged creature) in realistic style: rig report + bones overlay on parts tile
    out_st = tmp_path / "strider_real"
    rep_st, _ = run_build(
        REPO_ROOT / "examples" / "strider.py",
        seed=0,
        out_dir=out_st,
        render="sheet",
        style="realistic",
        quality="draft",
    )
    assert rep_st["ok"] is True
    assert rep_st["style"] == "realistic"
    assert "rig" in rep_st and len(rep_st["rig"]["parts"]) == len(rep_st["parts"])
    assert Path(rep_st["files"]["sheet"]).is_file()

    # 3. Lineup views (front, front left, top) in realistic style via CLI & MCP
    lineup_pngs: dict[str, bytes] = {}
    for lv in ("front", "front left", "top"):
        p = _run_cli(
            "build",
            str(REPO_ROOT / "examples" / "toolbox.py"),
            "--seeds",
            "0,1",
            "--lineup-view",
            lv,
            "--quality",
            "draft",
            "--out",
            str(tmp_path / f"lu_{lv.replace(' ', '_')}"),
        )
        assert p.returncode == 0, p.stderr
        rep_lu = json.loads(p.stdout)
        assert rep_lu["ok"] is True
        lineup_pngs[lv] = Path(rep_lu["files"]["lineup"]).read_bytes()
    assert lineup_pngs["front"] != lineup_pngs["front left"]
    assert lineup_pngs["front"] != lineup_pngs["top"]
    assert lineup_pngs["front left"] != lineup_pngs["top"]

    # Realistic lineup differs visually from flat lineup for the same view
    p_flat_lu = _run_cli(
        "build",
        str(REPO_ROOT / "examples" / "toolbox.py"),
        "--seeds",
        "0,1",
        "--style",
        "flat",
        "--lineup-view",
        "front left",
        "--out",
        str(tmp_path / "lu_flat_fl"),
    )
    assert p_flat_lu.returncode == 0, p_flat_lu.stderr
    flat_lu_bytes = Path(json.loads(p_flat_lu.stdout)["files"]["lineup"]).read_bytes()
    assert lineup_pngs["front left"] != flat_lu_bytes

    # MCP build with style="realistic" + lineup_view="top"
    mcp_lu = mcp_build(
        script=str(REPO_ROOT / "examples" / "toolbox.py"),
        seeds=[0, 1],
        out_dir=str(tmp_path / "mcp_lu_top"),
        style="realistic",
        quality="draft",
        lineup_view="top",
    )
    assert len(mcp_lu) == 2
    assert json.loads(mcp_lu[0].text)["ok"] is True
