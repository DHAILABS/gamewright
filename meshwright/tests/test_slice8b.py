"""Slice 8b tests: blacking coating, near deposits, mortarless brick, cold-test speed/size, and Godot."""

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
COLD_STOVES_DIR = REPO_ROOT / "tests" / "targets" / "08-stove" / "cold"
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _read_glb_json(glb_path: Path) -> dict:
    data = glb_path.read_bytes()
    assert data[:4] == b"glTF"
    jlen = struct.unpack_from("<I", data, 12)[0]
    return json.loads(data[20 : 20 + jlen])


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


def test_blacking_coating_and_dark_metal_tint_promotion(tmp_path: Path) -> None:
    lines = mw.materials()
    assert len(lines) >= 23  # 16 bases + 7 coatings
    joined = "\n".join(lines)
    assert "blacking" in joined

    mat = mw.material("cast_iron", coating="blacking", wear=0.55, grime=0.15)
    assert mat.base == "cast_iron"
    assert mat.coating == "blacking"
    assert mat.mortar is True
    assert mat.deposits == []

    # Explicit blacking + auto-promoted dark metal tint (#3a3734) -> zero warnings, info note emitted
    s_ok = tmp_path / "blacked_iron.py"
    s_ok.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    m_coat = mw.material('cast_iron', coating='blacking', wear=0.55)",
                "    m_auto = mw.material('cast_iron', tint='#3a3734', wear=0.45)",
                "    a = mw.box(0.30, 0.30, 0.30, material=m_coat, name='coated_iron').place('bottom', at=mw.ORIGIN)",
                "    b = mw.box(0.30, 0.30, 0.30, material=m_auto, name='tinted_iron').place('bottom_left', at=a.at('bottom_right'))",
                "    return mw.asset('blacked_iron', a, b, style='realistic')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep_ok, _ = run_build(s_ok, seed=0, out_dir=tmp_path / "ok_out", render="none", quality="draft")
    assert rep_ok["ok"] is True
    assert rep_ok["warnings"] == []
    notes = rep_ok.get("notes", [])
    assert any(n["code"] == "metal_tint_blacking" and n.get("part") == "tinted_iron" for n in notes)

    # Very dark (#060606) tint or conflicting film coating still warns and names the fix
    s_warn = tmp_path / "dark_warn.py"
    s_warn.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    m_black = mw.material('steel', tint='#060606')",
                "    m_conflict = mw.material('cast_iron', tint='#3a3734', coating='paint', coating_tint='#8a3028')",
                "    p1 = mw.box(0.25, 0.25, 0.25, material=m_black, name='near_black').place('bottom', at=mw.ORIGIN)",
                "    p2 = mw.box(0.25, 0.25, 0.25, material=m_conflict, name='painted_dark').place('bottom_left', at=p1.at('bottom_right'))",
                "    return mw.asset('dark_warn', p1, p2, style='realistic')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep_warn, _ = run_build(s_warn, seed=0, out_dir=tmp_path / "warn_out", render="none", quality="draft")
    mt_warns = [w for w in rep_warn["warnings"] if w["code"] == "metal_tint"]
    assert {w["part"] for w in mt_warns} == {"near_black", "painted_dark"}
    for w in mt_warns:
        assert "blacking" in w["message"]


