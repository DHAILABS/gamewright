"""Tests for Slice 18: style="neutral", masks, materials tile, Section 3 fault fixes, and village_well."""

from __future__ import annotations

import json
import math
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright.cli import main as cli_main
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent
VILLAGE_WELL_SCRIPT = REPO_ROOT / "examples" / "village_well.py"
GODOT_NEUTRAL_SCRIPT = REPO_ROOT / "tools" / "godot_neutral_check.gd"
GODOT_CHECK_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"


def _png_size(path: Path) -> tuple[int, int]:
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    return struct.unpack(">II", data[16:24])


def _parse_glb(path: Path) -> tuple[dict, bytes]:
    data = path.read_bytes()
    assert data[:4] == b"glTF"
    json_len = struct.unpack_from("<I", data, 12)[0]
    assert data[16:20] == b"JSON"
    gltf = json.loads(data[20 : 20 + json_len].decode("utf-8"))
    bin_off = 20 + json_len
    bin_len = struct.unpack_from("<I", data, bin_off)[0]
    assert data[bin_off + 4 : bin_off + 8] == b"BIN\x00"
    bin_blob = data[bin_off + 8 : bin_off + 8 + bin_len]
    return gltf, bin_blob


def _read_accessor(gltf: dict, bin_blob: bytes, acc_idx: int) -> list:
    acc = gltf["accessors"][acc_idx]
    bv = gltf["bufferViews"][acc["bufferView"]]
    offset = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    count = acc["count"]
    comps = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[acc["type"]]
    fmt_char = {5121: "B", 5123: "H", 5125: "I", 5126: "f"}[acc["componentType"]]
    n = count * comps
    return list(struct.unpack_from(f"<{n}{fmt_char}", bin_blob, offset))


def _linear_to_srgb_u8(c: float) -> int:
    c = max(0.0, min(1.0, c))
    s = c * 12.92 if c <= 0.0031308 else 1.055 * (c ** (1.0 / 2.4)) - 0.055
    return int(round(max(0.0, min(1.0, s)) * 255.0))


def _bcf_to_hex(bcf: list[float]) -> str:
    return f"#{_linear_to_srgb_u8(bcf[0]):02x}{_linear_to_srgb_u8(bcf[1]):02x}{_linear_to_srgb_u8(bcf[2]):02x}"


def _extract_mesh_triangles(gltf: dict, bin_blob: bytes, mesh: dict) -> tuple[list, list, list]:
    """Return canonical sorted per-triangle (positions, normals) and raw (pos, nrm, idx) for a mesh."""
    prim = mesh["primitives"][0]
    pos = _read_accessor(gltf, bin_blob, prim["attributes"]["POSITION"])
    nrm = _read_accessor(gltf, bin_blob, prim["attributes"]["NORMAL"])
    idx = _read_accessor(gltf, bin_blob, prim["indices"])
    return pos, nrm, idx


def _extract_animations(gltf: dict, bin_blob: bytes) -> list[dict]:
    out = []
    for anim in gltf.get("animations", []):
        samplers = []
        for s in anim.get("samplers", []):
            samplers.append(
                {
                    "interpolation": s.get("interpolation"),
                    "input": _read_accessor(gltf, bin_blob, s["input"]),
                    "output": _read_accessor(gltf, bin_blob, s["output"]),
                }
            )
        out.append(
            {
                "name": anim.get("name"),
                "channels": anim.get("channels", []),
                "samplers": samplers,
            }
        )
    return out


