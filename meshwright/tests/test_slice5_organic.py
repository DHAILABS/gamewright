"""Tests for Slice 5 features: around, merge, displace, gradient, cover, variants, and far forms.

Restored unchanged from `tests/test_organic.py` at v2026.12.05.6: slice 20 reused that file name
for its own tests and these were dropped in the merge to main (found in slice 25 round 2).
"""

from __future__ import annotations

import base64
import json
import math
import struct
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent


def _parse_glb(path: Path) -> dict:
    data = path.read_bytes()
    assert data[:4] == b"glTF"
    json_len = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20 : 20 + json_len].decode("utf-8"))


def _png_size(path_or_bytes: Path | bytes) -> tuple[int, int]:
    raw = path_or_bytes.read_bytes() if isinstance(path_or_bytes, Path) else path_or_bytes
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def test_around_angles_names_and_turned_axis() -> None:
    blade = mw.box(0.2, 1.0, 0.04, color="#aa6633", name="blade").place("bottom", at=(0.0, 0.2, 0.0))

    # Default about="up", at=ORIGIN, start=0
    ring_up = blade.move(front=1.0).around(4)
    assert ring_up.name == "blade_ring"
    a = mw.asset("t_up", ring_up)
    assert [p.name for p in a.parts] == ["blade_1", "blade_2", "blade_3", "blade_4"]

    # Turned axis (about="front") with custom start angle and pivot
    pivot = mw.Point(0.0, 2.0, 0.5)
    arm = mw.box(0.1, 0.8, 0.05, color="#885533", name="spoke").place("bottom", at=pivot)
    wheel = arm.around(6, about="front", at=pivot, start=15.0, name="wheel")
    assert wheel.name == "wheel"
    wa = mw.asset("t_wheel", wheel)
    assert [p.name for p in wa.parts] == [f"spoke_{i}" for i in range(1, 7)]
    for i, part in enumerate(wa.parts):
        ang = math.radians(15.0 + i * 60.0)
        c = part.at("center")
        assert abs(c.x - (-0.4 * math.sin(ang))) < 1e-6
        assert abs(c.y - (2.0 + 0.4 * math.cos(ang))) < 1e-6
        assert abs(c.z - 0.5) < 1e-6

    with pytest.raises(ValueError, match="count"):
        blade.around(0)


def test_merge_single_node_primitives_colours_and_rejects_joints_and_sockets(
    tmp_path: Path,
) -> None:
    script = tmp_path / "merged_asset.py"
    script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"stone": "#6e7075", "iron": "#32353a", "brass": "#c8a246"})
    a = mw.box(0.5, 0.5, 0.5, color=pal.stone, name="a").place("bottom", at=mw.ORIGIN)
    b = mw.box(0.4, 0.4, 0.4, color=pal.iron, name="b").place("bottom", at=a.at("top"))
    c = mw.box(0.3, 0.3, 0.3, color=pal.stone, name="c").place("bottom", at=b.at("top"))
    d = mw.box(0.2, 0.2, 0.2, color=pal.brass, name="d").place("bottom", at=c.at("top"))
    merged = mw.merge("column", a, mw.group("top_bits", b, c, d))
    return mw.asset("merged_asset", merged, palette=pal)
""",
        encoding="utf-8",
    )

    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="sheet")
    assert report["ok"] is True
    assert report["warnings"] == []
    assert len(report["parts"]) == 1
    assert report["parts"][0]["name"] == "column"
    assert report["triangles"] == 48

    gltf = _parse_glb(Path(report["files"]["glb"]))
    assert len(gltf["meshes"]) == 1
    # 4 boxes using 3 distinct materials -> 3 primitives on one mesh
    assert len(gltf["meshes"][0]["primitives"]) == 3
    mat_names = {m["name"] for m in gltf["materials"]}
    assert mat_names == {"stone", "iron", "brass"}

    # Refuses joints and sockets inside merge() naming them
    hinged = mw.box(0.3, 0.3, 0.05, color="#886644", name="flap").hinge((0, 0, 0), "up", max=90)
    with pytest.raises(ValueError, match="flap"):
        mw.merge("bad_j", hinged)

    sock = mw.socket("hook", mw.ORIGIN, facing="front")
    with pytest.raises(ValueError, match="hook"):
        mw.merge("bad_s", mw.box(0.2, 0.2, 0.2, color="#886644"), sock)


def test_displace_determinism_independence_and_along(tmp_path: Path) -> None:
    s1 = tmp_path / "disp_a.py"
    s1.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    a = mw.lathe([(0.4, 0.0), (0.6, 0.3), (0.5, 0.7), (0.0, 1.0)], sides=8, color="#787c82", name="stone_a")
    a = a.displace(0.07, scale=0.6).place("bottom", at=mw.ORIGIN)
    return mw.asset("disp", a)
""",
        encoding="utf-8",
    )
    s2 = tmp_path / "disp_b.py"
    s2.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    extra = mw.box(0.2, 0.2, 0.2, color="#787c82", name="extra").place("bottom", at=(0.0, 0.0, 0.0))
    a = mw.lathe([(0.4, 0.0), (0.6, 0.3), (0.5, 0.7), (0.0, 1.0)], sides=8, color="#787c82", name="stone_a")
    a = a.displace(0.07, scale=0.6).place("bottom", at=mw.ORIGIN)
    return mw.asset("disp", extra, a)