def test_near_deposits_realistic_and_flat_and_validation(tmp_path: Path) -> None:
    target = mw.box(0.10, 0.10, 0.04, color="#333333", name="boss")
    sock = mw.socket("pipe_mouth", at=mw.ORIGIN)

    d_part = mw.near(target, "soot", radius=0.14, amount=0.9, above=0.18)
    d_sock = mw.near(sock, "verdigris", radius=0.08, amount=0.7)
    assert d_part.coating == "soot"
    assert d_part.radius == pytest.approx(0.14)
    assert d_part.amount == pytest.approx(0.9)
    assert d_part.above == pytest.approx(0.18)
    assert d_sock.coating == "verdigris"

    mat = mw.material("plaster", deposits=[d_part, d_sock])
    assert len(mat.deposits) == 2

    with pytest.raises(ValueError):
        mw.near(target, "chrome", radius=0.1)
    with pytest.raises(ValueError):
        mw.near(target, "soot", radius=0.0)
    with pytest.raises(ValueError):
        mw.near(target, "soot", radius=0.1, amount=1.5)
    with pytest.raises(ValueError):
        mw.near(target, "soot", radius=0.1, above=-0.05)
    with pytest.raises(TypeError):
        mw.near("not_a_target", "soot", radius=0.1)  # type: ignore[arg-type]

    def _write_deposit_script(path: Path, with_deposits: bool, style: str) -> None:
        dep_expr = (
            "[mw.near(boss, 'soot', radius=0.14, amount=0.95, above=0.20), "
            "mw.near(tap, 'verdigris', radius=0.10, amount=0.80)]"
            if with_deposits
            else "None"
        )
        path.write_text(
            "\n".join(
                [
                    "import meshwright as mw",
                    "def build(seed=0):",
                    "    wall = mw.box(0.90, 0.70, 0.10, color='#d6cebe', name='wall').place('bottom', at=mw.ORIGIN)",
                    "    boss = mw.box(0.14, 0.12, 0.05, material=mw.material('cast_iron', coating='blacking'), name='boss').place('back', at=wall.at('front').move(left=0.18, down=0.08))",
                    "    tap = mw.socket('tap', at=wall.at('front').move(right=0.22, down=0.04))",
                    f"    wall_mat = mw.material('plaster', tint='#d6cebe', deposits={dep_expr})",
                    "    wall = wall.material(wall_mat)",
                    f"    return mw.asset('deposit_test', wall, boss, tap, style='{style}')",
                ]
            )
            + "\n",
            encoding="utf-8",
        )

    # Realistic style: with vs without deposits differ visually and build clean
    s_real_on = tmp_path / "real_on.py"
    s_real_off = tmp_path / "real_off.py"
    _write_deposit_script(s_real_on, True, "realistic")
    _write_deposit_script(s_real_off, False, "realistic")

    rep_on, _ = run_build(s_real_on, seed=0, out_dir=tmp_path / "r_on", render="front", quality="draft")
    rep_off, _ = run_build(s_real_off, seed=0, out_dir=tmp_path / "r_off", render="front", quality="draft")
    assert rep_on["ok"] is True and rep_on["warnings"] == []
    assert rep_off["ok"] is True and rep_off["warnings"] == []
    assert Path(rep_on["files"]["png"]).read_bytes() != Path(rep_off["files"]["png"]).read_bytes()

    # Flat style: deposits tint vertex colours (COLOR_0) and alter render output
    s_flat_on = tmp_path / "flat_on.py"
    s_flat_off = tmp_path / "flat_off.py"
    _write_deposit_script(s_flat_on, True, "flat")
    _write_deposit_script(s_flat_off, False, "flat")

    rep_fon, _ = run_build(s_flat_on, seed=0, out_dir=tmp_path / "f_on", render="front")
    rep_foff, _ = run_build(s_flat_off, seed=0, out_dir=tmp_path / "f_off", render="front")
    assert rep_fon["ok"] is True and rep_fon["warnings"] == []
    assert rep_foff["ok"] is True and rep_foff["warnings"] == []
    assert Path(rep_fon["files"]["png"]).read_bytes() != Path(rep_foff["files"]["png"]).read_bytes()

    glb_fon = _read_glb_json(Path(rep_fon["files"]["glb"]))
    has_color0 = any(
        "COLOR_0" in prim["attributes"]
        for mesh in glb_fon["meshes"]
        for prim in mesh["primitives"]
    )
    assert has_color0, "flat style deposit must emit COLOR_0 vertex colors"


