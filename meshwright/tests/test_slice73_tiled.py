"""Slice 73: tiling materials for large painted and realistic models."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _parse_glb_json(glb_bytes: bytes) -> dict:
    assert len(glb_bytes) >= 20
    assert glb_bytes[:4] == b"glTF"
    json_len = struct.unpack_from("<I", glb_bytes, 12)[0]
    assert glb_bytes[16:20] == b"JSON"
    return json.loads(glb_bytes[20 : 20 + json_len].decode("utf-8"))


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


HALL_SCRIPT = """\
import meshwright as mw

def build(seed=0):
    oak = mw.material("oak", tint="#7a5534")
    stone = mw.material("granite", tint="#8a867e")
    daub = mw.material("plaster", tint="#cbbda3")
    shingle = mw.material("weathered_wood", tint="#543d2c")
    iron = mw.material("cast_iron")

    plinth = mw.box(16.0, 0.5, 8.0, color="#8a867e", material=stone, name="plinth").place("bottom", at=(0, 0, 0))
    w_front = mw.wall((-7.8, 0.5, 3.8), (7.8, 0.5, 3.8), height=3.6, thickness=0.30, color="#cbbda3", material=daub, name="wall_front")
    w_back = mw.wall((-7.8, 0.5, -3.8), (7.8, 0.5, -3.8), height=3.6, thickness=0.30, color="#cbbda3", material=daub, name="wall_back")
    w_left = mw.wall((-7.8, 0.5, -3.65), (-7.8, 0.5, 3.65), height=3.6, thickness=0.30, color="#cbbda3", material=daub, name="wall_left")
    w_right = mw.wall((7.8, 0.5, -3.65), (7.8, 0.5, 3.65), height=3.6, thickness=0.30, color="#cbbda3", material=daub, name="wall_right")

    cladding = mw.boards(
        (-7.8, 0.5, 3.96),
        (7.8, 0.5, 3.96),
        height=3.6,
        thickness=0.04,
        board_width=0.32,
        colors=["#7a5534"],
        material=oak,
        gap=0.008,
        jitter=0.004,
        seed=42,
        name="front_boards",
    )

    posts = []
    for idx, (px, pz) in enumerate([(-7.9, 3.9), (0.0, 3.9), (7.9, 3.9), (-7.9, -3.9), (0.0, -3.9), (7.9, -3.9)]):
        posts.append(
            mw.box(0.28, 3.7, 0.28, color="#7a5534", material=oak, name=f"post_{idx}").place("bottom", at=(px, 0.5, pz))
        )
    beam = mw.box(16.2, 0.26, 0.28, color="#7a5534", material=oak, name="eave_beam").place("bottom", at=(0, 4.0, 3.9))
    bracket = mw.box(0.30, 0.30, 0.32, color="#3d3f44", material=iron, name="iron_bracket").place("bottom", at=(0, 3.98, 3.9))

    walls = mw.group("walls", w_front, w_back, w_left, w_right)
    roof = mw.roof(
        walls,
        pitch=35.0,
        thickness=0.18,
        color="#543d2c",
        material=shingle,
        overhang=0.45,
        courses=8,
        gables="#cbbda3",
        seed=99,
        name="hall_roof",
    )

    return mw.asset(
        "great_hall",
        plinth,
        walls,
        cladding,
        *posts,
        beam,
        bracket,
        roof,
        __ASSET_KWARGS__
    )
