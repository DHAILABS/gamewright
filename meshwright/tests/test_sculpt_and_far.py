"""End-to-end Python, CLI, checks, and headless Godot tests for Slice 12."""

from __future__ import annotations

import json
import shutil
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


def test_python_shaping_api_validation_and_determinism(tmp_path: Path) -> None:
    box = mw.box(0.8, 0.6, 0.5, color="#8a857c", name="slab").place("bottom", at=mw.ORIGIN)

    # Displace kinds
    for kind in ("smooth", "ridged", "cellular", "layered"):
        d1 = box.displace(0.03, scale=0.25, kind=kind, seed=5)
        d2 = box.displace(0.03, scale=0.25, kind=kind, seed=5)
        assert d1.bounds == d2.bounds
    with pytest.raises(ValueError, match="kind"):
        box.displace(0.03, kind="unknown")

    # Facet
    f1 = box.facet(5, depth=0.14, seed=7)
    f2 = box.facet(5, depth=0.14, seed=7)
    assert f1.bounds == f2.bounds
    with pytest.raises(ValueError, match="depth"):
        box.facet(4, depth=0.6)

    # Split
    g = box.split(4, seed=11, gap=0.005, name="slab_pieces")
    assert len(g.parts) == 4
    assert g.part("slab_pieces_1").name == "slab_pieces_1"
    reduced_grp = g.without("slab_pieces_4")
    assert len(reduced_grp.parts) == 3

    # Detail tags
    tagged = box.detail("fine")
    assert tagged.name == "slab"
    with pytest.raises(ValueError, match="detail"):
        box.detail("ultra")

    # Reduce validation
    with pytest.raises(ValueError, match="triangles"):
        box.reduce(2)

    # Asset far validation
    with pytest.raises(ValueError, match="far"):
        mw.asset("bad_far", box, far="manual")
    with pytest.raises(ValueError, match="far_budget"):
        mw.asset("bad_fb", box, far="auto", far_budget=2)

    # Existing flat asset remains byte-identical across repeated runs
    out_a = tmp_path / "flat_a"
    out_b = tmp_path / "flat_b"
    rep_a, _ = run_build(REPO_ROOT / "examples" / "bookshelf.py", seed=0, out_dir=out_a, render="none")
    rep_b, _ = run_build(REPO_ROOT / "examples" / "bookshelf.py", seed=0, out_dir=out_b, render="none")
    assert rep_a["ok"] is True and rep_a["warnings"] == []
    assert Path(rep_a["files"]["glb"]).read_bytes() == Path(rep_b["files"]["glb"]).read_bytes()


def test_kit_course_split_and_facet_one_block_end_to_end(tmp_path: Path) -> None:
    script = tmp_path / "worn_wall.py"
    script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"stone": "#8a857c", "cap": "#9a958b"})
    wall = mw.blocks(
        (-1.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        1.20,
        courses=[mw.course(0.40, stand_out=0.02), 0.40, 0.40],
        depth=0.30,
        color=pal.stone,
        block_length=(0.55, 0.72),
        chip=0.010,
        texture="rough_stone",
        seed=7,
        name="wall",
    )
    c2_cracked = wall.part("wall_c2").split(2, gap=0.006, seed=13, block=1, name="wall_c2")
    c3_chipped = wall.part("wall_c3").facet(2, depth=0.14, seed=21, block=1)
    worn = wall.replace("wall_c2", c2_cracked).replace("wall_c3", c3_chipped)
    return mw.asset("worn_wall", worn, tile=2.0, palette=pal, budget=4000)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True
    assert rep["warnings"] == [], f"Unexpected warnings on tiled worn wall: {rep['warnings']}"


def test_new_checks_via_python_scripts(tmp_path: Path) -> None:
    # 1. sunk_too_deep fires (> 1/3 height below y=0), while slight sinking (15%) is clean.
    s_ok = tmp_path / "sunk_ok.py"
    s_ok.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    p = mw.box(0.8, 1.0, 0.8, color="#8a857c", name="pillar").place("bottom", at=(0.0, -0.15, 0.0))
    return mw.asset("sunk_ok", p)
""",
        encoding="utf-8",
    )
    rep_ok, _ = run_build(s_ok, seed=0, out_dir=tmp_path / "ok", render="none")
    assert rep_ok["warnings"] == []

    s_bad = tmp_path / "sunk_bad.py"
    s_bad.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    p = mw.box(0.8, 1.0, 0.8, color="#8a857c", name="deep_pillar").place("bottom", at=(0.0, -0.45, 0.0))
    return mw.asset("sunk_bad", p)
""",
        encoding="utf-8",
    )
    rep_bad, _ = run_build(s_bad, seed=0, out_dir=tmp_path / "bad", render="none")
    sd = [w for w in rep_bad["warnings"] if w["code"] == "sunk_too_deep"]
    assert len(sd) == 1 and sd[0]["part"] == "deep_pillar"

    # 2. split_tiny fires when fragments are < 2% of original volume.
    s_tiny = tmp_path / "tiny.py"
    s_tiny.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    g = mw.box(1.0, 0.4, 1.0, color="#8a857c", name="slab").place("bottom", at=mw.ORIGIN).split(60, seed=3)
    return mw.asset("tiny", g)
