"""Slice 7 tests: UVs, procedural textures, grime/streaks, blocks/courses, chip, forms, tiling, CLI & MCP."""

from __future__ import annotations

import base64
import json
import struct
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build
from meshwright.cli import main as cli_main
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent


def _png_size(raw: bytes) -> tuple[int, int]:
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def _parse_glb(raw: bytes) -> tuple[dict, bytes]:
    magic, version, total_len = struct.unpack("<III", raw[:12])
    assert magic == 0x46546C67
    assert version == 2
    assert total_len == len(raw)
    json_len, json_type = struct.unpack("<II", raw[12:20])
    assert json_type == 0x4E4F534A
    gltf = json.loads(raw[20 : 20 + json_len].decode("utf-8"))
    bin_off = 20 + json_len
    bin_len, bin_type = struct.unpack("<II", raw[bin_off : bin_off + 8])
    assert bin_type == 0x004E4942
    bin_chunk = raw[bin_off + 8 : bin_off + 8 + bin_len]
    return gltf, bin_chunk


def test_textures_catalog_validation_grime_streaks_and_palette(tmp_path: Path) -> None:
    kinds = mw.textures()
    assert len(kinds) == 8
    names = [line.split(":", 1)[0].strip() for line in kinds]
    assert names == ["stone", "rough_stone", "plaster", "wood", "metal", "cloth", "leather", "dirt"]

    b = mw.box(1.0, 1.0, 1.0, color="#80786c", name="crate").place("bottom", at=mw.ORIGIN)

    # grime and streaks require a texture first
    with pytest.raises(ValueError, match="no texture"):
        b.grime("#3a4a2a")
    with pytest.raises(ValueError, match="no texture"):
        b.streaks("#2a2824")
    with pytest.raises(ValueError, match="unknown texture kind"):
        b.texture("marble")

    # off_palette checks accent, grime, and streaks colours
    script = tmp_path / "pal_check.py"
    script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"base": "#80786c"})
    p = (
        mw.box(1.0, 1.0, 1.0, color=pal.base, name="crate")
        .place("bottom", at=mw.ORIGIN)
        .texture("stone", accent="#22aa44")
        .grime("#113311", below=0.5)
        .streaks("#111122", amount=0.3)
    )
    return mw.asset("pal_check", p, palette=pal)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True
    off_w = [w for w in rep["warnings"] if w["code"] == "off_palette"]
    assert len(off_w) == 1
    hexes = {e["color"]["hex"] for e in off_w[0]["off_palette"]}
    assert {"#22aa44", "#113311", "#111122"}.issubset(hexes)


def test_gltf_textures_reuse_and_report_metrics(tmp_path: Path) -> None:
    script = tmp_path / "pair.py"
    script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    a = mw.box(0.8, 0.8, 0.8, color="#7d6e5c", name="box_a").place("bottom", at=(-0.4, 0, 0)).texture("plaster", scale=1.0)
    b = mw.box(0.8, 0.8, 0.8, color="#7d6e5c", name="box_b").place("bottom", at=(0.4, 0, 0)).texture("plaster", scale=1.0)
    return mw.asset("pair", a, b)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert rep["ok"] is True
    assert rep["warnings"] == []
    assert len(rep["textures"]) == 1
    assert rep["textures"][0]["kind"] == "plaster"
    assert rep["textures"][0]["width"] == 512
    assert rep["textures"][0]["height"] == 512
    assert rep["texture_bytes"] == rep["textures"][0]["bytes"]
    assert "bake" in rep["timings_ms"]
    assert rep["timings_ms"]["bake"] > 0.0

    gltf, bin_chunk = _parse_glb(Path(rep["files"]["glb"]).read_bytes())
    assert len(gltf["images"]) == 1
    assert len(gltf["textures"]) == 1
    assert gltf["samplers"][0]["wrapS"] == 10497
    assert gltf["samplers"][0]["wrapT"] == 10497
    assert gltf["samplers"][0]["minFilter"] == 9987
    assert gltf["images"][0]["mimeType"] == "image/jpeg"
    bv = gltf["bufferViews"][gltf["images"][0]["bufferView"]]
    off = bv["byteOffset"]
    assert bin_chunk[off : off + 3] == b"\xff\xd8\xff"
    for mesh in gltf["meshes"]:
        for prim in mesh["primitives"]:
            assert "TEXCOORD_0" in prim["attributes"]