def test_brick_mortar_false_and_pale_modelled_mortar(tmp_path: Path) -> None:
    m_single = mw.material("brick", mortar=False, grime=0.05)
    m_wall = mw.material("brick", mortar=True, grime=0.05)
    assert m_single.mortar is False
    assert m_wall.mortar is True

    def _write_brick_script(path: Path, mortar: bool) -> None:
        path.write_text(
            "\n".join(
                [
                    "import meshwright as mw",
                    "def build(seed=0):",
                    f"    b_mat = mw.material('brick', mortar={mortar!r}, wear=0.1, grime=0.05)",
                    "    m_mat = mw.material('plaster', tint='#d6cec0', grime=0.05)",
                    "    bed = mw.box(0.50, 0.04, 0.26, material=m_mat, name='mortar_bed').place('bottom', at=mw.ORIGIN)",
                    "    b1 = mw.box(0.21, 0.07, 0.11, material=b_mat, name='brick_1').place('bottom_left', at=bed.at('top_left').move(right=0.02))",
                    "    b2 = mw.box(0.21, 0.07, 0.11, material=b_mat, name='brick_2').place('bottom_left', at=b1.at('bottom_right').move(right=0.014))",
                    "    return mw.asset('brick_check', bed, b1, b2, style='realistic')",
                ]
            )
            + "\n",
            encoding="utf-8",
        )

    s_false = tmp_path / "brick_single.py"
    s_true = tmp_path / "brick_wall.py"
    _write_brick_script(s_false, False)
    _write_brick_script(s_true, True)

    rep_f, _ = run_build(s_false, seed=0, out_dir=tmp_path / "bf", render="front", quality="draft")
    rep_t, _ = run_build(s_true, seed=0, out_dir=tmp_path / "bt", render="front", quality="draft")
    assert rep_f["ok"] is True and rep_f["warnings"] == []
    assert rep_t["ok"] is True and rep_t["warnings"] == []
    assert Path(rep_f["files"]["png"]).read_bytes() != Path(rep_t["files"]["png"]).read_bytes()


@pytest.mark.parametrize("builder", ["neon", "opus", "sonnet", "haiku"])
def test_cold_test_stoves_bake_fast_under_3mb_and_report_stages(
    tmp_path: Path, builder: str
) -> None:
    """Copy each Slice 8 cold-test stove into tmp_path and verify speed, size, and stage timings.

    Target on a fast workstation is < 2000 ms (observed 870-1250 ms in NOTES.md);
    we assert a generous 6000 ms ceiling here so contended or slower CI machines stay green.
    """
    src_dir = COLD_STOVES_DIR / builder
    work_dir = tmp_path / builder
    work_dir.mkdir(parents=True, exist_ok=True)
    script_dst = work_dir / "stove.py"
    shutil.copy2(src_dir / "stove.py", script_dst)
    palette_src = src_dir / "palette.json"
    if not palette_src.is_file():
        palette_src = COLD_STOVES_DIR / "palette.json"
    if palette_src.is_file():
        shutil.copy2(palette_src, work_dir / "palette.json")

    out_dir = tmp_path / f"out_{builder}"
    rep, _ = run_build(
        script_dst,
        seed=0,
        out_dir=out_dir,
        render="none",
        style="realistic",
        quality="standard",
    )
    assert rep["ok"] is True, f"{builder} errors: {rep['errors']}"
    assert rep["style"] == "realistic"

    glb_size = Path(rep["files"]["glb"]).stat().st_size
    assert glb_size < 3 * 1024 * 1024, f"{builder} GLB too large: {glb_size} bytes"

    atlas = rep["atlas"]
    assert atlas["base_color_bytes"] > 0
    assert atlas["orm_bytes"] > 0
    assert atlas["normal_bytes"] > 0
    assert atlas["total_bytes"] == (
        atlas["base_color_bytes"] + atlas["orm_bytes"] + atlas["normal_bytes"]
    )
    assert rep["texture_bytes"] == atlas["total_bytes"]

    stages = rep["timings_ms"]["bake_stages"]
    assert isinstance(stages, dict) and len(stages) >= 1
    if "cache_hit" not in stages:
        for key in ("atlas", "bvh", "edges", "raster", "masks", "compose", "dilate", "encode"):
            assert key in stages, f"{builder} missing bake stage {key}"

    bake_ms = rep["timings_ms"]["bake"]
    assert bake_ms < 6000.0, f"{builder} bake took {bake_ms:.1f} ms (limit 6000 ms; target <2000 ms)"