""",
        encoding="utf-8",
    )
    rep_tiny, _ = run_build(s_tiny, seed=0, out_dir=tmp_path / "tiny", render="none")
    assert any(w["code"] == "split_tiny" for w in rep_tiny["warnings"])

    # 3. bake_miss fires when bake_from high shape misses low shape.
    s_miss = tmp_path / "miss.py"
    s_miss.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    mat = mw.material("granite", seed=0)
    low = mw.box(0.6, 0.6, 0.6, material=mat, name="low_block").place("bottom", at=mw.ORIGIN)
    hi = mw.box(0.6, 0.6, 0.6, material=mat, name="hi_block").place("bottom", at=(2.5, 0.0, 0.0))
    return mw.asset("miss_test", low.bake_from(hi), style="realistic")
""",
        encoding="utf-8",
    )
    rep_miss, _ = run_build(s_miss, seed=0, out_dir=tmp_path / "miss", render="none", quality="draft")
    bm = [w for w in rep_miss["warnings"] if w["code"] == "bake_miss"]
    assert len(bm) == 1 and bm[0]["part"] == "low_block"


@pytest.mark.parametrize("example_name", ["broken_column.py", "ice_floe.py"])
def test_examples_build_clean_deterministic_and_godot_loads_near_and_far(
    tmp_path: Path, example_name: str
) -> None:
    stem = example_name.removesuffix(".py")
    out1 = tmp_path / f"{stem}_1"
    out2 = tmp_path / f"{stem}_2"

    rep1, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=out1, render="sheet")
    assert rep1["ok"] is True, f"Build failed: {rep1.get('errors')}"
    assert rep1["warnings"] == [], f"Unexpected warnings on {example_name}: {rep1['warnings']}"
    assert "far" in rep1 and rep1["far"]["triangles"] <= rep1["far"]["budget"]
    assert rep1["far"]["outline_iou"] >= 0.80

    near_glb = Path(rep1["files"]["glb"])
    far_glb = Path(rep1["files"]["far_glb"])
    assert near_glb.is_file()
    assert far_glb.is_file()

    # Deterministic rebuild check
    rep2, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=out2, render="none")
    assert near_glb.read_bytes() == Path(rep2["files"]["glb"]).read_bytes()
    assert far_glb.read_bytes() == Path(rep2["files"]["far_glb"]).read_bytes()

    if GODOT_BIN is None:
        pytest.skip("godot not found on PATH")

    # Headless Godot loads BOTH near and far GLBs cleanly
    for label, glb_path, expected_tris in (
        ("near", near_glb, rep1["triangles"]),
        ("far", far_glb, rep1["far"]["triangles"]),
    ):
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed on {stem} ({label}):\n{proc.stdout}\n{proc.stderr}"
        gdata = _parse_godot_json(proc.stdout)
        assert gdata["triangles"] == expected_tris
        if example_name == "broken_column.py":
            all_meshes = set(gdata["meshes"])
            assert set(gdata["uv_meshes"]) == all_meshes
            assert set(gdata["tangent_meshes"]) == all_meshes
            assert set(gdata["textured_meshes"]) == all_meshes
            assert set(gdata["orm_meshes"]) == all_meshes
            assert set(gdata["normal_meshes"]) == all_meshes


