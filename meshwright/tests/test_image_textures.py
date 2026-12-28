"""End-to-end tests for Slice 8c: image import (CLI & MCP), image materials, decals,
styles, checks, determinism, backwards compatibility, and headless Godot verification."""

from __future__ import annotations

import asyncio
import base64
import hashlib
import json
import math
import shutil
import struct
import subprocess
import zlib
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._image import import_image
from meshwright._runner import run_build
from meshwright.mcp_server import import_image as mcp_import_image
from meshwright.mcp_server import mcp

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_BIN = shutil.which("godot")


def _png_chunk(tag: bytes, payload: bytes) -> bytes:
    crc = zlib.crc32(tag + payload) & 0xFFFFFFFF
    return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", crc)


def _encode_png(width: int, height: int, pixels: bytes, *, rgba: bool = False) -> bytes:
    stride = width * (4 if rgba else 3)
    rows = bytearray()
    for y in range(height):
        rows.append(0)  # filter type None
        rows.extend(pixels[y * stride : (y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6 if rgba else 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"IDAT", zlib.compress(bytes(rows), 6))
        + _png_chunk(b"IEND", b"")
    )


def _make_wood_png(w: int = 128, h: int = 128) -> bytes:
    buf = bytearray(w * h * 3)
    for y in range(h):
        fy = (y / h) * math.tau * 6.0
        for x in range(w):
            fx = (x / w) * math.tau * 2.0
            s = 0.5 + 0.35 * math.sin(fy) + 0.15 * math.sin(fy * 2.0 + 0.3 * math.sin(fx))
            idx = (y * w + x) * 3
            buf[idx] = int(96 + 68 * s)
            buf[idx + 1] = int(66 + 46 * s)
            buf[idx + 2] = int(42 + 28 * s)
    return _encode_png(w, h, bytes(buf))


def _make_seamed_checker_png(w: int = 128, h: int = 128) -> bytes:
    buf = bytearray(w * h * 3)
    for y in range(h):
        for x in range(w):
            left = x < w // 2
            top = y < h // 2
            if left and top:
                c = (42, 32, 24)
            elif (not left) and top:
                c = (218, 202, 182)
            elif left and (not top):
                c = (34, 48, 70)
            else:
                c = (190, 204, 218)
            idx = (y * w + x) * 3
            buf[idx : idx + 3] = bytes(c)
    return _encode_png(w, h, bytes(buf))


def _make_harsh_lit_png(w: int = 128, h: int = 128) -> bytes:
    buf = bytearray(w * h * 3)
    for y in range(h):
        for x in range(w):
            v = 14 if x < (w * 45) // 100 else 242
            idx = (y * w + x) * 3
            buf[idx] = v
            buf[idx + 1] = v
            buf[idx + 2] = v
    return _encode_png(w, h, bytes(buf))


def _make_alpha_decal_png(w: int = 64, h: int = 64) -> bytes:
    buf = bytearray(w * h * 4)
    cx = w * 0.5
    cy = h * 0.5
    rad = min(w, h) * 0.34
    for y in range(h):
        for x in range(w):
            idx = (y * w + x) * 4
            if (x - cx) ** 2 + (y - cy) ** 2 <= rad * rad:
                buf[idx : idx + 4] = bytes((224, 176, 46, 255))
    return _encode_png(w, h, bytes(buf), rgba=True)


def _assert_compact_jpeg_b64(b64_data: str, max_bytes: int = 400_000) -> bytes:
    raw = base64.b64decode(b64_data)
    assert raw.startswith(b"\xff\xd8\xff"), "expected JPEG SOI header"
    assert len(raw) <= max_bytes, f"check JPEG too large: {len(raw)} bytes (limit {max_bytes})"
    return raw


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


def test_image_import_cli_and_mcp_never_touch_original(tmp_path: Path) -> None:
    src_dir = tmp_path / "source_pics"
    src_dir.mkdir()
    src_png = src_dir / "oak_src.png"
    raw_bytes = _make_wood_png(128, 128)
    src_png.write_bytes(raw_bytes)
    orig_stat = src_png.stat()
    expected_sha = hashlib.sha256(raw_bytes).hexdigest()

    # 1. CLI import
    cli_dest = tmp_path / "cli_textures"
    proc = subprocess.run(
        [
            "uv",
            "run",
            "meshwright",
            "image",
            "import",
            str(src_png),
            "--name",
            "oak_cli",
            "--use",
            "tile",
            "--size",
            "0.9",
            "--source",
            "synthetic oak unit test",
            "--to",
            str(cli_dest),
        ],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, f"CLI failed:\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
    cli_rep = json.loads(proc.stdout)
    assert cli_rep["ok"] is True
    assert cli_rep["name"] == "oak_cli"
    assert cli_rep["sha256"] == expected_sha
    assert (cli_dest / "oak_cli.png").read_bytes() == raw_bytes
    meta = json.loads((cli_dest / "oak_cli.json").read_text(encoding="utf-8"))
    assert meta["use"] == "tile"
    assert meta["size_m"] == pytest.approx(0.9)
    assert meta["source"] == "synthetic oak unit test"
    assert meta["sha256"] == expected_sha
    assert "seam_strength" in meta["analysis"]
    check_jpg = cli_dest / "oak_cli_check.jpg"
    assert check_jpg.is_file()
    check_bytes = check_jpg.read_bytes()
    assert check_bytes.startswith(b"\xff\xd8\xff")
    assert len(check_bytes) <= 400_000

    # Original file is completely untouched
    assert src_png.read_bytes() == raw_bytes
    assert src_png.stat().st_mtime_ns == orig_stat.st_mtime_ns

    # 2. MCP import_image tool returns [TextContent(json), ImageContent(check_jpg)]
    mcp_dest = tmp_path / "mcp_textures"
    blocks = mcp_import_image(
        path=str(src_png),
        name="oak_mcp",
        use="tile",
        size=1.2,
        source="mcp test",
        to=str(mcp_dest),
    )
    assert len(blocks) == 2
    assert blocks[0].type == "text"
    mcp_rep = json.loads(blocks[0].text)
    assert mcp_rep["ok"] is True
    assert mcp_rep["sha256"] == expected_sha
    assert blocks[1].type == "image"
    assert blocks[1].mime_type == "image/jpeg"
    _assert_compact_jpeg_b64(blocks[1].data)
    assert (mcp_dest / "oak_mcp.json").is_file()
    assert (mcp_dest / "oak_mcp_check.jpg").is_file()

    # Also verify dispatch via FastMCP call_tool
    async def _call() -> None:
        res = await mcp.call_tool(
            "import_image",
            {
                "path": str(src_png),
                "name": "oak_mcp_async",
                "use": "tile",
                "size": 1.0,
                "source": "mcp async test",
                "to": str(mcp_dest),
            },
        )
        assert len(res.content) == 2
        assert json.loads(res.content[0].text)["ok"] is True
        assert res.content[1].mime_type == "image/jpeg"
        _assert_compact_jpeg_b64(res.content[1].data)

    asyncio.run(_call())
    assert src_png.read_bytes() == raw_bytes


def test_image_missing_error_and_report_code(tmp_path: Path) -> None:
    script = tmp_path / "missing_pic.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    mat = mw.material(mw.image('not_imported_yet'))",
                "    b = mw.box(0.5, 0.5, 0.5, material=mat, name='b').place('bottom', at=mw.ORIGIN)",
                "    return mw.asset('missing_pic', b, style='realistic')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert report["ok"] is False
    codes = [e["code"] for e in report["errors"]]
    assert "image_missing" in codes
    msg = report["errors"][0]["message"]
    assert "textures" in msg
    assert "meshwright image import" in msg


def test_report_images_hash_source_and_glb_carries_derived_maps_only(tmp_path: Path) -> None:
    src_png = tmp_path / "src_wood.png"
    raw_bytes = _make_wood_png(128, 128)
    src_png.write_bytes(raw_bytes)
    expected_sha = hashlib.sha256(raw_bytes).hexdigest()

    tex_dir = tmp_path / "textures"
    import_image(
        src_png,
        name="my_wood",
        use="tile",
        size=0.8,
        source="unit test synthetic wood",
        to=tex_dir,
    )

    script = tmp_path / "wood_box.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    mat = mw.material(mw.image('my_wood', size=0.8, kind='wood'), coating='varnish', wear=0.3)",
                "    b = mw.box(0.6, 0.4, 0.4, material=mat, name='box').place('bottom', at=mw.ORIGIN)",
                "    return mw.asset('wood_box', b, style='realistic')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none", quality="draft")
    assert report["ok"] is True
    assert len(report["images"]) == 1
    entry = report["images"][0]
    assert entry["name"] == "my_wood"
    assert entry["sha256"] == expected_sha
    assert entry["source"] == "unit test synthetic wood"

    glb_bytes = Path(report["files"]["glb"]).read_bytes()
    # GLB contains derived baked maps, never the raw original PNG bytes verbatim
    assert raw_bytes not in glb_bytes
    assert b"image/jpeg" in glb_bytes or b"image/png" in glb_bytes


def test_all_new_checks_fire_end_to_end(tmp_path: Path) -> None:
    tex_dir = tmp_path / "textures"
    seamed_src = tmp_path / "seamed.png"
    seamed_src.write_bytes(_make_seamed_checker_png(128, 128))
    import_image(seamed_src, name="seamed_chk", use="tile", size=0.3, source="test", to=tex_dir)

    harsh_src = tmp_path / "harsh.png"
    harsh_src.write_bytes(_make_harsh_lit_png(128, 128))
    import_image(harsh_src, name="harsh_chk", use="tile", size=1.0, source="test", to=tex_dir)

    tiny_src = tmp_path / "tiny.png"
    tiny_src.write_bytes(_make_wood_png(32, 32))
    import_image(tiny_src, name="tiny_chk", use="tile", size=2.0, source="test", to=tex_dir)

    decal_src = tmp_path / "decal.png"
    decal_src.write_bytes(_make_alpha_decal_png(64, 64))
    import_image(decal_src, name="badge_chk", use="decal", size=0.3, source="test", to=tex_dir)

    script = tmp_path / "bad_checks.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    m_seam = mw.material(mw.image('seamed_chk', size=0.3, tile='plain'))",
                "    m_lit = mw.material(mw.image('harsh_chk', size=1.0, tile='auto'))",
                "    m_tiny = mw.material(mw.image('tiny_chk', size=2.0, tile='auto'))",
                "    p1 = mw.box(2.0, 0.2, 2.0, material=m_seam, name='p_seam').place('bottom', at=mw.ORIGIN)",
                "    p2 = mw.box(0.5, 0.5, 0.5, material=m_lit, name='p_lit').place('bottom', at=mw.Point(0.0, 0.2, 0.0))",
                "    p3 = mw.box(0.5, 0.5, 0.5, material=m_tiny, name='p_blur').place('bottom', at=mw.Point(0.5, 0.2, 0.0))",
                "    p4 = mw.box(0.4, 0.4, 0.02, color='#887766', name='p_graze').place('bottom', at=mw.Point(-0.5, 0.2, 0.0)).turn(66, about='up').decal(mw.image('badge_chk'), on='front', at=(0.0, 0.0), size=0.25)",
                "    p5 = mw.box(0.4, 0.4, 0.4, color='#887766', name='p_off').place('bottom', at=mw.Point(0.0, 0.2, -0.5)).decal(mw.image('badge_chk'), on='front', at=(1.5, 0.0), size=0.2)",
                "    return mw.asset('bad_checks', p1, p2, p3, p4, p5, style='realistic')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none", quality="standard")
    assert report["ok"] is True
    warn_codes = {w["code"] for w in report["warnings"]}
    for expected in (
        "image_seam",
        "image_repeats",
        "image_lit",
        "image_blurry",
        "decal_off_surface",
        "decal_stretched",
    ):
        assert expected in warn_codes, f"Expected warning {expected!r}, got {sorted(warn_codes)}"