def test_blocks_courses_openings_and_chip_on_merged_courses(tmp_path: Path) -> None:
    script = tmp_path / "planter.py"
    script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"clay": "#9c523b", "clay2": "#88432f", "cap": "#585652"})
    op = mw.opening(1.0, width=0.5, height=0.5, sill=0.0, name="drain_bay")
    courses = [
        mw.course(0.30, stand_out=0.04),
        mw.course(0.25),
        mw.course(0.25),
        mw.course(0.20, stand_out=0.02, color=pal.cap),
    ]
    bed = mw.blocks(
        (-1.0, 0.0, 0.0),
        (1.0, 0.0, 0.0),
        1.0,
        courses=courses,
        depth=0.40,
        color=pal.clay,
        shades=[pal.clay, pal.clay2],
        block_length=(0.4, 0.6),
        joint=0.012,
        bond="running",
        openings=[op],
        texture="stone",
        name="bed",
    ).chip(0.016, corners=0.5)
    return mw.asset("planter", bed, palette=pal, tile=2.0)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="sheet")
    assert rep["ok"] is True
    assert rep["warnings"] == []
    part_names = [p["name"] for p in rep["parts"]]
    assert part_names == ["bed_core", "bed_c1", "bed_c2", "bed_c3", "bed_c4"]
    # Course 1 stood out by 0.04 m beyond default depth/2 (0.20 -> 0.24)
    c1 = next(p for p in rep["parts"] if p["name"] == "bed_c1")
    c2 = next(p for p in rep["parts"] if p["name"] == "bed_c2")
    assert c1["bounds_m"]["max"][2] > c2["bounds_m"]["max"][2] + 0.03
    # Sheet includes the tiled column (4 columns -> 2048x1024)
    assert _png_size(Path(rep["files"]["sheet"]).read_bytes()) == (2048, 1024)
    # Full build including textures + sheet stays well under 1 s!
    assert rep["timings_ms"]["total"] < 1000.0


def test_forms_cli_mcp_files_lineup_and_combined_seeds(tmp_path: Path) -> None:
    bc = REPO_ROOT / "examples" / "bookcase_module.py"

    # 1. Default build builds all 3 forms, writes <name>.glb (first form), <name>_<form>.glb, sheet, lineup
    out_all = tmp_path / "all_forms"
    rep, _ = run_build(bc, seed=0, out_dir=out_all, render="sheet")
    assert rep["ok"] is True
    assert rep["warnings"] == []
    assert [f["form"] for f in rep["forms"]] == ["full", "empty", "broken"]
    assert Path(rep["files"]["glb"]).name == "bookcase_module.glb"
    for form in ("full", "empty", "broken"):
        p = Path(rep["files"]["glbs"][form])
        assert p.is_file()
        assert p.name == f"bookcase_module_{form}.glb"
    # <name>.glb matches first form byte-for-byte
    assert Path(rep["files"]["glb"]).read_bytes() == Path(rep["files"]["glbs"]["full"]).read_bytes()
    # Tiled forms lineup has 3 cells of 512px wide + 44px footer -> 1536x556
    assert _png_size(Path(rep["files"]["lineup"]).read_bytes()) == (1536, 556)
    assert _png_size(Path(rep["files"]["sheet"]).read_bytes()) == (2048, 1024)

    # 2. CLI --forms picks a subset
    out_sub = tmp_path / "sub_forms"
    rc = cli_main(["build", str(bc), "--forms", "full,empty", "--out", str(out_sub), "--render", "none"])
    assert rc == 0
    sub_rep = json.loads((out_sub / "report.json").read_text(encoding="utf-8"))
    assert [f["form"] for f in sub_rep["forms"]] == ["full", "empty"]
    assert set(sub_rep["files"]["glbs"].keys()) == {"full", "empty"}

    # 3. Combined --forms and --seeds produces <name>_<form>_s<seed>.glb
    out_combo = tmp_path / "combo"
    rc2 = cli_main(
        [
            "build",
            str(bc),
            "--forms",
            "full,broken",
            "--seeds",
            "0,1",
            "--out",
            str(out_combo),
            "--render",
            "none",
        ]
    )
    assert rc2 == 0
    combo_rep = json.loads((out_combo / "report.json").read_text(encoding="utf-8"))
    assert combo_rep["ok"] is True
    assert len(combo_rep["variants"]) == 4
    for form in ("full", "broken"):
        for s in (0, 1):
            assert (out_combo / f"bookcase_module_{form}_s{s}.glb").is_file()

    # 4. MCP build supports forms=[...] and UV single-tile render
    mcp_res = mcp_build(
        script=str(bc),
        seed=0,
        forms=["full", "empty"],
        out_dir=str(tmp_path / "mcp_forms"),
        render="sheet",
    )
    # Report text + sheet PNG + forms lineup PNG
    assert len(mcp_res) == 3
    assert json.loads(mcp_res[0].text)["ok"] is True
    assert _png_size(base64.b64decode(mcp_res[1].data)) == (2048, 1024)
    assert _png_size(base64.b64decode(mcp_res[2].data)) == (1024, 556)

    uv_res = mcp_build(
        script=str(REPO_ROOT / "examples" / "brick_oven.py"),
        seed=0,
        out_dir=str(tmp_path / "mcp_uv"),
        render="uv front left",
    )
    assert len(uv_res) == 2
    assert json.loads(uv_res[0].text)["ok"] is True
    assert _png_size(base64.b64decode(uv_res[1].data)) == (1024, 1024)