def test_village_well_neutral_and_painted_geometry_buffers_identical(tmp_path: Path) -> None:
    out_neutral = tmp_path / "well_neutral"
    out_painted = tmp_path / "well_painted"
    out_flat = tmp_path / "well_flat"

    assert cli_main(["build", str(VILLAGE_WELL_SCRIPT), "--out", str(out_neutral)]) == 0
    assert (
        cli_main(["build", str(VILLAGE_WELL_SCRIPT), "--style", "painted", "--out", str(out_painted)])
        == 0
    )
    assert (
        cli_main(["build", str(VILLAGE_WELL_SCRIPT), "--style", "flat", "--out", str(out_flat)]) == 0
    )

    rep_n = json.loads((out_neutral / "report.json").read_text())
    rep_p = json.loads((out_painted / "report.json").read_text())

    assert rep_n["ok"] is True
    assert rep_n["errors"] == []
    assert rep_n["warnings"] == []
    assert rep_n["style"] == "neutral"
    assert rep_n["texture_bytes"] == 0
    assert rep_n["textures"] == []
    assert rep_n["masks"] == ["wear", "cover"]

    assert rep_p["ok"] is True
    assert rep_p["errors"] == []
    assert rep_p["warnings"] == []
    assert rep_p["style"] == "painted"
    assert rep_p["triangles"] == rep_n["triangles"]
    assert rep_p["joints"] == rep_n["joints"]
    assert rep_p["sockets"] == rep_n["sockets"]

    jn, bn = _parse_glb(out_neutral / "village_well.glb")
    jp, bp = _parse_glb(out_painted / "village_well.glb")
    jf, bf = _parse_glb(out_flat / "village_well.glb")

    # Node hierarchy, sockets, joints, and animations match identically
    assert [n.get("name") for n in jn["nodes"]] == [n.get("name") for n in jp["nodes"]]
    for nn, np_ in zip(jn["nodes"], jp["nodes"], strict=True):
        assert nn.get("translation") == np_.get("translation")
        assert nn.get("rotation") == np_.get("rotation")
        assert nn.get("children") == np_.get("children")
    assert _extract_animations(jn, bn) == _extract_animations(jp, bp)

    # Compare binary POSITION, NORMAL, and index buffers for every single mesh!
    assert len(jn["meshes"]) == len(jp["meshes"]) == len(jf["meshes"])
    for mn, mp, mf in zip(jn["meshes"], jp["meshes"], jf["meshes"], strict=True):
        assert mn["name"] == mp["name"] == mf["name"]
        pos_n, nrm_n, idx_n = _extract_mesh_triangles(jn, bn, mn)
        pos_p, nrm_p, idx_p = _extract_mesh_triangles(jp, bp, mp)
        assert len(idx_n) == len(idx_p), f"index count differs on {mn['name']}"

        # Compare triangle-by-triangle positions and normals (independent of vertex deduplication
        # caused by packed atlas UVs splitting seams in painted mode)
        assert len(idx_n) % 3 == 0
        for ti in range(0, len(idx_n), 3):
            for k in range(3):
                vn = idx_n[ti + k]
                vp = idx_p[ti + k]
                assert pos_n[vn * 3 : vn * 3 + 3] == pos_p[vp * 3 : vp * 3 + 3], (
                    f"POSITION differs on {mn['name']} tri {ti // 3} v {k}"
                )
                assert nrm_n[vn * 3 : vn * 3 + 3] == nrm_p[vp * 3 : vp * 3 + 3], (
                    f"NORMAL differs on {mn['name']} tri {ti // 3} v {k}"
                )

        # World-scale TEXCOORD_0 in neutral matches world-scale TEXCOORD_0 in flat!
        # (Flat splits soft-covered faces into separate primitives, so check union of all flat primitives.)
        uv_n = _read_accessor(jn, bn, mn["primitives"][0]["attributes"]["TEXCOORD_0"])
        flat_uvs_by_tri: dict[tuple[float, ...], list[float]] = {}
        flat_tri_count = 0
        for pf in mf["primitives"]:
            f_pos = _read_accessor(jf, bf, pf["attributes"]["POSITION"])
            f_uv = _read_accessor(jf, bf, pf["attributes"]["TEXCOORD_0"])
            f_idx = _read_accessor(jf, bf, pf["indices"])
            flat_tri_count += len(f_idx) // 3
            for ti in range(0, len(f_idx), 3):
                key = tuple(
                    round(c, 5)
                    for k in range(3)
                    for c in f_pos[f_idx[ti + k] * 3 : f_idx[ti + k] * 3 + 3]
                )
                flat_uvs_by_tri[key] = [
                    c for k in range(3) for c in f_uv[f_idx[ti + k] * 2 : f_idx[ti + k] * 2 + 2]
                ]
        assert len(idx_n) // 3 == flat_tri_count
        for ti in range(0, len(idx_n), 3):
            key = tuple(
                round(c, 5)
                for k in range(3)
                for c in pos_n[idx_n[ti + k] * 3 : idx_n[ti + k] * 3 + 3]
            )
            got_uv = [
                c for k in range(3) for c in uv_n[idx_n[ti + k] * 2 : idx_n[ti + k] * 2 + 2]
            ]
            assert got_uv == flat_uvs_by_tri[key], (
                f"world-scale TEXCOORD_0 differs vs flat on {mn['name']}"
            )

        # Painted UVs are packed into [0, 1]^2 atlas space
        uv_p = _read_accessor(jp, bp, mp["primitives"][0]["attributes"]["TEXCOORD_0"])
        assert all(-1e-4 <= v <= 1.0001 for v in uv_p)