@pytest.mark.parametrize("style", ["flat", "toon", "painted", "realistic"])
def test_all_four_styles_image_and_decal_end_to_end(tmp_path: Path, style: str) -> None:
    tex_dir = tmp_path / "textures"
    wood_src = tmp_path / "wood.png"
    wood_src.write_bytes(_make_wood_png(128, 128))
    import_image(wood_src, name="w_tile", use="tile", size=0.8, source="test", to=tex_dir)

    badge_src = tmp_path / "badge.png"
    badge_src.write_bytes(_make_alpha_decal_png(64, 64))
    import_image(badge_src, name="b_decal", use="decal", size=0.25, source="test", to=tex_dir)

    script = tmp_path / "styled_box.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed=0):",
                "    mat = mw.material(mw.image('w_tile', size=0.8, kind='wood'), wear=0.2)",
                "    b = mw.box(0.6, 0.4, 0.4, material=mat, name='box').place('bottom', at=mw.ORIGIN).decal(mw.image('b_decal'), on='front', at=(0.0, 0.0), size=0.22, layer='paint')",
                "    return mw.asset('styled_box', b, budget=1000, style='realistic')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    report, _ = run_build(
        script,
        seed=0,
        out_dir=tmp_path / f"out_{style}",
        render="front left",
        style=style,
        quality="draft",
    )
    assert report["ok"] is True, f"style={style} failed: {report['errors']}"
    assert len(report["images"]) == 2
    glb = Path(report["files"]["glb"]).read_bytes()
    assert b"image/jpeg" in glb or b"image/png" in glb
    assert Path(report["files"]["png"]).is_file()