""",
        encoding="utf-8",
    )

    r1, _ = run_build(s1, seed=5, out_dir=tmp_path / "o1", render="none")
    r1_repeat, _ = run_build(s1, seed=5, out_dir=tmp_path / "o1b", render="none")
    r2, _ = run_build(s2, seed=5, out_dir=tmp_path / "o2", render="none")
    assert r1["ok"] and r1_repeat["ok"] and r2["ok"]

    # Bit-for-bit identical across repeated runs
    assert Path(r1["files"]["glb"]).read_bytes() == Path(r1_repeat["files"]["glb"]).read_bytes()

    # Adding another part does not change stone_a's bounds (seed derived from build_seed + name)
    b1 = next(p for p in r1["parts"] if p["name"] == "stone_a")["bounds_m"]
    b2 = next(p for p in r2["parts"] if p["name"] == "stone_a")["bounds_m"]
    assert b1 == b2

    # Displace along="up" only moves Y coordinates
    slab = mw.box(1.0, 0.2, 1.0, color="#787c82", name="slab").displace(0.05, scale=0.5, seed=3, along="up")
    lo, hi = slab.bounds
    assert abs(lo.x - (-0.5)) < 1e-9 and abs(hi.x - 0.5) < 1e-9
    assert abs(lo.z - (-0.5)) < 1e-9 and abs(hi.z - 0.5) < 1e-9


def test_gradient_and_cover_gltf_and_palette_checks(tmp_path: Path) -> None:
    good = tmp_path / "gc_good.py"
    good.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"base": "#9a8268", "tip": "#dfd4c2", "moss": "#4f683d"})
    p = (
        mw.lathe([(0.5, 0.0), (0.45, 0.6), (0.35, 1.2)], sides=8, color=pal.base, name="pillar")
        .place("bottom", at=mw.ORIGIN)
        .gradient(pal.base, pal.tip, along="up")
        .cover(pal.moss, facing="up", within=35.0, amount=1.0)
    )
    return mw.asset("gc_good", p, palette=pal)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(good, seed=0, out_dir=tmp_path / "good_out", render="front")
    assert rep["ok"] is True
    assert rep["warnings"] == []
    gltf = _parse_glb(Path(rep["files"]["glb"]))
    prims = gltf["meshes"][0]["primitives"]
    assert any("COLOR_0" in p["attributes"] for p in prims)
    assert any("COLOR_0" not in p["attributes"] for p in prims)

    # Off-palette cover colour triggers off_palette
    bad_cover = tmp_path / "gc_bad_cover.py"
    bad_cover.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"base": "#9a8268", "tip": "#dfd4c2"})
    p = (
        mw.box(0.8, 0.8, 0.8, color=pal.base, name="block")
        .place("bottom", at=mw.ORIGIN)
        .cover("#ff00ff", facing="up", within=35.0)
    )
    return mw.asset("gc_bad_cover", p, palette=pal)
""",
        encoding="utf-8",
    )
    rep_bc, _ = run_build(bad_cover, seed=0, out_dir=tmp_path / "bc_out", render="none")
    assert any(w["code"] == "off_palette" for w in rep_bc["warnings"])