def test_village_well_neutral_materials_exact_tints_and_extras(tmp_path: Path) -> None:
    out_dir = tmp_path / "well"
    assert cli_main(["build", str(VILLAGE_WELL_SCRIPT), "--out", str(out_dir)]) == 0
    jn, _ = _parse_glb(out_dir / "village_well.glb")

    assert "images" not in jn
    assert "textures" not in jn
    assert "samplers" not in jn
    assert "extensionsUsed" not in jn

    expected = {
        "cap_stone": ("#7f796f", "granite", None, 0.80, 0.0),
        "stone": ("#6e6960", "granite", None, 0.80, 0.0),
        "water": ("#2b4d5e", "glazed_ceramic", None, 0.18, 0.0),
        "oak": ("#6b492e", "oak", None, 0.66, 0.0),
        "shingle": ("#523b2b", "weathered_wood", None, 0.85, 0.0),
        "iron": ("#383b40", "cast_iron", "blacking", 0.50, 0.25),
        "rope": ("#b59a6e", "burlap", None, 0.94, 0.0),
    }

    mats = jn["materials"]
    assert len(mats) == len(expected)
    by_name = {m["name"]: m for m in mats}
    assert set(by_name.keys()) == set(expected.keys())

    for name, (hex_col, base, coating, rough, metal) in expected.items():
        m = by_name[name]
        pbr = m["pbrMetallicRoughness"]
        assert _bcf_to_hex(pbr["baseColorFactor"]) == hex_col
        assert math.isclose(pbr["roughnessFactor"], rough, abs_tol=1e-4)
        assert math.isclose(pbr["metallicFactor"], metal, abs_tol=1e-4)
        ext = m["extras"]["meshwright"]
        assert ext == {"name": name, "base": base, "coating": coating, "tint": hex_col}

    # Extras on asset and root node carry style & mask channel map
    expected_extras = {"meshwright": {"style": "neutral", "masks": {"r": "wear", "g": "cover"}}}
    assert jn["asset"]["extras"] == expected_extras
    assert jn["nodes"][0]["extras"] == expected_extras

    # Sheet for jointed well is 2560x1024 (5 cols x 2 rows)
    assert _png_size(out_dir / "village_well_sheet.png") == (2560, 1024)