def test_tile_seam_overhang_end_mismatch_and_texture_repeat(tmp_path: Path) -> None:
    # 1. Good tiled piece with intentional overhang exempted
    good = tmp_path / "good_tile.py"
    good.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    body = mw.box(1.0, 1.2, 0.3, color="#7d5838", name="body").place("bottom", at=mw.ORIGIN).texture("wood", scale=0.5)
    trim = mw.box(1.12, 0.08, 0.32, color="#5a3d24", name="trim").place("bottom", at=body.at("top")).texture("wood", scale=0.5)
    return mw.asset("good_tile", body, trim, tile=1.0, overhang=["trim"])
""",
        encoding="utf-8",
    )
    rep_good, _ = run_build(good, seed=0, out_dir=tmp_path / "out_good", render="none")
    assert rep_good["ok"] is True
    assert rep_good["warnings"] == []

    # 2. Bad tiled piece: protrudes past +/-0.5, mismatched ends, AND texture repeat 2m does not divide 1m
    bad = tmp_path / "bad_tile.py"
    bad.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    body = mw.box(1.15, 1.0, 0.3, color="#7d5838", name="body").place("bottom", at=mw.ORIGIN).texture("stone", scale=1.0)
    spur = mw.box(0.15, 0.5, 0.3, color="#7d5838", name="spur").place("bottom_left", at=(0.575, 1.0, 0.0))
    return mw.asset("bad_tile", body, spur, tile=1.0)
""",
        encoding="utf-8",
    )
    rep_bad, _ = run_build(bad, seed=0, out_dir=tmp_path / "out_bad", render="none")
    assert rep_bad["ok"] is True
    seam_warns = [w for w in rep_bad["warnings"] if w["code"] == "tile_seam"]
    # Should fire for all 3 sub-checks: bounds overhang, end silhouette overlap, texture repeat
    assert len(seam_warns) == 3
    msgs = " | ".join(w["message"] for w in seam_warns)
    assert "body" in msgs
    assert "overlap" in msgs
    assert "stone" in msgs


def test_round2_auto_tile_shade_sharing_jpeg_size_and_chip_texture_order(tmp_path: Path) -> None:
    # 1. Auto-tiling repeat without forcing scale= on tile=1.0 and tile=1.5
    auto_tile = tmp_path / "auto_tile.py"
    auto_tile.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    b = mw.box(1.0, 1.0, 0.3, color="#8a745c", name="panel").place("bottom", at=mw.ORIGIN).texture("stone")
    return mw.asset("auto_tile", b, tile=1.0)