def test_flat_style_unchanged_without_deposits(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "bookshelf.py"
    out_a = tmp_path / "flat_a"
    out_b = tmp_path / "flat_b"
    rep_a, _ = run_build(script, seed=0, out_dir=out_a, render="front")
    rep_b, _ = run_build(script, seed=0, out_dir=out_b, render="front")
    assert rep_a["ok"] is True and rep_a["warnings"] == []
    assert "atlas" not in rep_a
    assert "bake_stages" not in rep_a["timings_ms"]
    assert Path(rep_a["files"]["glb"]).read_bytes() == Path(rep_b["files"]["glb"]).read_bytes()
    assert Path(rep_a["files"]["png"]).read_bytes() == Path(rep_b["files"]["png"]).read_bytes()

    glb_json = _read_glb_json(Path(rep_a["files"]["glb"]))
    for mesh in glb_json["meshes"]:
        for prim in mesh["primitives"]:
            assert "COLOR_0" not in prim["attributes"]


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_slice8b_realistic_glb(tmp_path: Path) -> None:
    script = tmp_path / "hearth_mini.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    mortar = mw.box(0.56, 0.04, 0.44, material=mw.material('plaster', tint='#d8d0c2', grime=0.05), name='mortar').place('bottom', at=mw.ORIGIN)",
                "    brick_l = mw.box(0.24, 0.06, 0.36, material=mw.material('brick', mortar=False, wear=0.15), name='brick_l').place('bottom_left', at=mortar.at('top_left').move(right=0.02))",
                "    brick_r = mw.box(0.24, 0.06, 0.36, material=mw.material('brick', mortar=False, wear=0.15), name='brick_r').place('bottom_left', at=brick_l.at('bottom_right').move(right=0.015))",
                "    door = mw.box(0.16, 0.16, 0.03, material=mw.material('cast_iron', tint='#3a3734', wear=0.5), name='door').place('bottom', at=brick_l.at('top_right').move(up=0.06, front=0.14))",
                "    body_mat = mw.material('cast_iron', coating='blacking', wear=0.45, deposits=[mw.near(door, 'soot', radius=0.12, amount=0.85, above=0.14)])",
                "    body = mw.box(0.38, 0.40, 0.28, material=body_mat, name='body').place('bottom', at=brick_l.at('top_right'))",
                "    plaque = mw.box(0.12, 0.05, 0.01, material=mw.material('brass', wear=0.2), name='plaque').place('back', at=body.at('top_front').move(down=0.06))",
                "    return mw.asset('hearth_mini', mortar, brick_l, brick_r, body, door, plaque, style='realistic')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    out_dir = tmp_path / "hearth_out"
    rep, _ = run_build(script, seed=0, out_dir=out_dir, render="none", style="realistic", quality="standard")
    assert rep["ok"] is True
    assert rep["warnings"] == []
    assert any(n["code"] == "metal_tint_blacking" for n in rep.get("notes", []))

    glb_path = Path(rep["files"]["glb"])
    assert glb_path.stat().st_size < 3 * 1024 * 1024

    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"Godot failed:\n{proc.stdout}\n{proc.stderr}"
    gd = _parse_godot_json(proc.stdout)
    assert gd["triangles"] == rep["triangles"]
    all_meshes = set(gd["meshes"])
    assert len(all_meshes) == len(rep["parts"])
    assert set(gd["uv_meshes"]) == all_meshes
    assert set(gd["tangent_meshes"]) == all_meshes
    assert set(gd["textured_meshes"]) == all_meshes
    assert set(gd["orm_meshes"]) == all_meshes
    assert set(gd["normal_meshes"]) == all_meshes


def test_merge_slice8b_slice11_glass_lacquer_deposits_cover_and_lineup(tmp_path: Path) -> None:
    """Verify Slice 8b (blacking, near deposits, brick mortar=False) integrates with Slice 11
    (glass, lacquer, cutout) and Slice 7b (soft cover, cover shell, rig report, lineup views)."""
    assert len(mw.materials()) >= 27  # 19 bases + 8 coatings (blacking + lacquer)

    script = tmp_path / "lantern_hearth.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    rng = mw.Random(seed)",
                "    plinth = mw.box(0.46, 0.06, 0.46, material=mw.material('brick', mortar=False, wear=0.12), name='brick_base').place('bottom', at=mw.ORIGIN)",
                "    burner = mw.cylinder(0.055, 0.08, sides=16, material=mw.material('brass', wear=0.2), name='burner').place('bottom', at=plinth.at('top'))",
                "    body_mat = mw.material('cast_iron', coating='blacking', wear=0.45, deposits=[mw.near(burner, 'soot', radius=0.14, amount=0.85, above=0.18)])",
                "    back = mw.box(0.32, 0.34, 0.04, material=body_mat, name='iron_back').place('bottom', at=plinth.at('top').move(back=0.12))",
                "    # Glass window right in front of burner: no deposits -> stays clean",
                "    glass_pane = mw.box(0.22, 0.24, 0.012, material=mw.material('glass', clarity=0.92), name='glass_pane').place('bottom', at=plinth.at('top').move(up=0.04, front=0.11))",
                "    # Lacquered wood cap with soft snow cover shell + cutout brass vent grille",
                "    cap = mw.box(0.36, 0.05, 0.32, material=mw.material('oak', coating='lacquer', wear=0.25, deposits=[mw.near(burner, 'soot', radius=0.18, amount=0.6, above=0.30)]), name='lacq_cap').place('bottom', at=back.at('top').move(front=0.12)).cover('#e6ecf0', facing='up', within=40, amount=0.6, soft=0.35, shell=0.012, seed=seed)",
                "    vent = mw.box(0.18, 0.08, 0.01, material=mw.material('brass', cutout='grille'), name='vent_grille').place('bottom', at=back.at('top').move(back=0.02))",
                "    # Small rigged pennant pole so rig report + bones overlay exercise together with [T]/[M] parts",
                "    pole_h = 0.22 + rng.uniform(-0.02, 0.02)",
                "    root_b = mw.bone('root', head=plinth.at('top_left').move(right=0.05), tail=plinth.at('top_left').move(right=0.05, up=pole_h))",
                "    skel = mw.skeleton('flag_rig', root_b)",
                "    pole = mw.cylinder(0.012, pole_h, sides=10, material=mw.material('cast_iron', tint='#3a3734', coating='lacquer'), name='flag_pole').place('bottom', at=plinth.at('top_left').move(right=0.05)).on(root_b)",
                "    return mw.asset('lantern_hearth', plinth, burner, back, glass_pane, cap, vent, pole, skel, style='realistic')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    out_sheet = tmp_path / "sheet_out"
    rep, _ = run_build(script, seed=0, out_dir=out_sheet, render="sheet", style="realistic", quality="draft")
    assert rep["ok"] is True, f"errors: {rep['errors']}"
    assert rep["style"] == "realistic"
    assert "rig" in rep and len(rep["rig"]["parts"]) == len(rep["parts"])
    assert len(rep.get("cover_shells", [])) >= 1
    assert any(n["code"] == "metal_tint_blacking" for n in rep.get("notes", []))
    assert "bake_stages" in rep["timings_ms"]
    assert Path(rep["files"]["sheet"]).is_file()

    glb_json = _read_glb_json(Path(rep["files"]["glb"]))
    exts = set(glb_json.get("extensionsUsed", []))
    assert "KHR_materials_transmission" in exts
    assert "KHR_materials_clearcoat" in exts

    # Multi-seed lineup view ('front left') works with Slice 8b + Slice 11 + Slice 7b combined
    p_lu = subprocess.run(
        [
            sys.executable,
            "-m",
            "meshwright.cli",
            "build",
            str(script),
            "--seeds",
            "0,1",
            "--lineup-view",
            "front left",
            "--quality",
            "draft",
            "--out",
            str(tmp_path / "lineup_out"),
        ],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert p_lu.returncode == 0, p_lu.stderr
    rep_lu = json.loads(p_lu.stdout)
    assert rep_lu["ok"] is True
    assert Path(rep_lu["files"]["lineup"]).is_file()

    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(rep["files"]["glb"])],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed:\n{proc.stdout}\n{proc.stderr}"
        gd = _parse_godot_json(proc.stdout)
        assert gd["triangles"] == rep["triangles"]
        assert "glass_pane" in gd["blend_meshes"]
        assert "vent_grille" in gd["mask_meshes"]
        assert {
            "KHR_materials_clearcoat",
            "KHR_materials_transmission",
            "KHR_materials_ior",
            "KHR_materials_volume",
        } <= set(gd["gltf_extensions_used"])