def test_examples_sea_chest_and_tea_tin_build_clean_and_deterministic(tmp_path: Path) -> None:
    # 1. sea_chest (realistic) deterministic GLB
    r1, _ = run_build(
        REPO_ROOT / "examples" / "sea_chest.py",
        seed=0,
        out_dir=tmp_path / "sc_a",
        render="none",
        quality="draft",
    )
    r2, _ = run_build(
        REPO_ROOT / "examples" / "sea_chest.py",
        seed=0,
        out_dir=tmp_path / "sc_b",
        render="none",
        quality="draft",
    )
    assert r1["ok"] is True and r1["warnings"] == []
    assert len(r1["images"]) == 3
    assert Path(r1["files"]["glb"]).read_bytes() == Path(r2["files"]["glb"]).read_bytes()

    # 1b. sea_chest (painted) builds cleanly with zero atlas_seam warnings on thin handles
    rp, _ = run_build(
        REPO_ROOT / "examples" / "sea_chest.py",
        seed=0,
        out_dir=tmp_path / "sc_painted",
        render="none",
        style="painted",
        quality="standard",
    )
    assert rp["ok"] is True and rp["warnings"] == []

    # 2. tea_tin (realistic & painted) clean + deterministic
    for style in ("realistic", "painted"):
        t1, _ = run_build(
            REPO_ROOT / "examples" / "tea_tin.py",
            seed=0,
            out_dir=tmp_path / f"tt_{style}_a",
            render="none",
            style=style,
            quality="standard",
        )
        t2, _ = run_build(
            REPO_ROOT / "examples" / "tea_tin.py",
            seed=0,
            out_dir=tmp_path / f"tt_{style}_b",
            render="none",
            style=style,
            quality="standard",
        )
        assert t1["ok"] is True and t1["warnings"] == []
        assert len(t1["images"]) == 1
        assert t1["images"][0]["name"] == "tea_label"
        assert Path(t1["files"]["glb"]).read_bytes() == Path(t2["files"]["glb"]).read_bytes()


