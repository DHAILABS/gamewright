"""End-to-end Python, library, and Godot tests for Slice 12b."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._library import search_library
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
SEED_LIBRARY = REPO_ROOT / "library"
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"
GODOT_NEUTRAL_SCRIPT = REPO_ROOT / "tools" / "godot_neutral_check.gd"
GODOT_BIN = shutil.which("godot")


def _parse_glb(path: Path) -> tuple[dict, bytes]:
    raw = path.read_bytes()
    assert raw[:4] == b"glTF"
    pos = 12
    j_len, j_type = struct.unpack_from("<II", raw, pos)
    assert j_type == 0x4E4F534A
    gltf = json.loads(raw[pos + 8 : pos + 8 + j_len].decode("utf-8"))
    pos += 8 + j_len
    b_len, b_type = struct.unpack_from("<II", raw, pos)
    assert b_type == 0x004E4942
    return gltf, raw[pos + 8 : pos + 8 + b_len]


def _read_accessor(gltf: dict, bin_chunk: bytes, acc_idx: int) -> list:
    acc = gltf["accessors"][acc_idx]
    bv = gltf["bufferViews"][acc["bufferView"]]
    off = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    count = acc["count"]
    ctype = acc["componentType"]
    fmt_char = {5126: "f", 5125: "I", 5123: "H"}[ctype]
    ncomp = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[acc["type"]]
    return list(struct.unpack_from(f"<{count * ncomp}{fmt_char}", bin_chunk, off))


def _parse_godot_json(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            return json.loads(stripped)
    raise AssertionError(f"No JSON line found in Godot output:\n{stdout}")


def test_mw_rock_api_kinds_and_composition(tmp_path: Path) -> None:
    pal = mw.palette(
        {
            "granite": "#62666b",
            "limestone": "#989285",
            "slate": "#4c535c",
            "soil": "#5b4c3a",
            "lichen": "#828c5a",
            "moss": "#4b6238",
        }
    )

    for idx, kind in enumerate(("boulder", "slab", "outcrop", "cobble", "pebble")):
        rock = mw.rock(
            1.0,
            0.7,
            0.85,
            seed=idx,
            kind=kind,
            sink=0.10,
            budget=350,
            material=mw.material("granite", tint=pal.granite, seed=idx),
            name=f"r_{kind}",
        )
        assert isinstance(rock, mw.Part)
        lo, _hi = rock.bounds
        assert abs(lo.y - (-0.10)) < 0.02

    # Composes with cover(kind="lichen"|"moss"), stain, split, facet, and Group.stain.
    b = (
        mw.rock(1.1, 0.85, 0.95, seed=4, sink=0.12, budget=420, color=pal.granite, name="b")
        .cover(pal.lichen, kind="lichen", facing="up", within=40.0, amount=0.4, grain=0.16, seed=4)
        .cover(pal.moss, kind="moss", facing="up", within=45.0, amount=0.35, grain=0.16, seed=5)
        .stain(pal.soil, from_ground=0.18, amount=0.65, seed=4)
    )
    split_grp = b.split(2, gap=0.04, seed=4)
    assert isinstance(split_grp, mw.Group)
    grp = split_grp.stain(pal.soil, from_ground=0.14, amount=0.5, seed=4)
    assert isinstance(grp, mw.Group)
    faceted = b.facet(4, depth=0.2, seed=4)
    assert isinstance(faceted, mw.Part)

    # New material bases: limestone, slate, soil.
    for base in ("granite", "sandstone", "limestone", "slate", "soil"):
        m = mw.material(base, tint=pal.granite)
        assert isinstance(m, mw.Material)

    # Invalid kind raises ValueError cleanly.
    with pytest.raises(ValueError, match="kind"):
        mw.rock(1.0, 0.8, kind="crystal")
    with pytest.raises(ValueError, match="kind"):
        b.cover(pal.lichen, kind="ivy")
    with pytest.raises(ValueError, match="from_ground"):
        b.stain(pal.soil, from_ground=-0.1)


@pytest.mark.parametrize("example_name", ["boulder.py", "cairn.py"])
def test_examples_boulder_and_cairn_build_clean_and_deterministic(
    tmp_path: Path, example_name: str
) -> None:
    script = REPO_ROOT / "examples" / example_name
    out1 = tmp_path / "run1"
    out2 = tmp_path / "run2"

    r1, _ = run_build(script, seed=0, out_dir=out1, render="none", quality="draft")
    r2, _ = run_build(script, seed=0, out_dir=out2, render="none", quality="draft")

    assert r1["ok"] is True, r1["errors"]
    assert r1["warnings"] == [], r1["warnings"]
    assert r1["triangles"] <= r1["budget"]
    assert "far" in r1 and r1["far"]["triangles"] <= r1["far"]["budget"]
    assert r1["far"]["outline_iou"] >= 0.90
    assert r1["far"]["colour_diff"] <= 0.05

    # Deterministic GLB bytes for near and far.
    assert Path(r1["files"]["glb"]).read_bytes() == Path(r2["files"]["glb"]).read_bytes()
    assert Path(r1["files"]["far_glb"]).read_bytes() == Path(r2["files"]["far_glb"]).read_bytes()

    # Different seeds produce distinct geometry.
    out_s1 = tmp_path / "seed1"
    rs1, _ = run_build(script, seed=1, out_dir=out_s1, render="none", quality="draft")
    assert rs1["ok"] is True, rs1["errors"]
    assert rs1["warnings"] == [], rs1["warnings"]
    assert rs1["bounds_m"] != r1["bounds_m"]


@pytest.mark.parametrize(
    ("query", "expected_names"),
    [
        ("boulder", {"boulder"}),
        ("rock", {"boulder", "cairn"}),
        ("stone", {"boulder", "cairn"}),
        ("cairn", {"cairn"}),
    ],
)
def test_seed_library_finds_boulder_and_cairn(query: str, expected_names: set[str]) -> None:
    res = search_library(query, library_dir=SEED_LIBRARY)
    assert res["ok"] is True
    found = {h["name"] for h in res["results"]}
    assert expected_names.issubset(found), f"query={query!r} returned {found}, expected {expected_names}"


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
@pytest.mark.parametrize("example_name", ["boulder.py", "cairn.py"])
def test_godot_loads_boulder_and_cairn_near_and_far(tmp_path: Path, example_name: str) -> None:
    out_dir = tmp_path / example_name.removesuffix(".py")
    report, _ = run_build(
        REPO_ROOT / "examples" / example_name,
        seed=0,
        out_dir=out_dir,
        render="none",
        quality="draft",
    )
    assert report["ok"] is True
    assert report["warnings"] == []

    for key, expected_tris in (
        ("glb", report["triangles"]),
        ("far_glb", report["far"]["triangles"]),
    ):
        glb_path = Path(report["files"][key])
        assert glb_path.is_file(), f"missing {key}: {glb_path}"
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb_path)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot failed on {key}:\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        godot_data = _parse_godot_json(proc.stdout)
        assert godot_data["triangles"] == expected_tris


def test_neutral_rock_matches_realistic_geometry_and_stain_cover_masks(tmp_path: Path) -> None:
    # 1. examples/boulder.py in neutral vs realistic gives identical triangle positions & normals,
    #    and neutral exports zero images/textures and no visual cover/stain vertex colours.
    boulder_script = REPO_ROOT / "examples" / "boulder.py"
    out_real = tmp_path / "boulder_real"
    out_neut = tmp_path / "boulder_neut"
    rep_r, _ = run_build(boulder_script, seed=0, out_dir=out_real, render="none", quality="draft")
    rep_n, _ = run_build(
        boulder_script, seed=0, out_dir=out_neut, render="none", style="neutral"
    )
    assert rep_r["ok"] and rep_r["warnings"] == []
    assert rep_n["ok"] and rep_n["warnings"] == []
    assert rep_n["style"] == "neutral"
    assert rep_n["texture_bytes"] == 0
    assert rep_n["triangles"] == rep_r["triangles"]

    jr, br = _parse_glb(Path(rep_r["files"]["glb"]))
    jn, bn = _parse_glb(Path(rep_n["files"]["glb"]))
    assert "images" not in jn and "textures" not in jn
    pn = jn["meshes"][0]["primitives"][0]
    pr = jr["meshes"][0]["primitives"][0]
    assert "COLOR_0" not in pn["attributes"]

    pos_n = _read_accessor(jn, bn, pn["attributes"]["POSITION"])
    nrm_n = _read_accessor(jn, bn, pn["attributes"]["NORMAL"])
    idx_n = _read_accessor(jn, bn, pn["indices"])
    pos_r = _read_accessor(jr, br, pr["attributes"]["POSITION"])
    nrm_r = _read_accessor(jr, br, pr["attributes"]["NORMAL"])
    idx_r = _read_accessor(jr, br, pr["indices"])
    assert len(idx_n) == len(idx_r)
    for ti in range(0, len(idx_n), 3):
        for k in range(3):
            vn = idx_n[ti + k]
            vr = idx_r[ti + k]
            assert pos_n[vn * 3 : vn * 3 + 3] == pos_r[vr * 3 : vr * 3 + 3]
            assert nrm_n[vn * 3 : vn * 3 + 3] == nrm_r[vr * 3 : vr * 3 + 3]

    # 2. Neutral rock with masks=["cover", "stain"] carries lichen, moss, and stain cleanly.
    masked_script = tmp_path / "masked_rock.py"
    masked_script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    pal = mw.palette({'granite': '#62666b', 'lichen': '#828c5a', 'moss': '#4b6238', 'soil': '#5b4c3a'})\n"
        "    mat = mw.material('granite', tint=pal.granite, name='granite', seed=seed)\n"
        "    rock = (\n"
        "        mw.rock(1.2, 0.9, 1.0, seed=seed, sink=0.15, budget=600, material=mat, name='rock')\n"
        "        .cover(pal.lichen, kind='lichen', facing='up', within=40.0, amount=0.45, grain=0.16, seed=seed)\n"
        "        .cover(pal.moss, kind='moss', facing='up', within=45.0, amount=0.40, grain=0.16, seed=seed + 1)\n"
        "        .stain(pal.soil, from_ground=0.22, amount=0.75, seed=seed)\n"
        "    )\n"
        "    return mw.asset('masked_rock', rock, budget=600, palette=pal, style='neutral', masks=['cover', 'stain'], far=False)\n",
        encoding="utf-8",
    )
    out_m = tmp_path / "masked_out"
    rep_m, _ = run_build(masked_script, seed=0, out_dir=out_m, render="none")
    assert rep_m["ok"] and rep_m["warnings"] == []
    assert rep_m["masks"] == ["cover", "stain"]
    jm, bm = _parse_glb(Path(rep_m["files"]["glb"]))
    assert jm["asset"]["extras"]["meshwright"]["masks"] == {"r": "cover", "g": "stain"}
    pm = jm["meshes"][0]["primitives"][0]
    cols = _read_accessor(jm, bm, pm["attributes"]["COLOR_0"])
    rs = cols[0::4]
    gs = cols[1::4]
    assert min(rs) < 0.05 and max(rs) > 0.50
    assert min(gs) < 0.05 and max(gs) > 0.50

    if GODOT_BIN is not None:
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(GODOT_NEUTRAL_SCRIPT), "--", str(rep_m["files"]["glb"])],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        assert proc.returncode == 0, f"Godot neutral check failed:\n{proc.stdout}\n{proc.stderr}"
        gd = _parse_godot_json(proc.stdout)
        assert gd["images_count"] == 0 and gd["textures_count"] == 0
        assert gd["asset_extras"]["meshwright"]["masks"] == {"r": "cover", "g": "stain"}
        assert gd["root_node_extras"] == gd["asset_extras"]
        ms = gd["mask_stats"]
        assert ms["min_rgba"][0] < 0.05 and ms["max_rgba"][0] > 0.50
        assert ms["min_rgba"][1] < 0.05 and ms["max_rgba"][1] > 0.50