def test_python_subdivide_and_displace_detail(tmp_path: Path) -> None:
    script = tmp_path / "refined_slab.py"
    script.write_text(
        """
import meshwright as mw

def build():
    pal = mw.palette({"stone": "#62666b"})
    slab = mw.box(0.8, 0.5, 0.7, color=pal.stone, name="slab")
    sub = slab.subdivide(0.22)
    high = sub.displace(0.02, scale=0.25, kind="ridged", detail=0.12, seed=7).smooth(55)
    low = (
        high.reduce(240)
        .smooth(55)
        .bake_from(high)
        .material(mw.material("granite", wear=0.2, grime=0.2))
        .place("bottom", at=mw.Point(0, 0, 0))
    )
    return mw.asset("refined_slab", low, budget=400, palette=pal, style="realistic", far="auto", far_budget=60)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True, f"Build failed: {rep.get('errors')}"
    assert rep["warnings"] == [], f"Unexpected warnings: {rep['warnings']}"
    assert rep["triangles"] <= 240
    assert rep["far"]["triangles"] <= 60
    assert rep["far"]["outline_iou"] >= 0.80


def test_slice12_with_slice7b_cover_rig_lineup_and_slice11_optics(tmp_path: Path) -> None:
    """Slice 12 sculpted/baked stone works alongside Slice 7b soft cover, cover shells,
    rig report + bones overlay, lineup views, and Slice 11 glass/liquid."""
    script = tmp_path / "shrine_pedestal.py"
    script.write_text(
        """
import meshwright as mw

def build():
    pal = mw.palette({
        "granite": "#62666b",
        "moss": "#5a7244",
        "snow": "#d8dde2",
        "glass_col": "#d0e4ee",
        "ruby": "#b82838",
        "iron": "#5c6066",
    })
    root = mw.bone("root", (0.0, 0.0, 0.0), (0.0, 0.45, 0.0))
    arm = mw.bone("arm", (0.0, 0.45, 0.0), (0.0, 0.85, 0.0), parent=root)
    skel = mw.skeleton("pedestal_rig", [root, arm])

    base_raw = mw.box(0.60, 0.36, 0.60, color=pal.granite, name="pedestal").facet(4, depth=0.12, seed=5)
    high = base_raw.displace(0.018, scale=0.28, kind="ridged", detail=0.14, seed=9).smooth(55)
    pedestal = (
        high.reduce(220)
        .smooth(55)
        .bake_from(high)
        .material(mw.material("granite", wear=0.25, grime=0.20))
        .place("bottom", at=mw.Point(0.0, -0.04, 0.0))
        .cover(pal.moss, facing="up", within=55, amount=0.55, soft=0.35, sheltered=True, seed=11)
        .cover(pal.snow, facing="up", within=42, amount=0.50, soft=0.20, shell=0.020, sheltered=True, seed=13)
    )
    top_y = pedestal.bounds[1].y

    jar = (
        mw.cylinder(0.09, 0.22, sides=24, color=pal.glass_col, name="glass_jar")
        .material(mw.material("glass", clarity=0.92))
        .place("bottom", at=mw.Point(0.0, top_y - 0.005, 0.0))
    )
    liquid = (
        mw.cylinder(0.078, 0.15, sides=24, color=pal.ruby, name="elixir")
        .material(mw.material("liquid", tint=pal.ruby, clarity=0.70))
        .place("bottom", at=mw.Point(0.0, top_y + 0.005, 0.0))
    )
    finial = (
        mw.box(0.06, 0.16, 0.06, color=pal.iron, name="finial")
        .material(mw.material("cast_iron"))
        .detail("fine")
        .place("bottom", at=mw.Point(0.0, top_y + 0.21, 0.0))
        .on(arm)
    )
    return mw.asset(
        "shrine_pedestal",
        [skel, pedestal, jar, liquid, finial],
        budget=2500,
        palette=pal,
        style="realistic",
        far="auto",
        far_budget=150,
    )
""",
        encoding="utf-8",
    )
    out_single = tmp_path / "out_single"
    rep, _ = run_build(
        script,
        seed=0,
        out_dir=out_single,
        render="sheet",
        quality="draft",
    )
    assert rep["ok"] is True, f"Build failed: {rep.get('errors')}"
    assert not any(w["code"] == "bake_miss" for w in rep["warnings"]), rep["warnings"]
    assert not any(w["code"] == "faceted_curve" for w in rep["warnings"]), rep["warnings"]
    assert "rig" in rep and rep["rig"]["skeletons"][0]["name"] == "pedestal_rig"
    assert any(p["part"] == "finial" and p["binding"] == "on_bone" for p in rep["rig"]["parts"])
    assert rep.get("cover_shells"), "Expected cover_shells entry in report"
    assert "far" in rep and rep["far"]["triangles"] <= 150
    assert Path(rep["files"]["sheet"]).is_file()
    assert Path(rep["files"]["far_glb"]).is_file()

    out_lu = tmp_path / "out_lu"
    rep_lu, _ = run_build(
        script,
        seed=0,
        out_dir=out_lu,
        render="view",
        quality="draft",
        seeds=[0, 1],
        lineup_view="front left",
    )
    assert rep_lu["ok"] is True, f"Lineup build failed: {rep_lu.get('errors')}"
    assert Path(rep_lu["files"]["lineup"]).is_file()


def test_slice12_with_slice8b_bake_stages_mortarless_brick_and_near_deposits(tmp_path: Path) -> None:
    """Slice 12 bake_from reports 8b bake_stages (including bake_from_bvh), and split/facet
    kit blocks work cleanly with brick(mortar=False) and mw.near localized deposits."""
    script = tmp_path / "broken_hearth_wall.py"
    script.write_text(
        """
import meshwright as mw

def build():
    pal = mw.palette({"brick": "#9b4c38", "iron": "#5c6066", "stone": "#62666b"})
    flue = (
        mw.cylinder(0.11, 0.30, sides=20, color=pal.iron, name="flue")
        .material(mw.material("cast_iron", coating="blacking", wear=0.35))
        .place("bottom", at=mw.Point(-0.25, 0.35, 0.18))
    )
    soot_near = mw.near(flue, "soot", radius=0.45, amount=0.90, above=0.30)
    brick_mat = mw.material("brick", mortar=False, wear=0.25, deposits=[soot_near])

    wall = mw.blocks(
        (-1.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        height=0.90,
        courses=[mw.course(0.30), mw.course(0.30), mw.course(0.30)],
        depth=0.26,
        color=pal.brick,
        block_length=(0.45, 0.55),
        joint=0.008,
        name="wall",
    ).material(brick_mat)

    c2 = wall.part("wall_c2").split(2, gap=0.006, seed=13, block=1, name="wall_c2")
    c3 = wall.part("wall_c3").facet(2, depth=0.14, seed=21, block=1)
    worn = wall.replace("wall_c2", c2).replace("wall_c3", c3)

    cap_raw = mw.box(0.42, 0.16, 0.34, color=pal.stone, name="cap").facet(4, depth=0.12, seed=5)
    cap_hi = cap_raw.displace(0.014, scale=0.22, kind="ridged", detail=0.10, seed=7).smooth(55)
    cap = (
        cap_hi.reduce(180)
        .smooth(55)
        .bake_from(cap_hi)
        .material(mw.material("granite", wear=0.2, deposits=[soot_near]))
        .place("bottom", at=mw.Point(0.25, 0.90, 0.0))
    )
    return mw.asset(
        "broken_hearth_wall",
        [worn, flue, cap],
        budget=4000,
        palette=pal,
        style="realistic",
        far="auto",
        far_budget=180,
    )
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none", quality="draft")
    assert rep["ok"] is True, f"Build failed: {rep.get('errors')}"
    assert not any(w["code"] == "bake_miss" for w in rep["warnings"]), rep["warnings"]
    stages = rep["timings_ms"].get("bake_stages", {})
    assert "bake_from_bvh" in stages and "masks" in stages and "encode" in stages, stages
    assert "far" in rep and rep["far"]["triangles"] <= 180


def test_slice12_with_slice10_toon_ice_floe_and_broken_column(tmp_path: Path) -> None:
    """Slice 12 sculpted stone and faceted ice slabs work cleanly in Slice 10 toon style:
    outlines follow facets without crawling over noise, split chunks are each outlined,
    fine parts are omitted, and far='auto' builds toon far GLBs and sheet columns."""
    # 1. Ice floe in toon style with full diagnostic sheet + far column
    rep_ice, _ = run_build(
        REPO_ROOT / "examples" / "ice_floe.py",
        seed=0,
        out_dir=tmp_path / "ice_toon",
        render="sheet",
        style="toon",
    )
    assert rep_ice["ok"] is True, f"ice_floe toon failed: {rep_ice.get('errors')}"
    assert rep_ice["errors"] == []
    assert rep_ice["warnings"] == [], f"Unexpected warnings on ice_floe toon: {rep_ice['warnings']}"
    assert rep_ice["style"] == "toon"
    assert rep_ice["toon"]["outline_triangles"] > 0
    assert [o["name"] for o in rep_ice.get("omitted_parts", [])] == ["front_spur"]
    assert Path(rep_ice["files"]["far_glb"]).is_file()
    assert rep_ice["far"]["triangles"] <= 160
    assert rep_ice["far"]["outline_iou"] >= 0.85

    # Verify Godot toon contract on both main and auto-far GLBs when Godot is present.
    godot_bin = shutil.which("godot")
    if godot_bin:
        toon_check = REPO_ROOT / "tools" / "godot_toon_check.gd"
        for glb_key in ("glb", "far_glb"):
            proc = subprocess.run(
                [godot_bin, "--headless", "--script", str(toon_check), "--", rep_ice["files"][glb_key]],
                cwd=REPO_ROOT,
                capture_output=True,
                text=True,
                check=False,
            )
            assert proc.returncode == 0, f"Godot toon check failed for {glb_key}:\n{proc.stdout}\n{proc.stderr}"

    # 2. Broken column in toon style: split drums each outlined, fine stone chips omitted
    rep_col, _ = run_build(
        REPO_ROOT / "examples" / "broken_column.py",
        seed=0,
        out_dir=tmp_path / "col_toon",
        render="view",
        style="toon",
    )
    assert rep_col["ok"] is True, f"broken_column toon failed: {rep_col.get('errors')}"
    assert rep_col["errors"] == []
    assert rep_col["warnings"] == [], f"Unexpected warnings on broken_column toon: {rep_col['warnings']}"
    omitted_col = sorted(o["name"] for o in rep_col.get("omitted_parts", []))
    assert omitted_col == ["stone_chip_1", "stone_chip_2", "stone_chip_3"]
    assert Path(rep_col["files"]["far_glb"]).is_file()
    assert rep_col["far"]["outline_iou"] >= 0.90


def test_slice12_with_slice9_painted_broken_column_and_cover_near(tmp_path: Path) -> None:
    """Slice 12 sculpted/baked stone works cleanly in Slice 9 painted style:
    bake_from feeds painted lighting & crevices, cover and mw.near deposits paint as patches,
    far='auto' builds painted far GLBs & sheet columns, and Godot validates unlit exports."""
    rep_col, _ = run_build(
        REPO_ROOT / "examples" / "broken_column.py",
        seed=0,
        out_dir=tmp_path / "col_painted",
        render="sheet",
        style="painted",
    )
    assert rep_col["ok"] is True, f"broken_column painted failed: {rep_col.get('errors')}"
    assert rep_col["errors"] == []
    assert rep_col["warnings"] == [], f"Unexpected warnings on broken_column painted: {rep_col['warnings']}"
    assert rep_col["style"] == "painted"
    assert "bake_from_bvh" in rep_col["timings_ms"].get("bake_stages", {})
    assert Path(rep_col["files"]["far_glb"]).is_file()
    assert rep_col["far"]["triangles"] <= 180
    assert rep_col["far"]["outline_iou"] >= 0.90

    if GODOT_BIN:
        for glb_key in ("glb", "far_glb"):
            proc = subprocess.run(
                [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", rep_col["files"][glb_key]],
                cwd=REPO_ROOT,
                capture_output=True,
                text=True,
                check=False,
            )
            assert proc.returncode == 0, f"Godot check failed for {glb_key}:\n{proc.stdout}\n{proc.stderr}"
            g_rep = _parse_godot_json(proc.stdout)
            assert len(g_rep["meshes"]) >= 1
            assert set(g_rep["unlit_meshes"]) == set(g_rep["meshes"]), f"Expected unlit painted meshes in {glb_key}: {g_rep}"
            assert g_rep["normal_meshes"] == []
            assert g_rep["orm_meshes"] == []

    # Sculpted bake_from stone + soft moss cover + near soot deposit in painted style
    script = tmp_path / "painted_sculpt_patches.py"
    script.write_text(
        """
import meshwright as mw

def build():
    pal = mw.palette({"granite": "#62666b", "moss": "#5d7d47", "iron": "#4e5258"})
    brazier = (
        mw.cylinder(0.16, 0.30, sides=16, color=pal.iron, name="brazier")
        .material(mw.material("cast_iron", coating="blacking", wear=0.35))
        .place("bottom", at=mw.Point(-0.52, 0.0, 0.40))
    )
    soot = mw.near(brazier, "soot", radius=0.60, amount=0.90, above=0.05)
    stone_mat = mw.material("granite", wear=0.25, grime=0.25, deposits=[soot])
    prof = [(0.0, 0.0), (0.72, 0.02), (0.82, 0.16), (0.76, 0.44), (0.56, 0.74), (0.0, 0.92)]
    mass = mw.lathe(prof, sides=16, color=pal.granite, name="stone_mass")
    high = (
        mass.facet(6, depth=0.14, seed=4)
        .displace(0.06, scale=0.65, kind="smooth", detail=0.16, seed=11)
        .displace(0.022, scale=0.24, kind="ridged", detail=0.10, seed=23)
        .smooth(55)
    )
    low = (
        high.reduce(320)
        .smooth(55)
        .bake_from(high)
        .material(stone_mat)
        .place("bottom", at=mw.Point(0.0, -0.10, 0.0))
        .cover(pal.moss, facing="up", within=48.0, amount=0.55, soft=0.35, grain=0.35, seed=9)
    )
    return mw.asset(
        "painted_sculpt_patches",
        [low, brazier],
        budget=1800,
        palette=pal,
        style="painted",
        far="auto",
        far_budget=120,
    )
""",
        encoding="utf-8",
    )
    rep_p, _ = run_build(script, seed=0, out_dir=tmp_path / "p_out", render="view", quality="draft")
    assert rep_p["ok"] is True, f"painted sculpt patches failed: {rep_p.get('errors')}"
    assert rep_p["errors"] == []
    assert rep_p["warnings"] == [], f"Unexpected warnings: {rep_p['warnings']}"
    assert "bake_from_bvh" in rep_p["timings_ms"].get("bake_stages", {})
    assert rep_p["far"]["outline_iou"] >= 0.90