""",
        encoding="utf-8",
    )
    rep_auto, _ = run_build(auto_tile, seed=0, out_dir=tmp_path / "out_auto", render="none")
    assert rep_auto["ok"] is True
    assert rep_auto["warnings"] == []
    assert rep_auto["textures"][0]["width"] == 256
    assert rep_auto["textures"][0]["height"] == 256

    # 2. Shade sharing via baseColorFactor (3 terracotta shades -> 1 JPEG image) + incompatible hues -> 2 images
    shades_script = tmp_path / "shades.py"
    shades_script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    a = mw.box(0.5, 0.5, 0.5, color="#8c3f2c", name="s_dark").place("bottom", at=(-0.5, 0, 0)).texture("stone", seed=3)
    b = mw.box(0.5, 0.5, 0.5, color="#9f4c34", name="s_mid").place("bottom", at=(0.0, 0, 0)).texture("stone", seed=3)
    c = mw.box(0.5, 0.5, 0.5, color="#b25a3e", name="s_light").place("bottom", at=(0.5, 0, 0)).texture("stone", seed=3)
    return mw.asset("shades", a, b, c)
""",
        encoding="utf-8",
    )
    rep_sh, _ = run_build(shades_script, seed=0, out_dir=tmp_path / "out_shades", render="none")
    assert rep_sh["ok"] is True
    assert len(rep_sh["textures"]) == 1
    gltf_sh, _ = _parse_glb(Path(rep_sh["files"]["glb"]).read_bytes())
    assert len(gltf_sh["images"]) == 1
    assert gltf_sh["images"][0]["mimeType"] == "image/jpeg"
    assert len(gltf_sh["materials"]) == 3
    factors = [m["pbrMetallicRoughness"]["baseColorFactor"] for m in gltf_sh["materials"]]
    assert all(all(0.0 <= ch <= 1.0001 for ch in f) for f in factors)
    assert any(f[0] < 0.9 for f in factors)

    # 3. Both brick_oven.glb and bookcase_module.glb (all forms) stay well under 1.5 MB!
    out_oven = tmp_path / "oven"
    rep_oven, _ = run_build(REPO_ROOT / "examples" / "brick_oven.py", seed=0, out_dir=out_oven, render="none")
    assert rep_oven["ok"] is True
    assert rep_oven["warnings"] == []
    oven_size = Path(rep_oven["files"]["glb"]).stat().st_size
    assert oven_size < 1_500_000, f"brick_oven.glb too large: {oven_size} bytes"

    out_bc = tmp_path / "bookcase"
    rep_bc, _ = run_build(REPO_ROOT / "examples" / "bookcase_module.py", seed=0, out_dir=out_bc, render="none")
    assert rep_bc["ok"] is True
    assert rep_bc["warnings"] == []
    for form, glb_path in rep_bc["files"]["glbs"].items():
        sz = Path(glb_path).stat().st_size
        assert sz < 1_500_000, f"bookcase_module_{form}.glb too large: {sz} bytes"
    assert Path(rep_bc["files"]["glb"]).stat().st_size < 1_500_000

    # 4. chip() and texture() are order-independent (identical renders & pale untextured bevels)
    order_a = tmp_path / "order_a.py"
    order_a.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    b = (
        mw.box(0.8, 0.3, 0.4, color="#7d6448", name="beam")
        .place("bottom", at=mw.ORIGIN)
        .texture("stone", strength=0.9, seed=11)
        .chip(0.03, corners=0.75, seed=19)
    )
    return mw.asset("order_test", b)
""",
        encoding="utf-8",
    )
    order_b = tmp_path / "order_b.py"
    order_b.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    b = (
        mw.box(0.8, 0.3, 0.4, color="#7d6448", name="beam")
        .place("bottom", at=mw.ORIGIN)
        .chip(0.03, corners=0.75, seed=19)
        .texture("stone", strength=0.9, seed=11)
    )
    return mw.asset("order_test", b)
""",
        encoding="utf-8",
    )
    rep_a, _ = run_build(order_a, seed=0, out_dir=tmp_path / "out_oa", render="front left")
    rep_b, _ = run_build(order_b, seed=0, out_dir=tmp_path / "out_ob", render="front left")
    assert rep_a["ok"] is True and rep_b["ok"] is True
    assert Path(rep_a["files"]["png"]).read_bytes() == Path(rep_b["files"]["png"]).read_bytes()
    assert Path(rep_a["files"]["glb"]).read_bytes() == Path(rep_b["files"]["glb"]).read_bytes()


