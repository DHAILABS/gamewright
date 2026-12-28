"""Slice 10 toon style tests: cel ramp, outlines, glow/bloom, detail tags, checks, examples, and Godot."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
import sys
import zlib
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_BIN = shutil.which("godot")
GODOT_TOON_CHECK = REPO_ROOT / "tools" / "godot_toon_check.gd"
GODOT_TOON_RENDER = REPO_ROOT / "tools" / "godot_toon_render.gd"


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


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        s = line.strip()
        if s.startswith("{") and s.endswith("}"):
            return json.loads(s)
    raise AssertionError(f"No JSON line in Godot stdout:\n{stdout}")


def _decode_png_rgb(path: Path) -> tuple[int, int, bytes]:
    """Minimal stdlib PNG decoder supporting 8-bit RGB (type 2) and RGBA (type 6)."""
    raw = path.read_bytes()
    assert raw[:8] == b"\x89PNG\r\n\x1a\n"
    pos = 8
    width = height = color_type = 0
    idat = bytearray()
    while pos < len(raw):
        length = struct.unpack_from(">I", raw, pos)[0]
        ctype = raw[pos + 4 : pos + 8]
        chunk = raw[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            width, height, bit_depth, color_type = struct.unpack(">IIBB", chunk[:10])
            assert bit_depth == 8 and color_type in (2, 6), f"Unsupported PNG format: {bit_depth}/{color_type}"
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break
    bpp = 3 if color_type == 2 else 4
    stride = width * bpp
    decompressed = zlib.decompress(bytes(idat))
    out = bytearray(width * height * 3)
    prev = bytearray(stride)
    src = 0
    for y in range(height):
        flt = decompressed[src]
        src += 1
        row = bytearray(decompressed[src : src + stride])
        src += stride
        if flt == 1:
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 0xFF
        elif flt == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif flt == 3:
            for i in range(stride):
                a = row[i - bpp] if i >= bpp else 0
                b = prev[i]
                row[i] = (row[i] + ((a + b) >> 1)) & 0xFF
        elif flt == 4:
            for i in range(stride):
                a = row[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                row[i] = (row[i] + pr) & 0xFF
        elif flt != 0:
            raise AssertionError(f"Unsupported PNG filter {flt}")
        prev = row
        dst_off = y * width * 3
        if bpp == 3:
            out[dst_off : dst_off + width * 3] = row
        else:
            for x in range(width):
                out[dst_off + x * 3 : dst_off + x * 3 + 3] = row[x * 4 : x * 4 + 3]
    return width, height, bytes(out)


def test_toon_glow_outline_detail_python_api() -> None:
    t = mw.toon(bands=2, shadow="#2c3e5e", shadow_amount=0.4, rim=0.25, outline=0.015, outline_color="#111118")
    assert t.bands == 2
    assert t.shadow.hex == "#2c3e5e"
    assert t.shadow_amount == pytest.approx(0.4)
    assert t.rim == pytest.approx(0.25)
    assert t.outline == pytest.approx(0.015)
    assert t.outline_color.hex == "#111118"

    with pytest.raises(ValueError):
        mw.toon(bands=4)
    with pytest.raises(ValueError):
        mw.toon(outline=-0.01)

    m = mw.material("glazed_ceramic", tint="#ffcc66", glow="#ffcc66", glow_strength=2.2)
    assert m.glow is not None and m.glow.hex == "#ffcc66"
    assert m.glow_strength == pytest.approx(2.2)

    p = mw.box(0.4, 0.4, 0.4, color="#6688aa", name="b").detail("fine").outline(None).glow("#ffaa33", 2.0)
    g = mw.group("g", p).detail("mid").outline(0.02).glow("#ffaa33", 1.8)
    a = mw.asset("api_toon", g, style="toon", toon=t)
    assert a.triangles > 0

    with pytest.raises(ValueError):
        p.detail("ultra")
    with pytest.raises(ValueError):
        p.outline(-0.1)
    with pytest.raises(ValueError):
        p.glow("#ffffff", 0.0)


def test_mailbox_example_clean_in_toon_and_flat_with_fine_rivets(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "mailbox.py"

    # Toon (declared default): omits all 8 fine rivets and lists them in omitted_parts
    rep_toon, _ = run_build(script, seed=0, out_dir=tmp_path / "mb_toon", render="sheet")
    assert rep_toon["ok"] is True
    assert rep_toon["errors"] == []
    assert rep_toon["warnings"] == []
    assert rep_toon["style"] == "toon"
    assert rep_toon["toon"]["contract_version"] == 1
    assert rep_toon["toon"]["bands"] == 3
    assert rep_toon["toon"]["outline_triangles"] > 0
    assert Path(rep_toon["files"]["png"]).is_file()
    assert Path(rep_toon["files"]["sheet"]).is_file()

    omitted_names = [o["name"] for o in rep_toon["omitted_parts"]]
    assert len(omitted_names) == 8
    assert all(o["detail"] == "fine" and o["style"] == "toon" for o in rep_toon["omitted_parts"])
    toon_part_names = {p["name"] for p in rep_toon["parts"]}
    assert not any("rivet" in name for name in toon_part_names)

    # Check GLB toon extras contract + KHR_materials_unlit
    g = _read_glb_json(Path(rep_toon["files"]["glb"]))
    assert "KHR_materials_unlit" in g.get("extensionsUsed", [])
    assert any(
        m.get("extras", {}).get("meshwright", {}).get("toon", {}).get("outline") is True
        and "KHR_materials_unlit" in m.get("extensions", {})
        for m in g["materials"]
    )

    # Flat override via CLI: keeps all 8 fine rivets
    p_flat = _run_cli("build", str(script), "--style", "flat", "--out", str(tmp_path / "mb_flat"), "--render", "sheet")
    assert p_flat.returncode == 0, p_flat.stderr
    rep_flat = json.loads(p_flat.stdout)
    assert rep_flat["ok"] is True
    assert rep_flat["warnings"] == []
    flat_part_names = {p["name"] for p in rep_flat["parts"]}
    assert sum(1 for n in flat_part_names if "rivet" in n) == 8
    assert "omitted_parts" not in rep_flat


def test_toy_rocket_example_clean_in_toon_and_realistic_with_glow_and_mcp(tmp_path: Path) -> None:
    script = REPO_ROOT / "examples" / "toy_rocket.py"

    # 1. Toon style (default) + determinism check
    rep_t1, _ = run_build(script, seed=0, out_dir=tmp_path / "rk_toon1", render="sheet")
    rep_t2, _ = run_build(script, seed=0, out_dir=tmp_path / "rk_toon2", render="sheet")
    assert rep_t1["ok"] is True and rep_t1["warnings"] == []
    assert rep_t1["style"] == "toon"
    assert Path(rep_t1["files"]["glb"]).read_bytes() == Path(rep_t2["files"]["glb"]).read_bytes()
    assert Path(rep_t1["files"]["png"]).read_bytes() == Path(rep_t2["files"]["png"]).read_bytes()
    assert Path(rep_t1["files"]["sheet"]).read_bytes() == Path(rep_t2["files"]["sheet"]).read_bytes()

    g_toon = _read_glb_json(Path(rep_t1["files"]["glb"]))
    assert "KHR_materials_unlit" in g_toon["extensionsUsed"]
    assert "KHR_materials_emissive_strength" in g_toon["extensionsUsed"]
    em_mats = [m for m in g_toon["materials"] if "emissiveFactor" in m]
    assert len(em_mats) >= 1
    assert em_mats[0]["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"] == pytest.approx(2.8, abs=1e-3)

    # 2. Realistic style override via CLI (with glow + bloom + PBR atlas)
    p_real = _run_cli(
        "build",
        str(script),
        "--style",
        "realistic",
        "--quality",
        "draft",
        "--out",
        str(tmp_path / "rk_real"),
        "--render",
        "sheet",
    )
    assert p_real.returncode == 0, p_real.stderr
    rep_real = json.loads(p_real.stdout)
    assert rep_real["ok"] is True
    assert rep_real["warnings"] == []
    assert rep_real["style"] == "realistic"
    g_real = _read_glb_json(Path(rep_real["files"]["glb"]))
    assert "KHR_materials_emissive_strength" in g_real["extensionsUsed"]
    assert any("emissiveFactor" in m for m in g_real["materials"])

    # 3. MCP build with style="toon"
    mcp_res = mcp_build(
        script=str(script),
        out_dir=str(tmp_path / "rk_mcp"),
        render="view",
        style="toon",
    )
    mcp_rep = json.loads(mcp_res[0].text)
    assert mcp_rep["ok"] is True
    assert mcp_rep["style"] == "toon"
    assert len(mcp_res) == 2


def test_toon_checks_fire_via_python_on_bad_cases(tmp_path: Path) -> None:
    # 1. outline_gap: sub-pixel outline width leaves exposed silhouette pixels
    s_gap = tmp_path / "bad_outline_gap.py"
    s_gap.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    b = mw.box(1.0, 1.0, 1.0, color='#5588bb', name='thin_line_cube').outline(0.0001).place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('bad_gap', b, style='toon')\n",
        encoding="utf-8",
    )
    rep_gap, _ = run_build(s_gap, seed=0, out_dir=tmp_path / "out_gap", render="sheet")
    assert any(w["code"] == "outline_gap" and w.get("part") == "thin_line_cube" for w in rep_gap["warnings"])

    # 2. toon_banding: thin flat badge flush on shaded back face lands in 1 cel band across all views
    s_band = tmp_path / "bad_banding.py"
    s_band.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    base = mw.box(0.8, 0.8, 0.8, color='#446699', name='base').place('bottom', at=mw.ORIGIN)\n"
        "    badge = mw.box(0.3, 0.3, 0.0004, color='#dddddd', name='flat_badge').outline(None).place('front', at=base.at('back'))\n"
        "    return mw.asset('bad_band', base, badge, style='toon')\n",
        encoding="utf-8",
    )
    rep_band, _ = run_build(s_band, seed=0, out_dir=tmp_path / "out_band", render="sheet")
    assert any(w["code"] == "toon_banding" and w.get("part") == "flat_badge" for w in rep_band["warnings"])

    # 3. glow_unlit: glowing core hidden inside an opaque shell
    s_glow = tmp_path / "bad_glow.py"
    s_glow.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    shell = mw.box(0.8, 0.8, 0.8, color='#667788', name='shell').place('bottom', at=mw.ORIGIN)\n"
        "    core = mw.box(0.2, 0.2, 0.2, color='#ffaa33', name='hidden_bulb').glow('#ffaa33', 2.0).place('center', at=shell.at('center'))\n"
        "    return mw.asset('bad_glow', shell, core, style='toon')\n",
        encoding="utf-8",
    )
    rep_glow, _ = run_build(s_glow, seed=0, out_dir=tmp_path / "out_glow", render="sheet")
    assert any(w["code"] == "glow_unlit" and w.get("part") == "hidden_bulb" for w in rep_glow["warnings"])


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
@pytest.mark.parametrize("example_name,expect_emission", [("mailbox.py", False), ("toy_rocket.py", True)])
def test_godot_toon_extension_maps_materials_outlines_and_emission(
    tmp_path: Path, example_name: str, expect_emission: bool
) -> None:
    out_dir = tmp_path / example_name.removesuffix(".py")
    rep, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=out_dir, render="none")
    assert rep["ok"] is True
    assert rep["warnings"] == []

    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_TOON_CHECK), "--", rep["files"]["glb"]],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"Godot toon check failed:\n{proc.stdout}\n{proc.stderr}"
    gd = _parse_godot_json(proc.stdout)
    assert gd["ok"] is True
    assert gd["triangles"] == rep["triangles"]

    mats = gd["materials"]
    assert len(mats) >= 2
    outline_mats = [m for m in mats if m["name"] == "toon_outline"]
    surface_mats = [m for m in mats if m["name"] != "toon_outline"]
    assert len(outline_mats) == 1
    assert outline_mats[0]["is_unshaded"] is True
    assert outline_mats[0]["is_cull_back"] is True
    assert outline_mats[0]["toon_meta"]["outline"] is True
    assert int(outline_mats[0]["toon_meta"]["version"]) == 1

    for sm in surface_mats:
        assert sm["is_diffuse_toon"] is True, f"{sm['name']} missing DIFFUSE_TOON"
        assert sm["is_specular_toon"] is True, f"{sm['name']} missing SPECULAR_TOON"
        assert sm["is_cull_back"] is True, f"{sm['name']} not CULL_BACK"
        assert sm["rim_enabled"] is True, f"{sm['name']} missing rim"
        assert sm["backlight_enabled"] is True, f"{sm['name']} missing shadow backlight tint"
        assert int(sm["toon_meta"]["version"]) == 1

    if expect_emission:
        em_mats = [m for m in surface_mats if m["emission_enabled"]]
        assert len(em_mats) >= 1
        assert em_mats[0]["emission_energy"] > 1.5
        assert max(em_mats[0]["emission"]) > 0.8


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_toon_picture_match_silhouette_and_band_colours(tmp_path: Path) -> None:
    """Render toy_rocket in Godot 4 with MeshwrightToonExtension and compare silhouette IoU & band colours."""
    out_dir = tmp_path / "rk_match"
    rep, _ = run_build(REPO_ROOT / "examples" / "toy_rocket.py", seed=0, out_dir=out_dir, render="view")
    assert rep["ok"] is True
    assert rep["warnings"] == []

    bmin = ",".join(str(v) for v in rep["bounds_m"]["min"])
    bmax = ",".join(str(v) for v in rep["bounds_m"]["max"])
    gd_png = out_dir / "godot_view.png"
    proc = subprocess.run(
        [
            GODOT_BIN,
            "--rendering-method",
            "gl_compatibility",
            "--resolution",
            "64x64",
            "--script",
            str(GODOT_TOON_RENDER),
            "--",
            rep["files"]["glb"],
            str(gd_png),
            bmin,
            bmax,
        ],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    if proc.returncode != 0 or not gd_png.is_file():
        pytest.skip(f"Godot offscreen/compatibility rendering unavailable: {proc.stderr.strip()}")

    mw_w, mw_h, mw_rgb = _decode_png_rgb(Path(rep["files"]["png"]))
    gd_w, gd_h, gd_rgb = _decode_png_rgb(gd_png)
    assert (mw_w, mw_h) == (gd_w, gd_h) == (768, 768)

    # Flood-fill the neutral grey studio backdrop (including meshwright's soft neutral ground shadow)
    # from the image borders so foreground silhouette masks are exact in both images.
    from collections import deque

    mw_bg_mask = bytearray(mw_w * mw_h)
    q: deque[tuple[int, int]] = deque()
    for x in range(mw_w):
        for y in (0, mw_h - 1):
            mw_bg_mask[y * mw_w + x] = 1
            q.append((x, y))
    for y in range(mw_h):
        for x in (0, mw_w - 1):
            if not mw_bg_mask[y * mw_w + x]:
                mw_bg_mask[y * mw_w + x] = 1
                q.append((x, y))
    while q:
        x, y = q.popleft()
        for nx, ny in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)):
            if 0 <= nx < mw_w and 0 <= ny < mw_h:
                idx = ny * mw_w + nx
                if mw_bg_mask[idx]:
                    continue
                p = idx * 3
                r, g, b = mw_rgb[p], mw_rgb[p + 1], mw_rgb[p + 2]
                if (max(r, g, b) - min(r, g, b)) <= 8 and min(r, g, b) >= 150:
                    mw_bg_mask[idx] = 1
                    q.append((nx, ny))

    gd_bg = (gd_rgb[0], gd_rgb[1], gd_rgb[2])
    inter = 0
    union = 0
    # Split overlapping foreground pixels into 3 luminance quantiles (shadow/mid/lit bands)
    mw_lums: list[tuple[float, tuple[int, int, int], tuple[int, int, int]]] = []
    for y in range(mw_h):
        for x in range(mw_w):
            idx = y * mw_w + x
            i = idx * 3
            mpx = (mw_rgb[i], mw_rgb[i + 1], mw_rgb[i + 2])
            gpx = (gd_rgb[i], gd_rgb[i + 1], gd_rgb[i + 2])

            mw_fg = mw_bg_mask[idx] == 0
            gd_fg = max(abs(gpx[0] - gd_bg[0]), abs(gpx[1] - gd_bg[1]), abs(gpx[2] - gd_bg[2])) > 12

            if mw_fg or gd_fg:
                union += 1
                if mw_fg and gd_fg:
                    inter += 1
                    lum = 0.2126 * mpx[0] + 0.7152 * mpx[1] + 0.0722 * mpx[2]
                    mw_lums.append((lum, mpx, gpx))

    iou = inter / max(union, 1)
    assert iou >= 0.94, f"Godot vs meshwright silhouette IoU too low: {iou:.4f}"

    # Compare mean RGB colour across 3 luminance bands (shadow / midtone / lit)
    mw_lums.sort(key=lambda t: t[0])
    n = len(mw_lums)
    assert n > 1000
    for b_idx, (lo, hi) in enumerate([(0, n // 3), (n // 3, (2 * n) // 3), ((2 * n) // 3, n)]):
        sl = mw_lums[lo:hi]
        m_mean = [sum(t[1][c] for t in sl) / (len(sl) * 255.0) for c in range(3)]
        g_mean = [sum(t[2][c] for t in sl) / (len(sl) * 255.0) for c in range(3)]
        rms = (sum((m_mean[c] - g_mean[c]) ** 2 for c in range(3)) / 3.0) ** 0.5
        assert rms < 0.12, (
            f"Band {b_idx} colour mismatch: mw={[round(v, 3) for v in m_mean]} "
            f"vs gd={[round(v, 3) for v in g_mean]} (RMS={rms:.4f})"
        )


def test_toon_soft_cover_and_cover_shells_on_snowy_roof(tmp_path: Path) -> None:
    """Slice 7b × Slice 10: soft cover + sheltered bench + outlined cover shells in toon style + Godot."""
    script = tmp_path / "toon_snowy.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    pal = mw.palette({'wood': '#7a5436', 'shingle': '#4c392c', 'snow': '#eef3f8', 'stone': '#767b80'})\n"
        "    mat_wood = mw.material('oak', tint=pal.wood, wear=0.2, seed=seed)\n"
        "    post_l = mw.box(0.14, 1.4, 0.14, material=mat_wood, bevel=0.01, name='post_l').place('bottom', at=mw.Point(-0.6, 0.0, 0.0))\n"
        "    post_r = mw.box(0.14, 1.4, 0.14, material=mat_wood, bevel=0.01, name='post_r').place('bottom', at=mw.Point(0.6, 0.0, 0.0))\n"
        "    roof = mw.box(1.7, 0.14, 1.0, color=pal.shingle, bevel=0.015, name='roof').place('bottom', at=mw.Point(0.0, 1.4, 0.0)).cover(pal.snow, soft=0.2, shell=0.04, seed=seed)\n"
        "    bench = mw.box(0.7, 0.4, 0.35, material=mat_wood, bevel=0.01, name='bench').place('bottom', at=mw.Point(0.0, 0.0, 0.0)).cover(pal.snow, soft=0.25, seed=seed)\n"
        "    crate = mw.box(0.45, 0.45, 0.45, material=mat_wood, bevel=0.015, name='crate').place('bottom', at=mw.Point(1.25, 0.0, 0.0)).cover(pal.snow, soft=0.25, seed=seed)\n"
        "    return mw.asset('toon_snowy', post_l, post_r, roof, bench, crate, palette=pal, style='toon', budget=2400)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "snowy_toon"
    rep, _ = run_build(script, seed=0, out_dir=out_dir, render="sheet", style="toon")
    assert rep["ok"] is True, rep
    assert rep["style"] == "toon"
    assert rep["toon"]["outline_triangles"] > 0
    assert rep.get("cover_shells"), "expected cover_shells in toon report"
    shell_names = {c["part"] for c in rep["cover_shells"]}
    assert "roof_cover" in shell_names

    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_TOON_CHECK), "--", rep["files"]["glb"]],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot toon check failed:\n{proc.stdout}\n{proc.stderr}"
        gd = _parse_godot_json(proc.stdout)
        assert gd["ok"] is True
        assert gd["triangles"] == rep["triangles"]
        assert any(m["name"] == "toon_outline" and m["is_unshaded"] for m in gd["materials"])
        assert any(m["name"] == "toon_vertex_color" and m["is_diffuse_toon"] for m in gd["materials"])


def test_toon_rig_report_and_bones_overlay_on_strider(tmp_path: Path) -> None:
    """Slice 7b × Slice 10: rigged asset built with style='toon' keeps report['rig'] and bones overlay."""
    script = tmp_path / "toon_rigged.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    pal = mw.palette({'hull': '#4e6d7a', 'visor': '#d89228'})\n"
        "    pelvis = mw.bone('pelvis', (0, 0.4, 0), (0, 0.8, 0))\n"
        "    head = mw.bone('head', (0, 0.8, 0), (0, 1.2, 0), parent=pelvis)\n"
        "    skel = mw.skeleton('bot_rig', pelvis, head, root=pelvis)\n"
        "    body = mw.box(0.42, 0.75, 0.36, color=pal.hull, bevel=0.03, name='body').place('bottom', at=mw.ORIGIN).on(pelvis)\n"
        "    helm = mw.box(0.32, 0.36, 0.32, color=pal.visor, bevel=0.03, name='helm').place('bottom', at=body.at('top')).on(head)\n"
        "    nod = mw.clip('nod', 1.0, {0.0: mw.pose(), 0.5: mw.pose(head=('right', 15.0))}, loop=True)\n"
        "    return mw.asset('toon_rigged', skel, body, helm, clips=[nod], palette=pal, style='toon', budget=1200)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "rigged_toon"
    rep, _ = run_build(script, seed=0, out_dir=out_dir, render="sheet", style="toon")
    assert rep["ok"] is True, rep
    assert rep["style"] == "toon"
    assert rep.get("rig") is not None
    assert rep["rig"]["skeletons"][0]["bones"] == ["pelvis", "head"]
    assert rep["rig"]["clips"][0]["clip"] == "nod"
    assert Path(rep["files"]["sheet"]).is_file()


def test_toon_lineup_views_front_front_left_and_top(tmp_path: Path) -> None:
    """Slice 7b × Slice 10: --seeds lineups with front, front left, and top views render in toon style."""
    for lv in ("front", "front left", "top"):
        out_dir = tmp_path / f"lu_{lv.replace(' ', '_')}"
        rep, _ = run_build(
            REPO_ROOT / "examples" / "toy_rocket.py",
            seeds=[0, 1],
            out_dir=out_dir,
            render="sheet",
            style="toon",
            lineup_view=lv,
        )
        assert rep["ok"] is True, rep
        lu_path = Path(rep["files"]["lineup"])
        assert lu_path.is_file()
        w, h, rgb = _decode_png_rgb(lu_path)
        assert (w, h) == (1024, 556)
        # Verify toon outline ink pixels are present in the lineup image
        ink_px = sum(
            1
            for i in range(0, len(rgb), 3)
            if rgb[i] < 45 and rgb[i + 1] < 45 and rgb[i + 2] < 55
        )
        assert ink_px > 100, f"expected toon outline pixels in {lv} lineup, got {ink_px}"


def test_toon_glass_liquid_and_cutout_with_godot(tmp_path: Path) -> None:
    """Slice 11 × Slice 10: glass, liquid, lacquer, and alpha cutout in toon style + Godot check."""
    script = tmp_path / "toon_optics.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    pal = mw.palette({'oak': '#7a5436', 'glass_tint': '#d2ebf4', 'ruby': '#cc2233', 'jade': '#22b866', 'brass': '#d6aa48'})\n"
        "    mat_wood = mw.material('oak', tint=pal.oak, coating='lacquer', wear=0.05, seed=seed)\n"
        "    mat_glass = mw.material('glass', tint=pal.glass_tint, clarity=0.90, seed=seed)\n"
        "    mat_ruby = mw.material('liquid', tint=pal.ruby, clarity=0.72, seed=seed)\n"
        "    mat_grille = mw.material('brass', tint=pal.brass, cutout='grille', scale=2.2, seed=seed)\n"
        "    mat_jade = mw.material('glazed_ceramic', tint=pal.jade, seed=seed)\n"
        "    tray = mw.box(0.80, 0.04, 0.40, material=mat_wood, bevel=0.008, name='tray').place('bottom', at=mw.ORIGIN)\n"
        "    ty = tray.at('top').y\n"
        "    jar = mw.cylinder(0.11, 0.34, sides=18, material=mat_glass, name='jar').place('bottom', at=mw.Point(-0.20, ty, 0.0))\n"
        "    liq = mw.cylinder(0.08, 0.22, sides=18, material=mat_ruby, name='ruby_liquid').place('bottom', at=mw.Point(-0.20, ty + 0.02, 0.0))\n"
        "    grille = mw.box(0.28, 0.28, 0.008, material=mat_grille, name='grille').place('bottom', at=mw.Point(0.20, ty, 0.08))\n"
        "    back = mw.box(0.24, 0.24, 0.04, material=mat_jade, bevel=0.008, name='jade_back').place('bottom', at=mw.Point(0.20, ty, -0.04))\n"
        "    return mw.asset('toon_optics', tray, jar, liq, grille, back, palette=pal, style='toon', budget=2400)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "optics_toon"
    rep, _ = run_build(script, seed=0, out_dir=out_dir, render="sheet", style="toon")
    assert rep["ok"] is True, rep
    assert rep["style"] == "toon"
    assert rep["toon"]["outline_triangles"] > 0

    w, h, rgb = _decode_png_rgb(Path(rep["files"]["png"]))
    red_px = sum(1 for i in range(0, len(rgb), 3) if rgb[i] > 120 and rgb[i] > rgb[i + 1] + 40 and rgb[i] > rgb[i + 2] + 30)
    green_px = sum(1 for i in range(0, len(rgb), 3) if rgb[i + 1] > 100 and rgb[i + 1] > rgb[i] + 30 and rgb[i + 1] > rgb[i + 2] + 20)
    assert red_px > 200, f"expected ruby liquid readable through toon glass, got {red_px} red px"
    assert green_px > 100, f"expected jade backing readable through toon cutout grille holes, got {green_px} green px"

    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_TOON_CHECK), "--", rep["files"]["glb"]],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot toon optics check failed:\n{proc.stdout}\n{proc.stderr}"
        gd = _parse_godot_json(proc.stdout)
        assert gd["ok"] is True
        assert gd["triangles"] == rep["triangles"]
        assert any(m["name"].startswith("toon_outline_cutout_") and m["is_unshaded"] for m in gd["materials"])


def test_toon_slice8b_blacking_deposits_mortarless_brick_and_glow(tmp_path: Path) -> None:
    """Slice 8b × Slice 10: blacking, mw.near deposits, brick(mortar=False), and glow in toon + Godot."""
    script = tmp_path / "toon_8b.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    pal = mw.palette({'iron_dark': '#34363a', 'plaster': '#eae3d6', 'brick': '#9b4c38', 'amber': '#ffaa33'})\n"
        "    hearth = mw.box(0.95, 0.06, 0.45, material=mw.material('brick', tint=pal.brick, mortar=False, seed=seed), bevel=0.008, name='hearth').place('bottom', at=mw.ORIGIN)\n"
        "    hy = hearth.at('top').y\n"
        "    mat_blacked = mw.material('cast_iron', coating='blacking', wear=0.15, glow=pal.amber, glow_strength=2.4, seed=seed)\n"
        "    door = mw.box(0.24, 0.24, 0.06, material=mat_blacked, bevel=0.006, name='door').place('bottom', at=mw.Point(-0.22, hy, 0.12))\n"
        "    mat_auto = mw.material('cast_iron', tint=pal.iron_dark, wear=0.45, seed=seed)\n"
        "    trim = mw.box(0.22, 0.22, 0.06, material=mat_auto, bevel=0.006, name='auto_blacked').place('bottom', at=mw.Point(0.26, hy, 0.12))\n"
        "    soot = mw.near(door, 'soot', radius=0.26, amount=1.0, above=0.32)\n"
        "    mat_wall = mw.material('plaster', tint=pal.plaster, deposits=[soot], seed=seed)\n"
        "    wall = mw.box(0.90, 0.65, 0.08, material=mat_wall, bevel=0.008, name='back_wall').place('bottom', at=mw.Point(0.0, hy, 0.04))\n"
        "    mat_glow_dep = mw.material('plaster', tint=pal.plaster, deposits=[soot], glow=pal.amber, glow_strength=2.2, seed=seed)\n"
        "    plaque = mw.box(0.18, 0.14, 0.04, material=mat_glow_dep, bevel=0.005, name='glow_plaque').place('bottom', at=mw.Point(-0.22, hy + 0.28, 0.10))\n"
        "    return mw.asset('toon_8b', hearth, wall, door, trim, plaque, palette=pal, style='toon', budget=3600)\n",
        encoding="utf-8",
    )
    out_dir = tmp_path / "toon_8b_out"
    rep, _ = run_build(script, seed=0, out_dir=out_dir, render="sheet", style="toon")
    assert rep["ok"] is True, rep
    assert rep["style"] == "toon"
    assert rep["warnings"] == [], rep["warnings"]
    assert any(n["code"] == "metal_tint_blacking" for n in rep.get("notes", [])), rep.get("notes")
    assert rep["toon"]["outline_triangles"] > 0

    w, h, rgb = _decode_png_rgb(Path(rep["files"]["png"]))
    amber_px = sum(1 for i in range(0, len(rgb), 3) if rgb[i] > 180 and rgb[i + 1] > 110 and rgb[i] > rgb[i + 2] + 60)
    assert amber_px > 200, f"expected glowing amber pixels on blacked/deposited parts, got {amber_px}"

    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_TOON_CHECK), "--", rep["files"]["glb"]],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot toon 8b check failed:\n{proc.stdout}\n{proc.stderr}"
        gd = _parse_godot_json(proc.stdout)
        assert gd["ok"] is True
        emissive_mats = [m for m in gd["materials"] if m["emission_enabled"]]
        assert len(emissive_mats) >= 2, f"expected emission enabled on both blacked & deposited glowing parts: {gd['materials']}"