"""


def test_tiled_hall_painted_density_samplers_cap_and_godot(tmp_path: Path) -> None:
    script = tmp_path / "hall_tiled.py"
    script.write_text(
        HALL_SCRIPT.replace("__ASSET_KWARGS__", 'style="painted", materials="tiled", texel_density=512'),
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    report, _ = run_build(script, seed=0, out_dir=out_dir, render="none")
    assert report["ok"] is True, report.get("errors")
    tiled = report["tiled"]
    assert tiled["mode"] == "tiled"
    assert len(tiled["tiles"]) >= 4
    for t in tiled["tiles"]:
        assert t["pixels"][0] <= 2048
        assert t["pixels"][1] <= 2048
        assert t["bytes"] > 0

    # Walls, boards, and roof within 10% of 512 px/m
    checked = 0
    for p in report["parts"]:
        if p["name"].startswith("wall_") or "hall_roof" in p["path"] or "front_boards" in p["path"]:
            ppm = p["px_per_m"]
            assert abs(ppm - 512.0) / 512.0 <= 0.10, f"{p['name']} ({p['path']}): {ppm}"
            checked += 1
    assert checked >= 10

    glb_path = Path(report["files"]["glb"])
    gltf = _parse_glb_json(glb_path.read_bytes())
    samplers = gltf["samplers"]
    textures = gltf["textures"]
    for mat in gltf["materials"]:
        bc_s = samplers[textures[mat["pbrMetallicRoughness"]["baseColorTexture"]["index"]]["sampler"]]
        assert bc_s["wrapS"] == 10497 and bc_s["wrapT"] == 10497 and bc_s["minFilter"] == 9987
        nrm_s = samplers[textures[mat["normalTexture"]["index"]]["sampler"]]
        assert nrm_s["wrapS"] == 10497 and nrm_s["wrapT"] == 10497 and nrm_s["minFilter"] == 9987
        assert mat["occlusionTexture"]["texCoord"] == 1
        occ_s = samplers[textures[mat["occlusionTexture"]["index"]]["sampler"]]
        assert occ_s["wrapS"] == 33071 and occ_s["wrapT"] == 33071
        ov_ex = mat["extras"]["meshwright"]["overlay"]
        assert ov_ex["texCoord"] == 1
        assert ov_ex["blend"] == "multiply_2x"
        assert ov_ex["lit"] is False
        ov_s = samplers[textures[ov_ex["texture"]]["sampler"]]
        assert ov_s["wrapS"] == 33071 and ov_s["wrapT"] == 33071

    assert tiled["overlay"]["size"] <= 1024
    assert 12.0 <= tiled["overlay"]["px_per_m"] <= 48.0
    assert tiled["overlay"]["lit"] is False

    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed:\n{proc.stdout}\n{proc.stderr}"
        gdata = _parse_godot_json(proc.stdout)
        assert gdata["triangles"] == report["triangles"]
        assert len(gdata["uv2_meshes"]) == len(gdata["meshes"])
        assert len(gdata["ao_meshes"]) == len(gdata["meshes"])
        assert gdata["repeat_samplers"] >= 1
        assert gdata["max_texture_dim"] <= 2048
        assert gdata["overlay"] is not None
        assert gdata["overlay"]["valid_textures"] is True
        assert gdata["overlay"]["blend"] == "multiply_2x"
        assert gdata["overlay"]["texCoord"] == 1


def test_atlas_default_and_explicit_exact_same_bytes(tmp_path: Path) -> None:
    s_default = tmp_path / "hall_default.py"
    s_atlas = tmp_path / "hall_atlas.py"
    s_default.write_text(HALL_SCRIPT.replace("__ASSET_KWARGS__", 'style="painted"'), encoding="utf-8")
    s_atlas.write_text(
        HALL_SCRIPT.replace("__ASSET_KWARGS__", 'style="painted", materials="atlas"'), encoding="utf-8"
    )
    rep_a, _ = run_build(s_default, seed=0, out_dir=tmp_path / "out_a", render="none", quality="draft")
    rep_b, _ = run_build(s_atlas, seed=0, out_dir=tmp_path / "out_b", render="none", quality="draft")
    assert "tiled" not in rep_a
    assert "tiled" not in rep_b
    bytes_a = Path(rep_a["files"]["glb"]).read_bytes()
    bytes_b = Path(rep_b["files"]["glb"]).read_bytes()
    assert bytes_a == bytes_b


def test_realistic_tiled_has_base_orm_normal(tmp_path: Path) -> None:
    script = tmp_path / "hall_real.py"
    script.write_text(
        HALL_SCRIPT.replace("__ASSET_KWARGS__", 'style="realistic", materials="tiled", texel_density=512'),
        encoding="utf-8",
    )
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out_real", render="none")
    assert report["ok"] is True, report.get("errors")
    tiled = report["tiled"]
    for t in tiled["tiles"]:
        assert t["base_color_bytes"] > 0
        assert t["orm_bytes"] > 0
        assert t["normal_bytes"] > 0
        assert t["pixels"][0] <= 2048 and t["pixels"][1] <= 2048


def test_invalid_materials_mode_rejected(tmp_path: Path) -> None:
    import meshwright as mw

    box = mw.box(1.0, 1.0, 1.0, color="#808080", name="b")
    with pytest.raises(ValueError, match="materials"):
        mw.asset("bad", box, style="painted", materials="bogus")


def test_imported_image_tile_auto_repeats_in_glb(tmp_path: Path) -> None:
    import zlib

    from meshwright._image import import_image

    # Write a minimal valid 128x128 RGB PNG
    w, h = 128, 128
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            r = min(255, int(130 + 35 * (x / w)))
            g = min(255, int(92 + 22 * (x / w) + 12 * ((y % 16) / 16)))
            b = min(255, int(62 + 12 * (y / h)))
            rows.extend((r, g, b))

    def _chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    png_bytes = b"\x89PNG\r\n\x1a\n" + _chunk(b"IHDR", ihdr) + _chunk(b"IDAT", zlib.compress(bytes(rows))) + _chunk(b"IEND", b"")
    src = tmp_path / "planks_src.png"
    src.write_bytes(png_bytes)

    tex_dir = tmp_path / "textures"
    import_image(src, name="oak_tile", use="tile", size=1.0, source="synthetic test", to=tex_dir)

    script = tmp_path / "img_hall.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    mat = mw.material(mw.image('oak_tile', size=1.0, tile='auto'))",
                "    w = mw.wall((-4.0, 0.0, 0.0), (4.0, 0.0, 0.0), height=3.0, thickness=0.25, color='#8a6845', material=mat, name='img_wall')",
                "    return mw.asset('img_hall', w, style='painted', materials='tiled', texel_density=512)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out_img", render="none")
    assert report["ok"] is True, report.get("errors")
    tiles = report["tiled"]["tiles"]
    assert len(tiles) == 1
    assert tiles[0]["pixels"][0] <= 2048 and tiles[0]["pixels"][1] <= 2048
    gltf = _parse_glb_json(Path(report["files"]["glb"]).read_bytes())
    samplers = gltf["samplers"]
    textures = gltf["textures"]
    for mat in gltf["materials"]:
        s = samplers[textures[mat["pbrMetallicRoughness"]["baseColorTexture"]["index"]]["sampler"]]
        assert s["wrapS"] == 10497 and s["wrapT"] == 10497
        assert mat["occlusionTexture"]["texCoord"] == 1


def test_tiled_lit_overlay_flag_in_glb_and_report(tmp_path: Path) -> None:
    script = tmp_path / "hall_lit.py"
    script.write_text(
        HALL_SCRIPT.replace(
            "__ASSET_KWARGS__",
            'style="painted", painted=mw.painted(lit=True), materials="tiled", texel_density=512',
        ),
        encoding="utf-8",
    )
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out_lit", render="none")
    assert report["ok"] is True, report.get("errors")
    assert report["tiled"]["overlay"]["lit"] is True
    gltf = _parse_glb_json(Path(report["files"]["glb"]).read_bytes())
    assert gltf["asset"]["extras"]["meshwright"]["overlay"]["lit"] is True
    for mat in gltf["materials"]:
        assert "KHR_materials_unlit" not in mat.get("extensions", {})
        assert mat["extras"]["meshwright"]["overlay"]["lit"] is True


def test_house_style_lit_and_materials_reach_export_and_script_overrides(tmp_path: Path) -> None:
    # Write house_style.json beside the scripts with {"lit": true}, "materials": "tiled", "texel_density": 512
    hs_path = tmp_path / "house_style.json"
    hs_path.write_text(
        json.dumps(
            {
                "format": "meshwright.house_style",
                "format_version": 1,
                "name": "edda_hall",
                "version": 1,
                "words": "lit painted tiled world",
                "look": {"lit": True},
                "materials": "tiled",
                "texel_density": 512,
                "palette": [
                    {"name": "oak", "role": "wood", "hex": "#7a5534"},
                    {"name": "stone", "role": "stone", "hex": "#8a867e"},
                    {"name": "daub", "role": "primary", "hex": "#cbbda3"},
                ],
            },
            indent=2,
        ),
        encoding="utf-8",
    )

    # 1. Script that sets neither look/style nor materials inherits lit=True, materials="tiled", texel_density=512
    s_inherit = tmp_path / "hall_inherit.py"
    s_inherit.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    oak = mw.material('oak', tint='#7a5534')",
                "    w = mw.wall((-4.0, 0.0, 0.0), (4.0, 0.0, 0.0), height=3.0, thickness=0.3, color='#7a5534', material=oak, name='w')",
                "    return mw.asset('hall_inherit', w)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep1, _ = run_build(s_inherit, seed=0, out_dir=tmp_path / "out_inherit", render="none")
    assert rep1["ok"] is True, rep1.get("errors")
    assert rep1["tiled"]["mode"] == "tiled"
    assert rep1["tiled"]["target_ppm"] == 512.0
    assert rep1["tiled"]["overlay"]["lit"] is True
    gltf1 = _parse_glb_json(Path(rep1["files"]["glb"]).read_bytes())
    assert gltf1["asset"]["extras"]["meshwright"]["overlay"]["lit"] is True
    for m in gltf1["materials"]:
        assert "KHR_materials_unlit" not in m.get("extensions", {})

    # 2. Script with explicit `painted=mw.painted(lit=False)` overrides house style's lit=True
    s_override_lit = tmp_path / "hall_unlit_override.py"
    s_override_lit.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    oak = mw.material('oak', tint='#7a5534')",
                "    w = mw.wall((-4.0, 0.0, 0.0), (4.0, 0.0, 0.0), height=3.0, thickness=0.3, color='#7a5534', material=oak, name='w')",
                "    return mw.asset('hall_unlit_override', w, painted=mw.painted(lit=False))",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep2, _ = run_build(s_override_lit, seed=0, out_dir=tmp_path / "out_override_lit", render="none")
    assert rep2["ok"] is True, rep2.get("errors")
    assert rep2["tiled"]["mode"] == "tiled"
    assert rep2["tiled"]["overlay"]["lit"] is False
    gltf2 = _parse_glb_json(Path(rep2["files"]["glb"]).read_bytes())
    assert gltf2["asset"]["extras"]["meshwright"]["overlay"]["lit"] is False
    for m in gltf2["materials"]:
        assert "KHR_materials_unlit" in m.get("extensions", {})

    # 3. Script with explicit `materials="atlas"` and `texel_density=256` overrides house style
    s_override_mat = tmp_path / "hall_atlas_override.py"
    s_override_mat.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    oak = mw.material('oak', tint='#7a5534')",
                "    w = mw.wall((-2.0, 0.0, 0.0), (2.0, 0.0, 0.0), height=2.5, thickness=0.3, color='#7a5534', material=oak, name='w')",
                "    return mw.asset('hall_atlas_override', w, materials='atlas', texel_density=256)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep3, _ = run_build(s_override_mat, seed=0, out_dir=tmp_path / "out_override_mat", render="none", quality="draft")
    assert rep3["ok"] is True, rep3.get("errors")
    assert "tiled" not in rep3
    assert "atlas" in rep3


def test_tile_repeats_warning_and_report_schema(tmp_path: Path) -> None:
    import zlib

    from meshwright._image import import_image

    # Build a synthetic 64x64 tile image and test tile="plain" vs tile="auto" on a 10m wall
    w, h = 64, 64
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            rows.extend((140, 120, 100))

    def _chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    png_bytes = (
        b"\x89PNG\r\n\x1a\n"
        + _chunk(b"IHDR", ihdr)
        + _chunk(b"IDAT", zlib.compress(bytes(rows)))
        + _chunk(b"IEND", b"")
    )
    src = tmp_path / "brick_src.png"
    src.write_bytes(png_bytes)
    import_image(src, name="brick_tile", use="tile", size=1.0, source="test", to=tmp_path / "textures")

    s_plain = tmp_path / "plain_wall.py"
    s_plain.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    mat = mw.material(mw.image('brick_tile', size=1.0, tile='plain'))",
                "    w = mw.wall((-5.0, 0.0, 0.0), (5.0, 0.0, 0.0), height=3.0, thickness=0.3, color='#8c7864', material=mat, name='plain_wall')",
                "    return mw.asset('plain_wall_asset', w, style='painted', materials='tiled', texel_density=512)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    rep_plain, _ = run_build(s_plain, seed=0, out_dir=tmp_path / "out_plain", render="none")
    assert rep_plain["ok"] is True
    codes = [w["code"] for w in rep_plain.get("warnings", [])]
    assert "tile_repeats" in codes
    assert "texel_density" not in codes
    # Verify additive report["tiled"] fields
    tiled = rep_plain["tiled"]
    assert tiled["overlay"]["size"] >= 128
    assert len(tiled["tiles"]) == 1
    t0 = tiled["tiles"][0]
    assert set(("material", "px_per_m", "pixels", "bytes")) <= set(t0.keys())




def test_kit_piece_tile_builds_cleanly_in_tiled_mode(tmp_path: Path) -> None:
    script = tmp_path / "wall_kit.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    stone = mw.material('granite', tint='#8a867e')",
                "    w = mw.wall((-2.0, 0.0, 0.0), (2.0, 0.0, 0.0), height=3.0, thickness=0.35, color='#8a867e', material=stone, name='kit_wall')",
                "    return mw.asset('wall_kit', w, tile=4.0, style='painted', materials='tiled', texel_density=512)",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out_kit", render="none")
    assert report["ok"] is True, report.get("errors")
    assert report["tiled"]["mode"] == "tiled"
    assert not any(w["code"] == "atlas_seam" for w in report.get("warnings", []))