def test_neutral_strips_visuals_without_masks_and_keeps_cover_shell(tmp_path: Path) -> None:
    script = tmp_path / "strip_test.py"
    script.write_text(
        """
import meshwright as mw

def build(seed=0):
    pal = mw.palette({"stone": "#6e6960", "snow": "#eef2f6"})
    mat = mw.material(
        "granite",
        name="custom_granite",
        tint=pal.stone,
        wear=0.6,
        grime=0.5,
        seed=seed,
    )
    a = (
        mw.box(0.6, 0.6, 0.6, bevel=0.02, material=mat, name="rock_soft")
        .gradient("#444038", "#908b82", along="up")
        .cover(pal.snow, facing="up", within=45, amount=0.7, soft=0.2, grain=0.1, seed=1)
        .place("bottom", at=mw.Point(-0.4, 0.0, 0.0))
    )
    b = (
        mw.box(0.6, 0.6, 0.6, bevel=0.02, material=mat, name="rock_shell")
        .cover(pal.snow, facing="up", within=45, amount=0.8, shell=0.04, grain=0.1, seed=2)
        .place("bottom", at=mw.Point(0.4, 0.0, 0.0))
    )
    return mw.asset("strip_test", a, b, budget=4000, palette=pal, style="neutral")
""",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out"
    assert cli_main(["build", str(script), "--out", str(out_dir)]) == 0
    gltf, _ = _parse_glb(out_dir / "strip_test.glb")

    assert "images" not in gltf
    assert "textures" not in gltf
    assert "extensionsUsed" not in gltf
    # Shell cover mesh exists alongside the two rock meshes
    mesh_names = [m["name"] for m in gltf["meshes"]]
    assert any("cover" in n for n in mesh_names), f"expected cover shell in {mesh_names}"
    # No COLOR_0 anywhere since masks were not requested
    for m in gltf["meshes"]:
        for prim in m["primitives"]:
            assert "COLOR_0" not in prim["attributes"]
    # Explicit material name is honoured
    mat_names = {m["name"] for m in gltf["materials"]}
    assert "custom_granite" in mat_names


def test_neutral_masks_four_channels_order_and_validation(tmp_path: Path) -> None:
    box = mw.box(0.5, 0.5, 0.5, color="#6e6960", name="b").place("bottom", at=mw.ORIGIN)
    with pytest.raises(ValueError):
        mw.asset("bad_mask", box, style="neutral", masks=["bogus"])
    with pytest.raises(ValueError):
        mw.asset("dup_mask", box, style="neutral", masks=["wear", "wear"])
    with pytest.raises(ValueError):
        mw.asset(
            "too_many",
            box,
            style="neutral",
            masks=["wear", "cover", "grime", "gradient", "extra"],
        )

    script = tmp_path / "four_masks.py"
    script.write_text(
        """
import meshwright as mw

def build(seed=0):
    pal = mw.palette({"stone": "#6e6960", "moss": "#4f6642"})
    mat = mw.material("granite", tint=pal.stone, wear=0.7, grime=0.7, seed=seed)
    b = (
        mw.box(0.8, 0.8, 0.8, bevel=0.03, material=mat, name="monolith")
        .gradient("#303030", "#c0c0c0", along="up")
        .cover(pal.moss, facing="up", within=45, amount=0.8, soft=0.2, grain=0.1, seed=3)
        .place("bottom", at=mw.ORIGIN)
    )
    return mw.asset(
        "four_masks",
        b,
        budget=2000,
        palette=pal,
        style="neutral",
        masks=["gradient", "grime", "cover", "wear"],
    )
""",
        encoding="utf-8",
    )
    out_dir = tmp_path / "out_4"
    assert cli_main(["build", str(script), "--out", str(out_dir)]) == 0
    rep = json.loads((out_dir / "report.json").read_text())
    assert rep["masks"] == ["gradient", "grime", "cover", "wear"]

    gltf, bin_blob = _parse_glb(out_dir / "four_masks.glb")
    assert gltf["asset"]["extras"]["meshwright"]["masks"] == {
        "r": "gradient",
        "g": "grime",
        "b": "cover",
        "a": "wear",
    }
    cols = _read_accessor(gltf, bin_blob, gltf["meshes"][0]["primitives"][0]["attributes"]["COLOR_0"])
    mins = [1.0] * 4
    maxs = [0.0] * 4
    for i in range(0, len(cols), 4):
        for k in range(4):
            mins[k] = min(mins[k], cols[i + k])
            maxs[k] = max(maxs[k], cols[i + k])
    # R = gradient spans 0..1, B = cover spans 0..>0.5, G = grime > 0.15, A = wear > 0.15
    assert mins[0] < 0.05 and maxs[0] > 0.95
    assert maxs[1] > 0.15
    assert mins[2] < 0.05 and maxs[2] > 0.5
    assert maxs[3] > 0.15


def test_neutral_rigged_skinned_clips_match_painted(tmp_path: Path) -> None:
    script = tmp_path / "rigged_prop.py"
    script.write_text(
        """
import meshwright as mw

def build(seed=0):
    pal = mw.palette({"oak": "#6b492e", "iron": "#383b40"})
    mat_oak = mw.material("oak", tint=pal.oak, wear=0.3, seed=seed)
    mat_iron = mw.material("cast_iron", coating="blacking", coating_tint=pal.iron, seed=seed)

    base = mw.bone("base", mw.Point(0, 0, 0), mw.Point(0, 0.5, 0))
    arm = mw.bone("arm", mw.Point(0, 0.5, 0), mw.Point(0, 1.0, 0), parent=base)
    skel = mw.skeleton("root", base, arm, root=base)
    post = (
        mw.cylinder(0.10, 0.55, sides=12, material=mat_oak, name="post")
        .place("bottom", at=mw.ORIGIN)
        .on(base)
    )
    lever = (
        mw.box(0.12, 0.50, 0.12, bevel=0.01, material=mat_iron, name="lever")
        .place("bottom", at=mw.Point(0, 0.50, 0))
        .on(arm)
    )
    wave = mw.clip(
        "wave",
        0.8,
        {
            0.0: mw.pose(arm=("front", 0.0)),
            0.4: mw.pose(arm=("front", 25.0)),
            0.8: mw.pose(arm=("front", 0.0)),
        },
        loop=True,
    )

    return mw.asset(
        "rigged_prop",
        skel,
        post,
        lever,
        clips=[wave],
        budget=1500,
        palette=pal,
        style="neutral",
    )
""",
        encoding="utf-8",
    )
    out_n = tmp_path / "rig_n"
    out_p = tmp_path / "rig_p"
    assert cli_main(["build", str(script), "--out", str(out_n)]) == 0
    assert cli_main(["build", str(script), "--style", "painted", "--out", str(out_p)]) == 0

    jn, bn = _parse_glb(out_n / "rigged_prop.glb")
    jp, bp = _parse_glb(out_p / "rigged_prop.glb")

    assert "skins" in jn and len(jn["skins"]) == len(jp["skins"]) == 1
    assert jn["skins"][0]["joints"] == jp["skins"][0]["joints"]
    assert _extract_animations(jn, bn) == _extract_animations(jp, bp)
    assert len(jn["meshes"]) == len(jp["meshes"]) == 1
    assert len(jn["meshes"][0]["primitives"]) == 2  # oak + iron material slots
    assert len(jp["meshes"][0]["primitives"]) == 1  # single painted atlas

    def _skinned_tris(gltf: dict, blob: bytes, mesh: dict) -> list[tuple]:
        tris = []
        for prim in mesh["primitives"]:
            idx = _read_accessor(gltf, blob, prim["indices"])
            pos = _read_accessor(gltf, blob, prim["attributes"]["POSITION"])
            nrm = _read_accessor(gltf, blob, prim["attributes"]["NORMAL"])
            jnt = _read_accessor(gltf, blob, prim["attributes"]["JOINTS_0"])
            wgt = _read_accessor(gltf, blob, prim["attributes"]["WEIGHTS_0"])
            for ti in range(0, len(idx), 3):
                verts = []
                for k in range(3):
                    v = idx[ti + k]
                    verts.append(
                        (
                            tuple(pos[v * 3 : v * 3 + 3]),
                            tuple(nrm[v * 3 : v * 3 + 3]),
                            tuple(jnt[v * 4 : v * 4 + 4]),
                            tuple(wgt[v * 4 : v * 4 + 4]),
                        )
                    )
                tris.append(tuple(verts))
        return tris

    assert _skinned_tris(jn, bn, jn["meshes"][0]) == _skinned_tris(jp, bp, jp["meshes"][0])


def test_neutral_materials_tile_mcp_and_seed_lineup(tmp_path: Path) -> None:
    out_mats = tmp_path / "mats"
    assert cli_main(["build", str(VILLAGE_WELL_SCRIPT), "--render", "materials", "--out", str(out_mats)]) == 0
    assert _png_size(out_mats / "village_well.png") == (1024, 1024)

    # Seed lineup in neutral
    out_seeds = tmp_path / "seeds"
    assert (
        cli_main(["build", str(VILLAGE_WELL_SCRIPT), "--seeds", "0,1", "--out", str(out_seeds)])
        == 0
    )
    assert (out_seeds / "village_well_lineup.png").is_file()

    # MCP build with style="neutral"
    mcp_blocks = mcp_build(
        script=str(VILLAGE_WELL_SCRIPT),
        style="neutral",
        render="materials",
        out_dir=str(tmp_path / "mcp_well"),
    )
    assert len(mcp_blocks) == 2
    mcp_res = json.loads(mcp_blocks[0].text)
    assert mcp_res["ok"] is True
    assert mcp_res["style"] == "neutral"
    assert mcp_res["texture_bytes"] == 0
    assert len(mcp_res["materials"]) == 7
    assert mcp_res["masks"] == ["wear", "cover"]


def test_fault_band_after_displace_and_detail_on_walled_lathe_and_loft(tmp_path: Path) -> None:
    # Fault 1: part.band(...) after displace()
    barrel = (
        mw.lathe([(0.24, 0.0), (0.30, 0.42), (0.24, 0.84)], sides=12, color="#7b5431", name="barrel")
        .place("bottom", at=mw.Point(0.25, 0.0, -0.10))
        .displace(0.012, scale=0.18, seed=1)
    )
    hoop = barrel.band(0.36, 0.46, thickness=0.014, color="#383b40", name="hoop")
    asset_band = mw.asset("displaced_band", barrel, hoop, budget=1000, style="neutral")
    assert asset_band is not None

    # Fault 2: detail="medium" reaches walled lathe (both bare and displaced) and loft(sides=None)
    script = tmp_path / "detail_check.py"
    script.write_text(
        """
import meshwright as mw

def build(seed=0):
    ring_bare = (
        mw.lathe([(0.40, 0.0), (0.42, 0.60)], wall=0.06, color="#6e6960", name="ring_bare")
        .place("bottom", at=mw.Point(-0.6, 0.0, 0.0))
    )
    ring_disp = (
        mw.lathe([(0.40, 0.0), (0.42, 0.60)], wall=0.06, color="#6e6960", name="ring_disp")
        .displace(0.01, scale=0.2, seed=2)
        .place("bottom", at=mw.Point(0.6, 0.0, 0.0))
    )
    post = mw.loft(
        [
            mw.section(mw.Point(0.0, 0.0, 0.8), 0.30, 0.30, round=1.0),
            mw.section(mw.Point(0.0, 0.6, 0.8), 0.22, 0.22, round=1.0),
        ],
        color="#6b492e",
        name="loft_post",
    )
    return mw.asset("detail_check", ring_bare, ring_disp, post, budget=4000, detail="medium", style="neutral")
""",
        encoding="utf-8",
    )
    out_dir = tmp_path / "detail_out"
    assert cli_main(["build", str(script), "--out", str(out_dir)]) == 0
    rep = json.loads((out_dir / "report.json").read_text())
    tris = {p["name"]: p["triangles"] for p in rep["parts"]}
    # 24 sides * 8 tris per segment = 192 tris (vs legacy 8 sides = 64 tris)
    assert tris["ring_bare"] == 192
    assert tris["ring_disp"] == 192
    # Loft with sides=None also upgrades from 8 sides to 24 sides
    assert tris["loft_post"] >= 88


@pytest.mark.skipif(shutil.which("godot") is None, reason="godot binary not installed")
def test_godot_neutral_well_loads_exact_tints_extras_and_masks(tmp_path: Path) -> None:
    out_dir = tmp_path / "godot_well"
    assert cli_main(["build", str(VILLAGE_WELL_SCRIPT), "--out", str(out_dir)]) == 0
    glb_path = out_dir / "village_well.glb"

    proc = subprocess.run(
        ["godot", "--headless", "--script", str(GODOT_NEUTRAL_SCRIPT), "--", str(glb_path)],
        capture_output=True,
        text=True,
        check=True,
    )
    json_line = [ln for ln in proc.stdout.splitlines() if ln.strip().startswith("{")][-1]
    info = json.loads(json_line)

    assert info["ok"] is True
    assert info["images_count"] == 0
    assert info["textures_count"] == 0
    assert info["textured_count"] == 0
    assert info["unlit_count"] == 0
    assert info["asset_extras"] == {
        "meshwright": {"style": "neutral", "masks": {"r": "wear", "g": "cover"}}
    }
    assert info["root_node_extras"] == info["asset_extras"]

    expected_hex = {
        "cap_stone": "#7f796f",
        "stone": "#6e6960",
        "water": "#2b4d5e",
        "oak": "#6b492e",
        "shingle": "#523b2b",
        "iron": "#383b40",
        "rope": "#b59a6e",
    }
    assert set(info["materials"].keys()) == set(expected_hex.keys())
    for name, want_hex in expected_hex.items():
        got = info["materials"][name]
        assert got["has_texture"] is False
        assert got["shading_mode"] != 0  # lit under DirectionalLight3D
        want_rgb = [int(want_hex[i : i + 2], 16) for i in (1, 3, 5)]
        got_rgb = got["albedo_srgb_u8"]
        for c in range(3):
            assert abs(got_rgb[c] - want_rgb[c]) <= 1, (
                f"Godot albedo mismatch on {name}: got {got['albedo_hex']} want {want_hex}"
            )
        assert got["extras"]["meshwright"]["tint"] == want_hex

    # Mask channels readable in Godot ARRAY_COLOR with real variation on R (wear) and G (cover)
    ms = info["mask_stats"]
    assert ms["meshes_with_color"] == 111
    assert ms["total_vertices"] > 10000
    assert ms["max_rgba"][0] > 0.3  # wear
    assert ms["min_rgba"][1] < 0.05 and ms["max_rgba"][1] > 0.8  # cover

    # Standard godot_check.gd also passes cleanly and finds windlass_spin + 7836 tris
    proc2 = subprocess.run(
        ["godot", "--headless", "--script", str(GODOT_CHECK_SCRIPT), "--", str(glb_path)],
        capture_output=True,
        text=True,
        check=True,
    )
    json_line2 = [ln for ln in proc2.stdout.splitlines() if ln.strip().startswith("{")][-1]
    info2 = json.loads(json_line2)
    assert info2["textured_meshes"] == []
    assert info2["unlit_meshes"] == []
    assert info2["animations"] == ["windlass_spin"]
    assert info2["triangles"] == 7836


def test_neutral_sea_chest_and_tea_tin_images_and_decals(tmp_path: Path) -> None:
    """Slice 8c + Slice 18 integration: mw.image() bases & part.decal() in style='neutral'."""
    sea_chest_script = REPO_ROOT / "examples" / "sea_chest.py"
    tea_tin_script = REPO_ROOT / "examples" / "tea_tin.py"
    tex_dir = REPO_ROOT / "examples" / "textures"

    # 1. Sea chest (2 image bases: oak_planks + canvas_cloth, 1 planar top decal: guild_emblem)
    out_chest = tmp_path / "chest_neutral"
    assert cli_main(["build", str(sea_chest_script), "--style", "neutral", "--out", str(out_chest)]) == 0
    rep_chest = json.loads((out_chest / "report.json").read_text())
    assert rep_chest["ok"] is True
    assert rep_chest["style"] == "neutral"
    assert rep_chest["texture_bytes"] == 0
    assert rep_chest["textures"] == []
    assert rep_chest.get("images", []) == []

    chest_codes = {w["code"] for w in rep_chest["warnings"]} | {e["code"] for e in rep_chest["errors"]}
    for skipped in (
        "image_seam",
        "image_lit",
        "image_blurry",
        "image_repeats",
        "image_missing",
        "decal_off_surface",
        "decal_stretched",
    ):
        assert skipped not in chest_codes

    jc, _ = _parse_glb(out_chest / "sea_chest.glb")
    assert "images" not in jc
    assert "textures" not in jc
    assert "samplers" not in jc
    assert "extensionsUsed" not in jc

    # Check both image-backed materials keep exact image average colour and record image name in extras
    oak_meta = json.loads((tex_dir / "oak_planks.json").read_text())
    canvas_meta = json.loads((tex_dir / "canvas_cloth.json").read_text())
    mats_by_img = {
        m["extras"]["meshwright"].get("image"): m
        for m in jc["materials"]
        if m.get("extras", {}).get("meshwright", {}).get("image") is not None
    }
    assert set(mats_by_img.keys()) == {"oak_planks", "canvas_cloth"}
    assert _bcf_to_hex(mats_by_img["oak_planks"]["pbrMetallicRoughness"]["baseColorFactor"]) == (
        oak_meta["analysis"]["average_color"]
    )
    assert _bcf_to_hex(mats_by_img["canvas_cloth"]["pbrMetallicRoughness"]["baseColorFactor"]) == (
        canvas_meta["analysis"]["average_color"]
    )

    # Check guild_emblem decal is recorded in lid_top's node and mesh extras
    lid_node = next(n for n in jc["nodes"] if n.get("name") == "lid_top")
    lid_mesh = next(m for m in jc["meshes"] if m.get("name") == "lid_top")
    lid_decals = lid_node["extras"]["meshwright"]["decals"]
    assert lid_decals == lid_mesh["extras"]["meshwright"]["decals"]
    assert len(lid_decals) == 1
    d0 = lid_decals[0]
    assert d0["image"] == "guild_emblem"
    assert d0["projection"] == "top"
    assert d0["size"] == [0.31, 0.31]
    assert len(d0["position"]) == 3

    # 2. Tea tin (cylindrical wrap decal: tea_label on="around")
    out_tin = tmp_path / "tin_neutral"
    assert cli_main(["build", str(tea_tin_script), "--style", "neutral", "--out", str(out_tin)]) == 0
    rep_tin = json.loads((out_tin / "report.json").read_text())
    assert rep_tin["ok"] is True
    assert rep_tin["texture_bytes"] == 0
    assert rep_tin.get("images", []) == []

    jt, _ = _parse_glb(out_tin / "tea_tin.glb")
    assert "images" not in jt
    assert "textures" not in jt
    assert "samplers" not in jt
    tin_node = next(n for n in jt["nodes"] if n.get("name") == "tin_body")
    tin_mesh = next(m for m in jt["meshes"] if m.get("name") == "tin_body")
    tin_decals = tin_node["extras"]["meshwright"]["decals"]
    assert tin_decals == tin_mesh["extras"]["meshwright"]["decals"]
    assert len(tin_decals) == 1
    td = tin_decals[0]
    assert td["image"] == "tea_label"
    assert td["projection"] == "around"
    assert len(td["position"]) == 3
    assert td["size"][0] > 0.25 and td["size"][1] > 0.10


def test_neutral_skips_image_and_decal_checks_cli(tmp_path: Path) -> None:
    """Deliberately off-surface decal fires in realistic, but is skipped in neutral."""
    tex_src = REPO_ROOT / "examples" / "textures"
    tex_dst = tmp_path / "textures"
    shutil.copytree(tex_src, tex_dst)

    script = tmp_path / "bad_decal_img.py"
    script.write_text(
        """
import meshwright as mw

def build(seed=0):
    mat = mw.material(mw.image("oak_planks", size=0.10, kind="wood", tile="plain"), seed=seed)
    b = (
        mw.box(0.8, 0.5, 0.8, material=mat, name="crate")
        .place("bottom", at=mw.ORIGIN)
        .decal(mw.image("guild_emblem"), on="front", at=(2.5, 2.5), size=0.25)
    )
    return mw.asset("bad_decal_img", b, budget=500, style="realistic")
""",
        encoding="utf-8",
    )
    out_r = tmp_path / "out_r"
    out_n = tmp_path / "out_n"
    assert cli_main(["build", str(script), "--out", str(out_r)]) == 0
    assert cli_main(["build", str(script), "--style", "neutral", "--out", str(out_n)]) == 0

    rep_r = json.loads((out_r / "report.json").read_text())
    rep_n = json.loads((out_n / "report.json").read_text())
    r_codes = {w["code"] for w in rep_r["warnings"]}
    n_codes = {w["code"] for w in rep_n["warnings"]} | {e["code"] for e in rep_n["errors"]}
    assert "decal_off_surface" in r_codes
    assert "image_repeats" in r_codes
    assert "decal_off_surface" not in n_codes
    assert "image_repeats" not in n_codes
    assert rep_n["texture_bytes"] == 0