def test_slice5_slice6_slice7_intersections_forms_far_seeds_and_textured_creature(tmp_path: Path) -> None:
    import shutil
    import subprocess

    # 1. Script with FORMS + far() + --seeds: generates <name>_<form>_far.glb and <name>_<form>_s<seed>_far.glb
    ff_script = tmp_path / "kiosk.py"
    ff_script.write_text(
        """
import meshwright as mw

FORMS = ("open", "shut")

def build(seed: int = 0, form: str = "open") -> mw.Asset:
    pal = mw.palette({"oak": "#8c643c", "trim": "#5e4026", "roof": "#4e565c"})
    h = 1.6 + (seed % 2) * 0.1
    body = mw.box(1.0, h, 0.6, color=pal.oak, name="body").place("bottom", at=mw.ORIGIN).texture("wood")
    cap = mw.box(1.0, 0.12, 0.64, color=pal.roof, name="cap").place("bottom", at=body.at("top")).texture("stone")
    parts = [body, cap]
    if form == "shut":
        shutter = mw.box(0.8, 0.6, 0.04, color=pal.trim, name="shutter").place("back", at=body.at("front")).texture("wood")
        parts.append(shutter)
    return mw.asset("kiosk", parts, palette=pal, tile=1.0)

def far(seed: int = 0, form: str = "open") -> mw.Asset:
    pal = mw.palette({"oak": "#8c643c", "trim": "#5e4026", "roof": "#4e565c"})
    h = 1.6 + (seed % 2) * 0.1
    body = mw.box(1.0, h, 0.6, color=pal.oak, name="body_far").place("bottom", at=mw.ORIGIN).texture("wood")
    cap = mw.box(1.0, 0.12, 0.64, color=pal.roof, name="cap_far").place("bottom", at=body.at("top")).texture("stone")
    return mw.asset("kiosk", body, cap, palette=pal, tile=1.0)
""",
        encoding="utf-8",
    )
    out_ff = tmp_path / "out_ff"
    rep_ff, _ = run_build(ff_script, seed=0, out_dir=out_ff, render="sheet")
    assert rep_ff["ok"] is True
    assert rep_ff["warnings"] == []
    assert [f["form"] for f in rep_ff["forms"]] == ["open", "shut"]
    assert Path(rep_ff["files"]["far_glb"]).is_file()
    for form in ("open", "shut"):
        assert (out_ff / f"kiosk_{form}.glb").is_file()
        assert (out_ff / f"kiosk_{form}_far.glb").is_file()
    # Sheet has both far + tiled columns -> 5 columns = 2560x1024!
    assert _png_size(Path(rep_ff["files"]["sheet"]).read_bytes()) == (2560, 1024)

    out_ffs = tmp_path / "out_ffs"
    rc = cli_main(
        ["build", str(ff_script), "--forms", "open,shut", "--seeds", "0,1", "--out", str(out_ffs), "--render", "none"]
    )
    assert rc == 0
    for form in ("open", "shut"):
        for s in (0, 1):
            assert (out_ffs / f"kiosk_{form}_s{s}.glb").is_file()
            assert (out_ffs / f"kiosk_{form}_s{s}_far.glb").is_file()

    # 2. Textured skinned creature with loft.skin(), on(bone), gradient*texture, cover*texture, filmstrip, and Godot 4 check!
    critter = tmp_path / "textured_strider.py"
    critter.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"belly": "#c4b090", "back": "#5a422c", "moss": "#4c6a38", "shell": "#7c7266"})
    root = mw.bone("root", (0.0, 0.55, -0.30), (0.0, 0.55, 0.0))
    chest = mw.bone("chest", (0.0, 0.55, 0.0), (0.0, 0.55, 0.30), parent=root)
    skel = mw.skeleton("rig", root, chest)

    sections = [
        mw.section((0.0, 0.55, -0.35), 0.34, 0.30, round=1.0),
        mw.section((0.0, 0.57, 0.0), 0.42, 0.36, round=1.0),
        mw.section((0.0, 0.55, 0.35), 0.32, 0.28, round=1.0),
    ]
    body = (
        mw.loft(sections, sides=8, color=pal.back, name="body")
        .gradient(pal.belly, pal.back, along="up")
        .texture("leather", strength=0.9)
        .skin(root, chest, blend=0.14)
    )
    plate = (
        mw.box(0.24, 0.16, 0.24, color=pal.shell, name="plate")
        .place("bottom", at=(0.0, 0.72, 0.12))
        .texture("stone", strength=0.9)
        .cover(pal.moss, facing="up", amount=1.0)
        .on(chest)
    )
    post = (
        mw.box(0.22, 0.55, 0.22, color=pal.back, name="support")
        .place("bottom", at=mw.ORIGIN)
        .texture("wood", strength=0.8)
        .on(root)
    )
    p0 = mw.pose()
    p1 = mw.pose(chest=("up", 20.0))
    sway = mw.clip("sway", 1.0, {0.0: p0, 0.5: p1, 1.0: p0}, loop=True)
    return mw.asset("textured_strider", skel, body, plate, post, palette=pal, clips=[sway])