def test_earlier_non_image_examples_unchanged_and_deterministic(tmp_path: Path) -> None:
    for example_name in ("barrel.py", "toolbox.py"):
        r1, _ = run_build(
            REPO_ROOT / "examples" / example_name,
            seed=0,
            out_dir=tmp_path / f"{example_name}_1",
            render="none",
            quality="draft",
        )
        r2, _ = run_build(
            REPO_ROOT / "examples" / example_name,
            seed=0,
            out_dir=tmp_path / f"{example_name}_2",
            render="none",
            quality="draft",
        )
        assert r1["ok"] is True and r1["warnings"] == []
        assert r1.get("images", []) == []
        assert Path(r1["files"]["glb"]).read_bytes() == Path(r2["files"]["glb"]).read_bytes()


def test_round2_painted_sea_chest_clean_and_toon_tea_tin_outline_scaled(tmp_path: Path) -> None:
    # Painted sea_chest builds with zero atlas_seam warnings on swept bail handles
    rep_p, _ = run_build(
        REPO_ROOT / "examples" / "sea_chest.py",
        seed=0,
        out_dir=tmp_path / "chest_painted",
        render="view",
        style="painted",
        quality="standard",
    )
    assert rep_p["ok"] is True
    assert rep_p["warnings"] == []
    assert rep_p["engine"] == mw.__version__

    # Small tea_tin in toon style gets proportional thin outline (~1.7 mm, not 12 mm halo) with zero warnings
    rep_t, _ = run_build(
        REPO_ROOT / "examples" / "tea_tin.py",
        seed=0,
        out_dir=tmp_path / "tea_toon",
        render="view",
        style="toon",
        quality="standard",
    )
    assert rep_t["ok"] is True
    assert rep_t["warnings"] == []
    assert 0.0010 <= rep_t["toon"]["outline_m"] <= 0.0030
    assert rep_t["engine"] == mw.__version__


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
@pytest.mark.parametrize(
    "example_name,style,expect_clearcoat",
    [
        ("sea_chest.py", "realistic", False),
        ("tea_tin.py", "realistic", True),
        ("tea_tin.py", "painted", False),
    ],
)
def test_godot_loads_image_examples_textured(
    tmp_path: Path, example_name: str, style: str, expect_clearcoat: bool
) -> None:
    out_dir = tmp_path / f"{example_name.removesuffix('.py')}_{style}"
    report, _ = run_build(
        REPO_ROOT / "examples" / example_name,
        seed=0,
        out_dir=out_dir,
        render="none",
        style=style,
        quality="standard",
    )
    assert report["ok"] is True
    assert report["warnings"] == []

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
    part_names = [p["name"] for p in report["parts"]]
    assert gd["meshes"] == part_names
    assert set(gd["textured_meshes"]) == set(part_names)
    assert set(gd["uv_meshes"]) == set(part_names)

    if style == "realistic":
        assert set(gd["normal_meshes"]) == set(part_names)
        assert set(gd["orm_meshes"]) == set(part_names)
    if expect_clearcoat:
        assert "KHR_materials_clearcoat" in gd["gltf_extensions_used"]

    expected_anims = [f"{j['node']}_open" for j in report.get("joints", [])]
    assert set(gd.get("animations", [])) == set(expected_anims)

    for key in ("min", "max"):
        for axis in range(3):
            assert abs(gd["aabb_m"][key][axis] - report["bounds_m"][key][axis]) <= 0.001