def test_variants_cli_and_mcp_files_lineup_and_per_seed_report(tmp_path: Path) -> None:
    # CLI --seeds 0-3 on windmill.py
    cli_out = tmp_path / "cli_lineup"
    proc = subprocess.run(
        [
            sys.executable,
            "-m",
            "meshwright.cli",
            "build",
            str(REPO_ROOT / "examples" / "windmill.py"),
            "--seeds",
            "0-3",
            "--out",
            str(cli_out),
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    summary = json.loads(proc.stdout)
    assert summary["ok"] is True
    assert summary["seeds"] == [0, 1, 2, 3]
    assert summary["flagged_seeds"] == []
    assert len(summary["variants"]) == 4

    for s in range(4):
        assert (cli_out / f"windmill_s{s}.glb").is_file()
        assert (cli_out / f"windmill_s{s}_far.glb").is_file()
        s_rep = json.loads((cli_out / f"windmill_s{s}_report.json").read_text(encoding="utf-8"))
        assert s_rep["seed"] == s
        assert s_rep["ok"] is True

    lineup_path = Path(summary["files"]["lineup"])
    assert lineup_path.is_file()
    lw, lh = _png_size(lineup_path)
    assert lw > lh * 2  # 4 variants side by side

    # MCP build(..., seeds=[0, 1, 2]) returns summary text + lineup PNG image
    mcp_out = tmp_path / "mcp_lineup"
    res = mcp_build(
        script=str(REPO_ROOT / "examples" / "rock_pile.py"),
        seeds=[0, 1, 2],
        out_dir=str(mcp_out),
    )
    assert len(res) == 2
    mcp_summary = json.loads(res[0].text)
    assert mcp_summary["ok"] is True
    assert mcp_summary["seeds"] == [0, 1, 2]
    assert res[1].type == "image"
    raw_png = base64.b64decode(res[1].data)
    mw_w, mw_h = _png_size(raw_png)
    assert mw_w > mw_h

    # Flagged seed: script that floats only on seed 2
    flag_script = tmp_path / "flag_seed.py"
    flag_script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    lift = 0.25 if seed == 2 else 0.0
    b = mw.box(0.5, 0.5, 0.5, color="#808080", name="b").place("bottom", at=(0.0, lift, 0.0))
    return mw.asset("flag_test", b)
""",
        encoding="utf-8",
    )
    flag_rep, _ = run_build(flag_script, seeds=[0, 1, 2], out_dir=tmp_path / "flag_out")
    assert flag_rep["ok"] is True
    assert [f["seed"] for f in flag_rep["flagged_seeds"]] == [2]
    assert any(w["code"] == "not_grounded" for w in flag_rep["flagged_seeds"][0]["warnings"])


def test_far_form_good_and_bad_outline_colour_and_far_tile(tmp_path: Path) -> None:
    # Good far form (examples/windmill.py)
    good_out = tmp_path / "wm"
    rep, _ = run_build(REPO_ROOT / "examples" / "windmill.py", seed=0, out_dir=good_out, render="sheet")
    assert rep["ok"] is True
    assert rep["warnings"] == []
    assert Path(rep["files"]["far_glb"]).is_file()
    assert rep["far"]["triangles"] < rep["triangles"]
    assert rep["far"]["outline_iou"] >= 0.80
    assert rep["far"]["colour_diff"] < 0.12
    # Sheet has 4 columns (3 base + 1 far) -> 2048x1024
    assert _png_size(Path(rep["files"]["sheet"])) == (2048, 1024)

    # Single-tile render="far" produces 1024x1024 PNG
    far_tile_out = tmp_path / "wm_far_tile"
    rep_tile, _ = run_build(
        REPO_ROOT / "examples" / "windmill.py",
        seed=0,
        out_dir=far_tile_out,
        render="far",
    )
    assert rep_tile["ok"] is True
    assert _png_size(Path(rep_tile["files"]["png"])) == (1024, 1024)

    # Deliberately bad far form: tiny bright magenta cube vs tall grey pillar -> both checks warn
    bad_script = tmp_path / "bad_far.py"
    bad_script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    p = mw.cylinder(0.6, 2.6, sides=10, color="#6d7278", name="pillar").place("bottom", at=mw.ORIGIN)
    return mw.asset("pillar", p, budget=200)

def far(seed: int = 0) -> mw.Asset:
    p = mw.box(0.5, 0.8, 0.5, color="#e02090", name="stub").place("bottom", at=mw.ORIGIN)
    return mw.asset("pillar_far", p, budget=40)
""",
        encoding="utf-8",
    )
    bad_rep, _ = run_build(bad_script, seed=0, out_dir=tmp_path / "bad_out", render="none")
    assert bad_rep["ok"] is True
    codes = {w["code"] for w in bad_rep["warnings"]}
    assert "far_outline" in codes
    assert "far_colour" in codes
    assert bad_rep["far"]["outline_iou"] < 0.80
    assert bad_rep["far"]["colour_diff"] >= 0.12

    # Far form over its own budget fails build with over_budget error
    over_script = tmp_path / "over_far.py"
    over_script.write_text(
        """
import meshwright as mw

def build(seed: int = 0) -> mw.Asset:
    p = mw.cylinder(0.6, 2.0, sides=8, color="#6d7278", name="pillar").place("bottom", at=mw.ORIGIN)
    return mw.asset("pillar", p, budget=200)

def far(seed: int = 0) -> mw.Asset:
    p = mw.cylinder(0.6, 2.0, sides=8, color="#6d7278", name="pillar_far").place("bottom", at=mw.ORIGIN)
    return mw.asset("pillar_far", p, budget=10)
""",
        encoding="utf-8",
    )
    over_rep, _ = run_build(over_script, seed=0, out_dir=tmp_path / "over_out", render="none")
    assert over_rep["ok"] is False
    assert any(e["code"] == "over_budget" for e in over_rep["errors"])


@pytest.mark.parametrize("example_name", ["windmill.py", "rock_pile.py"])
def test_slice5_examples_build_clean_and_deterministic(tmp_path: Path, example_name: str) -> None:
    r1, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=tmp_path / "a", render="sheet")
    r2, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=tmp_path / "b", render="sheet")
    assert r1["ok"] is True
    assert r1["warnings"] == []
    assert Path(r1["files"]["glb"]).read_bytes() == Path(r2["files"]["glb"]).read_bytes()
    assert Path(r1["files"]["far_glb"]).read_bytes() == Path(r2["files"]["far_glb"]).read_bytes()
    assert Path(r1["files"]["sheet"]).read_bytes() == Path(r2["files"]["sheet"]).read_bytes()