""",
        encoding="utf-8",
    )
    out_cr = tmp_path / "out_cr"
    rep_cr, _ = run_build(critter, seed=0, out_dir=out_cr, render="sheet")
    assert rep_cr["ok"] is True
    assert rep_cr["warnings"] == []
    assert len(rep_cr["textures"]) >= 3
    assert "sway" in rep_cr["files"]["films"]
    assert _png_size(Path(rep_cr["files"]["films"]["sway"]).read_bytes()) == (2048, 768)

    # Verify in headless Godot 4 if available
    godot_bin = shutil.which("godot")
    if godot_bin:
        proc = subprocess.run(
            [godot_bin, "--headless", "--script", str(REPO_ROOT / "tools" / "godot_check.gd"), "--", rep_cr["files"]["glb"]],
            capture_output=True,
            text=True,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed: {proc.stderr}"
        gdata = json.loads([ln for ln in proc.stdout.splitlines() if ln.strip().startswith("{")][-1])
        assert "rig_mesh" in gdata["textured_meshes"]
        assert "rig_mesh" in gdata["uv_meshes"]
        assert "rig_mesh" in gdata["vertex_color_meshes"]
        assert "sway" in gdata["animations"]


def test_slice5b_slice7_curves_textures_smooth_chip_spin_detail_and_beside_with_godot(
    tmp_path: Path,
) -> None:
    import shutil
    import subprocess

    script = tmp_path / "arched_lantern.py"
    script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"stone": "#8a857c", "iron": "#424850", "clay": "#b46b48", "oak": "#7c5834"})
    # Bevelled plinth with texture
    plinth = (
        mw.box(1.9, 0.14, 0.44, color=pal.stone, bevel=0.03, round=True, name="plinth")
        .place("bottom", at=mw.ORIGIN)
        .texture("rough_stone")
    )
    # Arched stone wall sitting on plinth with box-projected reveals + texture + grime
    arch_wall = (
        mw.wall(
            (-0.9, 0.0, 0.0),
            (0.9, 0.0, 0.0),
            height=1.8,
            thickness=0.32,
            color=pal.stone,
            openings=[mw.opening(at=0.9, width=0.72, height=1.25, sill=0.0, top="round", name="arch")],
            name="arch_wall",
        )
        .texture("stone", strength=0.9)
        .grime(pal.oak, below=0.5, fade=0.25, amount=0.4)
    )
    # Smooth hollow lathe urn sitting on top with plaster texture
    urn = (
        mw.lathe(
            [(0.0, 0.0), (0.14, 0.0), (0.18, 0.16), (0.13, 0.28)],
            smooth=True,
            wall=0.02,
            color=pal.clay,
            name="urn",
        )
        .smooth(40)
        .place("bottom", at=arch_wall.at("top"))
        .texture("plaster")
    )
    # Curved iron bracket (tube) + stamped studs + spinning bent vane
    bracket_path = mw.arc((0.0, 1.48, 0.14), (0.0, 1.66, 0.34), (0.0, 1.56, 0.48))
    bracket = (
        mw.tube(bracket_path, radius=0.03, color=pal.iron, name="bracket")
        .smooth(40)
        .texture("metal")
        .chip(0.008, corners=0.4)
    )
    stud = mw.cylinder(0.045, 0.03, color=pal.iron, name="stud").texture("metal")
    studs = stud.along(bracket_path, count=4, align=True, start=0.2, end=0.85, name="studs")
    vane = (
        mw.box(0.28, 0.08, 0.02, color=pal.oak, name="vane")
        .bend(25, along="left", toward="front")
        .place("center", at=(0.0, 1.56, 0.48))
        .texture("wood")
        .spin(at=(0.0, 1.56, 0.48), about="front")
    )
    return mw.asset(
        "arched_lantern",
        plinth,
        arch_wall,
        urn,
        bracket,
        studs,
        vane,
        palette=pal,
        detail="medium",
    )
""",
        encoding="utf-8",
    )

    out_dir = tmp_path / "out_lantern"
    rep, _ = run_build(script, seed=0, out_dir=out_dir, render="sheet")
    assert rep["ok"] is True, f"Errors: {rep['errors']}"
    assert rep["warnings"] == [], f"Unexpected warnings: {rep['warnings']}"
    assert len(rep["textures"]) >= 4
    assert rep["texture_bytes"] > 0

    # Test --beside reference image and UV checker view on the textured curved asset!
    ref_png = Path(rep["files"]["png"])
    out_beside = tmp_path / "out_beside"
    rep_b, _ = run_build(
        script,
        seed=0,
        out_dir=out_beside,
        render="sheet",
        beside=ref_png,
        beside_view="front left",
    )
    assert rep_b["ok"] is True
    # 3 base + 1 moved (spin) + 1 beside = 5 columns = 2560x1024!
    assert _png_size(Path(rep_b["files"]["sheet"]).read_bytes()) == (2560, 1024)

    out_uv = tmp_path / "out_uv"
    rep_uv, _ = run_build(script, seed=0, out_dir=out_uv, render="uv front left")
    assert rep_uv["ok"] is True
    assert _png_size(Path(rep_uv["files"]["png"]).read_bytes()) == (1024, 1024)

    # Verify detail="low" vs detail="high" preserves texture dimensions (256 px/m texel density)!
    low_script = tmp_path / "lantern_low.py"
    low_script.write_text(
        script.read_text(encoding="utf-8").replace('detail="medium"', 'detail="low"'),
        encoding="utf-8",
    )
    high_script = tmp_path / "lantern_high.py"
    high_script.write_text(
        script.read_text(encoding="utf-8").replace('detail="medium"', 'detail="high"'),
        encoding="utf-8",
    )
    rep_low, _ = run_build(low_script, seed=0, out_dir=tmp_path / "out_low", render="none")
    rep_high, _ = run_build(high_script, seed=0, out_dir=tmp_path / "out_high", render="none")
    assert rep_low["ok"] and rep_high["ok"]
    assert rep_high["triangles"] > rep_low["triangles"]
    assert [(t["width"], t["height"]) for t in rep_low["textures"]] == [
        (t["width"], t["height"]) for t in rep_high["textures"]
    ]

    # Verify in headless Godot 4!
    godot_bin = shutil.which("godot")
    if godot_bin:
        proc = subprocess.run(
            [
                godot_bin,
                "--headless",
                "--script",
                str(REPO_ROOT / "tools" / "godot_check.gd"),
                "--",
                rep["files"]["glb"],
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed on textured curved asset:\n{proc.stdout}\n{proc.stderr}"
        gdata = json.loads([ln for ln in proc.stdout.splitlines() if ln.strip().startswith("{")][-1])
        assert "urn" in gdata["textured_meshes"]
        assert "arch_wall" in gdata["textured_meshes"]
        assert "bracket" in gdata["textured_meshes"]
        assert "vane" in gdata["textured_meshes"]
        assert "vane_spin" in gdata["animations"]
