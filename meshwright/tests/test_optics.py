"""Slice 11 tests: glass, frosted_glass, liquid, lacquer clearcoat, cut-outs, checks, and Godot."""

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

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _read_glb_json(glb_path: Path) -> dict:
    data = glb_path.read_bytes()
    assert data[:4] == b"glTF"
    jlen = struct.unpack_from("<I", data, 12)[0]
    return json.loads(data[20 : 20 + jlen])


def _run_cli(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-m", "meshwright.cli", *args],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


def test_optical_materials_and_cutout_from_api() -> None:
    catalog = "\n".join(mw.materials())
    for name in ("glass", "frosted_glass", "liquid", "lacquer"):
        assert name in catalog, f"missing {name} in mw.materials()"

    g = mw.material("glass", tint="#d8ece8", clarity=0.90)
    assert g.base == "glass"
    assert g.clarity == pytest.approx(0.90)
    assert g.cutout is None

    fg = mw.material("frosted_glass", clarity=0.65)
    assert fg.base == "frosted_glass"
    assert fg.clarity == pytest.approx(0.65)

    liq = mw.material("liquid", tint="#b82432", clarity=0.75)
    assert liq.base == "liquid"
    assert liq.clarity == pytest.approx(0.75)

    lac = mw.material("oak", coating="lacquer", wear=0.05)
    assert lac.coating == "lacquer"

    for pat in ("holes", "slots", "grille", "lattice"):
        m = mw.material("brass", cutout=pat)
        assert m.cutout == pat

    custom = mw.cutout_from([(0.5, 0.9), (0.85, 0.5), (0.5, 0.1), (0.15, 0.5)])
    assert custom.kind == "custom"
    assert custom == mw.cutout_from([(0.5, 0.9), (0.85, 0.5), (0.5, 0.1), (0.15, 0.5)])
    mc = mw.material("brass", cutout=custom)
    assert mc.cutout == "custom"

    with pytest.raises(ValueError):
        mw.material("liquid", clarity=1.2)
    with pytest.raises(ValueError):
        mw.material("brass", cutout="polka_dots")
    with pytest.raises(ValueError):
        mw.cutout_from([(0.0, 0.0), (1.0, 0.0)])  # fewer than 3 points
    with pytest.raises(ValueError):
        # Self-intersecting bowtie polygon
        mw.cutout_from([(0.0, 0.0), (1.0, 1.0), (1.0, 0.0), (0.0, 1.0)])


def test_potion_bottles_example_builds_clean_and_exports_transmission_extensions(
    tmp_path: Path,
) -> None:
    script = REPO_ROOT / "examples" / "potion_bottles.py"
    out_dir = tmp_path / "potion_bottles"
    rep, _ = run_build(script, seed=0, out_dir=out_dir, render="sheet")
    assert rep["ok"] is True
    assert rep["errors"] == []
    assert rep["warnings"] == []
    assert rep["style"] == "realistic"
    glb_path = Path(rep["files"]["glb"])
    assert glb_path.stat().st_size < 3 * 1024 * 1024
    assert Path(rep["files"]["png"]).is_file()
    assert Path(rep["files"]["sheet"]).is_file()

    g = _read_glb_json(glb_path)
    exts = set(g.get("extensionsUsed", []))
    assert {"KHR_materials_transmission", "KHR_materials_ior", "KHR_materials_volume"} <= exts
    blend_mats = [m for m in g["materials"] if m.get("alphaMode") == "BLEND"]
    assert len(blend_mats) >= 4
    for bm in blend_mats:
        assert 0.1 < bm["pbrMetallicRoughness"]["baseColorFactor"][3] < 0.96
        assert bm["extensions"]["KHR_materials_transmission"]["transmissionFactor"] > 0.1
        assert bm["extensions"]["KHR_materials_ior"]["ior"] in (pytest.approx(1.5), pytest.approx(1.333, abs=0.01))
        assert bm["extensions"]["KHR_materials_volume"]["thicknessFactor"] >= 0.002

    # Flat style override builds cleanly with zero warnings
    p_flat = _run_cli(
        "build",
        str(script),
        "--style",
        "flat",
        "--render",
        "sheet",
        "--out",
        str(tmp_path / "potion_flat"),
    )
    assert p_flat.returncode == 0, p_flat.stderr
    rep_flat = json.loads(p_flat.stdout)
    assert rep_flat["ok"] is True
    assert rep_flat["warnings"] == []


def test_display_case_example_builds_clean_and_exports_lacquer_glass_and_cutout(
    tmp_path: Path,
) -> None:
    script = REPO_ROOT / "examples" / "display_case.py"
    out_dir = tmp_path / "display_case"
    rep, _ = run_build(script, seed=0, out_dir=out_dir, render="sheet")
    assert rep["ok"] is True
    assert rep["errors"] == []
    assert rep["warnings"] == []
    assert rep["style"] == "realistic"
    glb_path = Path(rep["files"]["glb"])
    assert glb_path.stat().st_size < 3 * 1024 * 1024
    assert Path(rep["files"]["png"]).is_file()
    assert Path(rep["files"]["sheet"]).is_file()

    g = _read_glb_json(glb_path)
    # RGBA PNG for base colour because cutout mask is present
    assert g["images"][0]["mimeType"] == "image/png"
    assert g["images"][1]["mimeType"] == "image/jpeg"
    assert g["images"][2]["mimeType"] == "image/png"

    exts = set(g.get("extensionsUsed", []))
    assert {
        "KHR_materials_clearcoat",
        "KHR_materials_transmission",
        "KHR_materials_ior",
        "KHR_materials_volume",
    } <= exts

    assert any(
        "KHR_materials_clearcoat" in m.get("extensions", {}) for m in g["materials"]
    )
    mask_mats = [m for m in g["materials"] if m.get("alphaMode") == "MASK"]
    assert len(mask_mats) == 1
    assert mask_mats[0].get("doubleSided") is True
    assert mask_mats[0].get("alphaCutoff") == pytest.approx(0.5)

    blend_mats = [m for m in g["materials"] if m.get("alphaMode") == "BLEND"]
    assert len(blend_mats) >= 1

    # Flat style override builds cleanly
    p_flat = _run_cli(
        "build",
        str(script),
        "--style",
        "flat",
        "--render",
        "sheet",
        "--out",
        str(tmp_path / "case_flat"),
    )
    assert p_flat.returncode == 0, p_flat.stderr
    rep_flat = json.loads(p_flat.stdout)
    assert rep_flat["ok"] is True
    assert rep_flat["warnings"] == []


def test_custom_cutout_from_and_optical_checks_via_python(tmp_path: Path) -> None:
    # 1. Custom cutout_from polygon builds cleanly with MASK + doubleSided and zero cutout_fringe
    s_custom = tmp_path / "fretwork_screen.py"
    s_custom.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    shape = mw.cutout_from([(0.5, 0.92), (0.86, 0.5), (0.5, 0.08), (0.14, 0.5)])\n"
        "    mat = mw.material('brass', cutout=shape)\n"
        "    stand = mw.box(0.32, 0.02, 0.12, material=mw.material('oak'), name='stand').place('bottom', at=mw.ORIGIN)\n"
        "    panel = mw.box(0.28, 0.28, 0.005, material=mat, name='screen').place('bottom', at=stand.at('top'))\n"
        "    return mw.asset('fretwork_screen', stand, panel, style='realistic')\n",
        encoding="utf-8",
    )
    rep_c, _ = run_build(s_custom, seed=0, out_dir=tmp_path / "o_custom", render="view", quality="draft")
    assert rep_c["ok"] is True
    assert rep_c["warnings"] == []
    g_c = _read_glb_json(Path(rep_c["files"]["glb"]))
    assert any(m.get("alphaMode") == "MASK" and m.get("doubleSided") is True for m in g_c["materials"])

    # 2. Bad case: glass thinner than 2 mm triggers `glass_thin` and empty glass triggers `transparent_inside`
    s_bad = tmp_path / "empty_thin_glass.py"
    s_bad.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    pane = mw.box(0.24, 0.24, 0.001, material=mw.material('glass'), name='wafer_pane').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('empty_thin_glass', pane, style='realistic')\n",
        encoding="utf-8",
    )
    rep_b, _ = run_build(s_bad, seed=0, out_dir=tmp_path / "o_bad", render="none", quality="draft")
    assert rep_b["ok"] is True
    codes = {w["code"] for w in rep_b["warnings"]}
    assert "glass_thin" in codes
    assert "transparent_inside" in codes


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_potion_bottles_and_display_case_optical_materials(tmp_path: Path) -> None:
    def _inspect(glb: Path) -> dict:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed on {glb}:\n{proc.stdout}\n{proc.stderr}"
        return _parse_godot_json(proc.stdout)

    # 1. potion_bottles
    rep_pb, _ = run_build(
        REPO_ROOT / "examples" / "potion_bottles.py",
        seed=0,
        out_dir=tmp_path / "pb",
        render="none",
        quality="draft",
    )
    assert rep_pb["ok"] is True
    assert rep_pb["warnings"] == []
    gd_pb = _inspect(Path(rep_pb["files"]["glb"]))
    assert gd_pb["triangles"] == rep_pb["triangles"]
    assert {
        "KHR_materials_transmission",
        "KHR_materials_ior",
        "KHR_materials_volume",
    } <= set(gd_pb["gltf_extensions_used"])
    for trans_mesh in (
        "ruby_bottle",
        "ruby_liquid",
        "emerald_flask",
        "emerald_liquid",
        "amber_vial",
        "amber_liquid",
    ):
        assert trans_mesh in gd_pb["blend_meshes"], f"{trans_mesh} not BLEND in Godot"
        assert trans_mesh in gd_pb["double_sided_meshes"], f"{trans_mesh} not doubleSided in Godot"

    # 2. display_case
    rep_dc, _ = run_build(
        REPO_ROOT / "examples" / "display_case.py",
        seed=0,
        out_dir=tmp_path / "dc",
        render="none",
        quality="draft",
    )
    assert rep_dc["ok"] is True
    assert rep_dc["warnings"] == []
    gd_dc = _inspect(Path(rep_dc["files"]["glb"]))
    assert gd_dc["triangles"] == rep_dc["triangles"]
    assert {
        "KHR_materials_clearcoat",
        "KHR_materials_transmission",
        "KHR_materials_ior",
        "KHR_materials_volume",
    } <= set(gd_dc["gltf_extensions_used"])
    for pane in ("glass_front", "glass_left", "glass_right", "glass_top"):
        assert pane in gd_dc["blend_meshes"], f"{pane} not BLEND in Godot"
        assert pane in gd_dc["double_sided_meshes"], f"{pane} not doubleSided in Godot"
    assert "brass_grille_panel" in gd_dc["mask_meshes"], "brass_grille_panel not MASK in Godot"
    assert "brass_grille_panel" in gd_dc["double_sided_meshes"], "brass_grille_panel not doubleSided in Godot"


def test_slice11_with_slice7b_cover_rig_and_lineup_views(tmp_path: Path) -> None:
    """Verify Slice 11 optical materials work cleanly with Slice 7b soft/shell cover, rig reports/bones overlay, and lineup views."""
    # 1. Soft cover + cover shell over lacquered wood and glass in realistic style
    s_cov = tmp_path / "snow_display.py"
    s_cov.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    lacq = mw.material('oak', tint='#6a2c1f', coating='lacquer', wear=0.05)\n"
        "    glass = mw.material('glass')\n"
        "    brass_g = mw.material('brass', cutout='grille')\n"
        "    base = mw.box(0.40, 0.04, 0.28, material=lacq, name='base').place('bottom', at=mw.ORIGIN)\n"
        "    base = base.cover('#dce4ec', facing='up', soft=0.35, sheltered=True, seed=seed)\n"
        "    backing = mw.box(0.32, 0.24, 0.006, material=brass_g, name='grille').place('bottom', at=base.at('top').move(back=0.08))\n"
        "    pane = mw.box(0.32, 0.24, 0.006, material=glass, name='pane').place('bottom', at=base.at('top').move(front=0.04))\n"
        "    pane = pane.cover('#dce4ec', facing='up', amount=0.85, shell=0.012, seed=seed)\n"
        "    return mw.asset('snow_display', base, backing, pane, style='realistic')\n",
        encoding="utf-8",
    )
    rep_cov, _ = run_build(s_cov, seed=0, out_dir=tmp_path / "cov_out", render="view", quality="draft")
    assert rep_cov["ok"] is True
    assert rep_cov["errors"] == []
    assert len(rep_cov["cover_shells"]) >= 1

    # 2. Rigged asset with transparent glass dome + brass grille cut-out: rig report + bones overlay + [T]/[M] on parts tile
    s_rig = tmp_path / "rigged_belljar.py"
    s_rig.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    body = mw.box(0.24, 0.20, 0.24, material=mw.material('oak', coating='lacquer'), name='plinth').place('bottom', at=mw.ORIGIN)\n"
        "    vent = mw.box(0.18, 0.14, 0.005, material=mw.material('brass', cutout='slots'), name='vent').place('back', at=body.at('front'))\n"
        "    inner = mw.cylinder(0.06, 0.14, material=mw.material('brass'), name='core').place('bottom', at=body.at('top'))\n"
        "    dome = mw.lathe([(0.09, 0.0), (0.09, 0.16), (0.04, 0.20)], sides=20, wall=0.005, material=mw.material('glass'), name='dome').place('bottom', at=body.at('top'))\n"
        "    root_b = mw.bone('root', (0.0, 0.0, 0.0), (0.0, 0.20, 0.0))\n"
        "    top_b = mw.bone('top', root_b.tail, (0.0, 0.40, 0.0), parent=root_b)\n"
        "    skel = mw.skeleton('belljar_rig', root_b, top_b, root=root_b)\n"
        "    return mw.asset('rigged_belljar', skel, body.on(root_b), vent.on(root_b), inner.on(top_b), dome.on(top_b), style='realistic')\n",
        encoding="utf-8",
    )
    rep_rig, _ = run_build(s_rig, seed=0, out_dir=tmp_path / "rig_out", render="parts", quality="draft")
    assert rep_rig["ok"] is True
    assert rep_rig["errors"] == []
    assert "rig" in rep_rig and len(rep_rig["rig"]["parts"]) == len(rep_rig["parts"])
    assert any(p.endswith(".png") and Path(p).is_file() for p in rep_rig["files"].values())

    # 3. Multi-seed PBR lineup view (`front_left` and `top`) on optical example
    lu_pngs: dict[str, bytes] = {}
    for lv in ("front_left", "top"):
        proc = _run_cli(
            "build",
            str(REPO_ROOT / "examples" / "potion_bottles.py"),
            "--seeds",
            "0,1",
            "--lineup-view",
            lv,
            "--quality",
            "draft",
            "--out",
            str(tmp_path / f"lu_{lv}"),
        )
        assert proc.returncode == 0, proc.stderr
        rep_lu = json.loads(proc.stdout)
        assert rep_lu["ok"] is True
        lu_path = Path(rep_lu["files"]["lineup"])
        assert lu_path.is_file()
        lu_pngs[lv] = lu_path.read_bytes()
    assert lu_pngs["front_left"] != lu_pngs["top"]
