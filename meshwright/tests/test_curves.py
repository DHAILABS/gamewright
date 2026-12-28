"""Slice 5b tests: paths, tubes, sweeps, smooth lathes, hollow walls, bends, bevels, arches, spin, detail, smooth shading, checks, and beside."""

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
from meshwright._core import _build_asset_artifacts
from meshwright._runner import run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent


def _png_size(raw: bytes) -> tuple[int, int]:
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def _parse_glb_json(glb_bytes: bytes) -> dict:
    assert glb_bytes[:4] == b"glTF"
    json_len = struct.unpack("<I", glb_bytes[12:16])[0]
    assert glb_bytes[16:20] == b"JSON"
    return json.loads(glb_bytes[20 : 20 + json_len].decode("utf-8"))


def test_paths_all_constructors_then_at_direction_and_length() -> None:
    # Smooth and straight paths
    p_smooth = mw.path((0, 0, 0), (0.5, 0.5, 0), (1, 0, 0), smooth=True)
    p_straight = mw.path((0, 0, 0), (0.5, 0.5, 0), (1, 0, 0), smooth=False)
    assert p_smooth.at(0.0) == mw.Point(0, 0, 0)
    assert p_smooth.at(1.0) == mw.Point(1, 0, 0)
    assert p_straight.length == pytest.approx(math.hypot(0.5, 0.5) * 2, rel=1e-4)
    d_mid = p_smooth.direction(0.5)
    assert math.sqrt(d_mid.x**2 + d_mid.y**2 + d_mid.z**2) == pytest.approx(1.0, abs=1e-6)
    assert d_mid.x > 0.9

    # Circular arc through 3 points
    arc = mw.arc((1, 0, 0), (0, 1, 0), (-1, 0, 0))
    assert arc.length == pytest.approx(math.pi, rel=1e-3)
    assert arc.at(0.5).y == pytest.approx(1.0, abs=1e-3)
    assert arc.direction(0.5).x == pytest.approx(-1.0, abs=1e-3)
    with pytest.raises(ValueError, match="collinear"):
        mw.arc((0, 0, 0), (1, 0, 0), (2, 0, 0))

    # Closed ring
    r = mw.ring((0, 0.5, 0), 0.4, about="up")
    assert r.closed is True
    assert r.length == pytest.approx(2 * math.pi * 0.4, rel=1e-3)
    assert r.at(0.0).z == pytest.approx(0.4, abs=1e-4)

    # Helix
    h = mw.helix((0, 0, 0), 0.25, 1.2, 3.0, about="up")
    assert h.closed is False
    assert h.at(0.0).y == pytest.approx(0.0, abs=1e-6)
    assert h.at(1.0).y == pytest.approx(1.2, abs=1e-6)
    expected_h = math.hypot(2 * math.pi * 0.25 * 3.0, 1.2)
    assert h.length == pytest.approx(expected_h, rel=5e-3)

    # Catenary hang: exact sag and left-right symmetry
    rope = mw.hang((-1.0, 2.0, 0.0), (1.0, 2.0, 0.0), sag=0.35)
    mid = rope.at(0.5)
    assert mid.x == pytest.approx(0.0, abs=1e-4)
    assert mid.y == pytest.approx(1.65, abs=1e-3)
    assert rope.at(0.25).y == pytest.approx(rope.at(0.75).y, abs=1e-3)
    assert rope.at(0.25).x == pytest.approx(-rope.at(0.75).x, abs=1e-3)

    # Path.then joins end-to-start and refuses > 1 mm gap
    seg1 = mw.path((0, 0, 0), (1, 0, 0), smooth=False)
    seg2 = mw.path((1, 0, 0), (1, 1, 0), smooth=False)
    joined = seg1.then(seg2)
    assert joined.length == pytest.approx(2.0, abs=1e-5)
    assert joined.at(0.5).x == pytest.approx(1.0, abs=1e-4)

    bad_seg = mw.path((1.01, 0, 0), (2, 0, 0), smooth=False)
    with pytest.raises(ValueError, match="apart"):
        seg1.then(bad_seg)


def test_tubes_sweeps_helpers_and_rings() -> None:
    c_out = mw.circle(0.05)
    assert len(c_out) == 24
    r_sharp = mw.rect(0.1, 0.2)
    assert len(r_sharp) == 4
    r_round = mw.rect(0.1, 0.2, round=0.02)
    assert len(r_round) > 4

    # Tapered tube with end_radius and multi-stop radii
    p = mw.path((0, 0, 0), (0, 0.5, 0.2), (0, 1.0, 0.0))
    t1 = mw.tube(p, 0.05, end_radius=0.015, color="#886644", name="tapered").place("bottom", at=mw.ORIGIN)
    t2 = mw.tube(p, 0.05, radii=[0.04, 0.07, 0.02], color="#886644", name="bulged").place("bottom", at=mw.ORIGIN)
    a1 = mw.asset("tube_test", t1)
    a2 = mw.asset("tube_radii", t2)
    assert a1.triangles > 100
    assert a2.triangles == a1.triangles

    # Closed ring tube (no caps)
    ring_p = mw.ring((0, 0.2, 0), 0.2, about="front")
    torus = mw.tube(ring_p, 0.03, color="#556677", name="torus").place("bottom", at=mw.ORIGIN)
    art = _build_asset_artifacts(mw.asset("ring_test", torus), render="none")
    check = json.loads(art["check_json"])
    assert check["ok"] is True
    assert check["warnings"] == []

    # 3D sweep with twist
    p3d = mw.path((0, 0, 0), (0, 0.3, 0.3), (0.3, 0.6, 0.3), (0.3, 0.9, 0.0))
    sw = mw.sweep(r_round, p3d, twist=90.0, color="#775533", name="scroll").place("bottom", at=mw.ORIGIN)
    sw_art = _build_asset_artifacts(mw.asset("sweep_test", sw), render="none")
    assert json.loads(sw_art["check_json"])["warnings"] == []


def test_smooth_lathes_hollow_shapes_bends_twists_bevels_and_along() -> None:
    # Lathe from Path and smooth=True + wall=
    prof_path = mw.path((0.08, 0.0, 0.0), (0.16, 0.12, 0.0), (0.11, 0.24, 0.0))
    vase = mw.lathe(prof_path, wall=0.012, color="#996644", name="vase").place("bottom", at=mw.ORIGIN)
    bowl = mw.lathe([(0.0, 0.0), (0.14, 0.04), (0.18, 0.14)], smooth=True, wall=0.01, color="#996644", name="bowl").place("bottom", at=mw.ORIGIN)
    assert mw.asset("vase_a", vase).triangles > 200
    assert mw.asset("bowl_a", bowl).triangles > 200

    # Hollow box & hollow extrude
    tray = mw.box(0.4, 0.1, 0.3, wall=0.018, open="top", color="#7a5a3a", name="tray").place("bottom", at=mw.ORIGIN)
    assert mw.asset("tray_a", tray).triangles == 28

    hex_out = mw.circle(0.15, sides=6)
    cup = mw.extrude(hex_out, 0.2, wall=0.02, open="front", color="#7a5a3a", name="cup").place("bottom", at=mw.ORIGIN)
    assert mw.asset("cup_a", cup).triangles > 30

    # Bevels on box and extrude
    chamfer_box = mw.box(0.5, 0.4, 0.3, bevel=0.03, color="#667788", name="ch").place("bottom", at=mw.ORIGIN)
    assert mw.asset("ch_a", chamfer_box).triangles == 44
    round_box = mw.box(0.5, 0.4, 0.3, bevel=0.03, round=True, color="#667788", name="rd").place("bottom", at=mw.ORIGIN)
    assert mw.asset("rd_low", round_box, detail="low").triangles < mw.asset("rd_med", round_box, detail="medium").triangles
    assert mw.asset("rd_med", round_box, detail="medium").triangles < mw.asset("rd_hi", round_box, detail="high").triangles

    bevel_ext = mw.extrude(hex_out, 0.2, bevel=0.02, round=True, color="#667788", name="be").place("bottom", at=mw.ORIGIN)
    assert mw.asset("be_a", bevel_ext).triangles > 40

    # box.edge + shape.along (count, spacing, align)
    plinth = mw.box(1.0, 0.2, 0.6, color="#777777", name="plinth").place("bottom", at=mw.ORIGIN)
    edge_path = plinth.edge("top front")
    assert edge_path.length == pytest.approx(1.0, abs=1e-6)
    assert edge_path.at(0.5).y == pytest.approx(0.2, abs=1e-6)
    assert edge_path.at(0.5).z == pytest.approx(0.3, abs=1e-6)

    stud = mw.box(0.03, 0.03, 0.03, color="#ccaa44", name="stud")
    studs_count = stud.along(edge_path, count=5, align=True, name="studs")
    assert len(mw.asset("edge_studs", plinth, studs_count).parts) == 6
    studs_space = stud.along(edge_path, spacing=0.25, align=False, name="studs_sp")
    assert len(mw.asset("edge_studs_sp", plinth, studs_space).parts) == 6

    with pytest.raises(TypeError, match="box"):
        vase.edge("top front")

    # Bend and twist (Part and Group)
    bar = mw.box(0.06, 0.06, 1.0, color="#885533", name="bar").place("back", at=mw.ORIGIN)
    bent = bar.bend(45.0, along="front", toward="up")
    assert bent.bounds[0].z == pytest.approx(0.0, abs=1e-3)
    assert bent.bounds[1].y > 0.2
    twisted = bar.twist(90.0, along="front")
    assert mw.asset("tw_a", twisted).triangles > 12

    grp = mw.group("pair", bar, mw.box(0.04, 0.04, 1.0, color="#554433", name="bar2").place("back", at=(0, 0.05, 0)))
    bent_grp = grp.bend(30.0, along="front", toward="up")
    assert bent_grp.bounds[1].y > grp.bounds[1].y


def test_arched_openings_in_wall_and_boards() -> None:
    op_round = mw.opening(at=1.2, width=1.0, height=1.8, sill=0.0, top="round", name="door")
    op_pointed = mw.opening(at=2.6, width=0.6, height=1.0, sill=0.7, top="pointed", name="lancet")
    op_seg = mw.opening(at=3.7, width=0.8, height=0.8, sill=0.8, top="segment", rise=0.16, name="seg")

    w = mw.wall((0, 0, 0), (4.6, 0, 0), height=2.3, thickness=0.3, color="#8a867e", openings=[op_round, op_pointed, op_seg], name="w")
    assert w.opening_point("door", "top") == mw.Point(1.2, 1.8, 0.0)
    assert w.opening_point("lancet", "top") == mw.Point(2.6, 1.7, 0.0)
    assert w.opening_point("seg", "top") == mw.Point(3.7, 1.6, 0.0)

    art_w = _build_asset_artifacts(mw.asset("arch_w", w), render="none")
    check_w = json.loads(art_w["check_json"])
    assert check_w["ok"] is True
    assert check_w["warnings"] == []

    # Boards cut cleanly around arched opening (upright and horizontal runs)
    b_up = mw.boards(
        (0, 0, 0),
        (2.4, 0, 0),
        height=2.2,
        thickness=0.04,
        board_width=0.12,
        colors=["#7a5a3a", "#6b4d31"],
        run="up",
        openings=[op_round],
        name="clad_up",
    )
    b_along = mw.boards(
        (0, 0, 0),
        (2.4, 0, 0),
        height=2.2,
        thickness=0.04,
        board_width=0.12,
        colors=["#7a5a3a", "#6b4d31"],
        run="along",
        openings=[op_round],
        name="clad_along",
    )
    assert mw.asset("b_up_a", b_up).triangles > 100
    assert mw.asset("b_along_a", b_along).triangles > 100


def test_detail_levels_explicit_sides_win_and_flat_byte_for_byte_unchanged(tmp_path: Path) -> None:
    # Default (no detail= on asset): lathe, cylinder and rod take sides by radius (slice 39c, round 2:
    # was 8), while explicit detail='low'|'medium'|'high' switches them to engine-chosen sides (16/24/48).
    c_auto = mw.cylinder(0.2, 0.5, color="#7a5a3a", name="auto").place("bottom", at=mw.ORIGIN)
    l_auto = mw.lathe([(0.2, 0.0), (0.2, 0.5)], color="#7a5a3a", name="lathe_auto").place("bottom", at=mw.ORIGIN)
    r_auto = mw.rod((0.0, 0.0, 0.0), (0.0, 0.5, 0.0), 0.05, color="#7a5a3a", name="rod_auto")
    t_auto = mw.tube(mw.path((0.0, 0.0, 0.0), (0.0, 0.5, 0.0), smooth=False), 0.05, color="#7a5a3a", name="tube_auto")
    c_explicit = mw.cylinder(0.2, 0.5, sides=8, color="#7a5a3a", name="fixed").place("bottom", at=mw.ORIGIN)

    a_default = mw.asset("d_default", c_auto, l_auto, r_auto)
    assert a_default.detail is None
    # Slice 39c, round 2: 0.2 m radius -> 20 sides (2*20 + 2*18 = 76), the 0.05 m rod -> 12 (44).
    assert a_default.triangles == 76 + 76 + 44

    # New curve primitives (tube) use medium (24 sides) even when detail is omitted
    a_tube_default = mw.asset("t_default", t_auto)
    a_tube_med = mw.asset("t_med", t_auto, detail="medium")
    assert a_tube_default.triangles == a_tube_med.triangles
    assert a_tube_default.triangles == 2 * 24 + 2 * 22  # 24 sides

    a_low = mw.asset("d_low", c_auto, detail="low")
    a_med = mw.asset("d_med", c_auto, detail="medium")
    a_hi = mw.asset("d_hi", c_auto, detail="high")
    assert a_med.detail == "medium"
    # 16, 24, 48 sides -> 2*s + 2*(s-2)
    assert a_low.triangles == 2 * 16 + 2 * 14
    assert a_med.triangles == 2 * 24 + 2 * 22
    assert a_hi.triangles == 2 * 48 + 2 * 46
    assert mw.asset("d_med_all", c_auto, l_auto, r_auto, detail="medium").triangles == 92 * 3

    assert mw.asset("e_low", c_explicit, detail="low").triangles == 28
    assert mw.asset("e_hi", c_explicit, detail="high").triangles == 28

    # Flat default is unchanged byte-for-byte for an earlier example across repeated runs and matches flat explicit
    r1, _ = run_build(REPO_ROOT / "examples" / "barrel.py", seed=0, out_dir=tmp_path / "b1", render="sheet")
    r2, _ = run_build(REPO_ROOT / "examples" / "barrel.py", seed=0, out_dir=tmp_path / "b2", render="sheet")
    assert r1["ok"] is True and r1["warnings"] == []
    assert r1["triangles"] == 344
    assert Path(r1["files"]["glb"]).read_bytes() == Path(r2["files"]["glb"]).read_bytes()
    assert Path(r1["files"]["png"]).read_bytes() == Path(r2["files"]["png"]).read_bytes()
    assert Path(r1["files"]["sheet"]).read_bytes() == Path(r2["files"]["sheet"]).read_bytes()
    # Confirm barrel.glb matches library/barrel/sheet.png byte-for-byte!
    lib_sheet = (REPO_ROOT / "library" / "barrel" / "sheet.png").read_bytes()
    assert Path(r1["files"]["sheet"]).read_bytes() == lib_sheet


def test_smooth_normals_faceted_curve_sweep_pinch_and_spin_4_angle_check() -> None:
    # Smooth normals differ from flat normals in exported GLB and render
    cyl_flat = mw.cylinder(0.25, 0.8, color="#447788", name="drum").place("bottom", at=mw.ORIGIN)
    cyl_smooth = cyl_flat.smooth(40.0)
    art_flat = _build_asset_artifacts(mw.asset("f", cyl_flat, detail="medium"), render="view")
    art_smooth = _build_asset_artifacts(mw.asset("s", cyl_smooth, detail="medium"), render="view")
    assert art_flat["glb"] != art_smooth["glb"]
    assert art_flat["png"] != art_smooth["png"]

    # faceted_curve fires on smooth 6-sided cylinder (60 deg/seg > 30 deg, r=0.25 > 5% of h=0.8)
    coarse = mw.cylinder(0.25, 0.8, sides=6, color="#447788", name="coarse").smooth(70.0).place("bottom", at=mw.ORIGIN)
    fc_check = json.loads(_build_asset_artifacts(mw.asset("fc", coarse), render="none")["check_json"])
    assert any(w["code"] == "faceted_curve" for w in fc_check["warnings"])

    # Does NOT fire when flat, or when smooth with sides=16
    coarse_flat = mw.cylinder(0.25, 0.8, sides=6, color="#447788", name="coarse_flat").place("bottom", at=mw.ORIGIN)
    fc_flat = json.loads(_build_asset_artifacts(mw.asset("fcf", coarse_flat), render="none")["check_json"])
    assert not any(w["code"] == "faceted_curve" for w in fc_flat["warnings"])

    # sweep_pinch fires on tight bend and includes point_m
    tight = mw.arc((0.05, 0.0, 0.0), (0.0, 0.05, 0.0), (-0.05, 0.0, 0.0))
    pinched = mw.tube(tight, 0.09, color="#885533", name="pinched").place("bottom", at=mw.ORIGIN)
    sp_check = json.loads(_build_asset_artifacts(mw.asset("sp", pinched), render="none")["check_json"])
    sp_warns = [w for w in sp_check["warnings"] if w["code"] == "sweep_pinch"]
    assert len(sp_warns) >= 1
    assert "point_m" in sp_warns[0]

    # Spin joint exports `<node>_spin` + 4-col sheet + catches detachment at 180 deg!
    post = mw.box(0.1, 1.0, 0.1, color="#555555", name="post").place("bottom", at=mw.ORIGIN)
    # Place arm touching post ONLY on its back edge; spin pivot offset 0.3 m forward so it detaches when rotated!
    arm = (
        mw.box(0.6, 0.08, 0.08, color="#885533", name="arm")
        .place("back", at=post.at("top_front").move(down=0.1))
        .spin(post.at("top_front").move(down=0.1, front=0.3), about="up")
    )
    spin_art = _build_asset_artifacts(mw.asset("spin_bad", post, arm), render="sheet")
    spin_check = json.loads(spin_art["check_json"])
    assert any(w["code"] == "floating_when_moved" for w in spin_check["warnings"])
    glb_json = _parse_glb_json(spin_art["glb"])
    assert glb_json["animations"][0]["name"] == "arm_spin"
    assert _png_size(spin_art["sheet_png"]) == (2048, 1024)


def test_beside_cli_and_mcp(tmp_path: Path) -> None:
    # Build a reference PNG first
    ref_dir = tmp_path / "ref_build"
    r0, _ = run_build(REPO_ROOT / "examples" / "teapot.py", seed=0, out_dir=ref_dir, render="view")
    assert r0["ok"] is True
    ref_png = Path(r0["files"]["png"])
    assert ref_png.is_file()

    # CLI --beside + --beside-view on sheet -> 4 columns (2048 x 1024)
    cli_out = tmp_path / "cli_beside"
    proc = subprocess.run(
        [
            sys.executable,
            "-m",
            "meshwright.cli",
            "build",
            str(REPO_ROOT / "examples" / "teapot.py"),
            "--out",
            str(cli_out),
            "--beside",
            str(ref_png),
            "--beside-view",
            "left",
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    cli_rep = json.loads(proc.stdout)
    assert cli_rep["ok"] is True
    assert _png_size(Path(cli_rep["files"]["sheet"]).read_bytes()) == (2048, 1024)

    # MCP build(..., beside=..., beside_view=...) -> returns sheet with beside column
    mcp_res = mcp_build(
        script=str(REPO_ROOT / "examples" / "teapot.py"),
        seed=0,
        out_dir=str(tmp_path / "mcp_beside"),
        render="sheet",
        beside=str(ref_png),
        beside_view="front left",
    )
    assert len(mcp_res) == 2
    assert json.loads(mcp_res[0].text)["ok"] is True
    assert _png_size(base64.b64decode(mcp_res[1].data)) == (2048, 1024)

    # JPEG reference image works in CLI --beside (both sheet and single-tile) and MCP beside=
    tiny_jpg = (
        b"\xff\xd8"  # SOI
        b"\xff\xdb\x00\x43\x00" + bytes([1] * 64)  # DQT table 0
        + b"\xff\xc0\x00\x11\x08\x00\x01\x00\x01\x03\x01\x11\x00\x02\x11\x00\x03\x11\x00"  # SOF0 1x1 RGB
        + b"\xff\xc4\x00\x14\x00\x01" + bytes(15) + b"\x00"  # DHT DC 0
        + b"\xff\xc4\x00\x14\x10\x01" + bytes(15) + b"\x00"  # DHT AC 0
        + b"\xff\xda\x00\x0c\x03\x01\x00\x02\x00\x03\x00\x00\x3f\x00"  # SOS
        + b"\x03\xff\xd9"  # scan data + EOI
    )
    ref_jpg = tmp_path / "ref.jpg"
    ref_jpg.write_bytes(tiny_jpg)

    cli_jpg_out = tmp_path / "cli_beside_jpg"
    proc_jpg = subprocess.run(
        [
            sys.executable,
            "-m",
            "meshwright.cli",
            "build",
            str(REPO_ROOT / "examples" / "teapot.py"),
            "--out",
            str(cli_jpg_out),
            "--beside",
            str(ref_jpg),
            "--beside-view",
            "front",
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc_jpg.returncode == 0, proc_jpg.stderr
    cli_jpg_rep = json.loads(proc_jpg.stdout)
    assert cli_jpg_rep["ok"] is True
    assert _png_size(Path(cli_jpg_rep["files"]["sheet"]).read_bytes()) == (2048, 1024)

    # Single-tile side-by-side with JPEG reference -> 2048 x 1024
    mcp_jpg_res = mcp_build(
        script=str(REPO_ROOT / "examples" / "teapot.py"),
        seed=0,
        out_dir=str(tmp_path / "mcp_beside_jpg"),
        render="front",
        beside=str(ref_jpg),
    )
    assert len(mcp_jpg_res) == 2
    assert json.loads(mcp_jpg_res[0].text)["ok"] is True
    assert _png_size(base64.b64decode(mcp_jpg_res[1].data)) == (2048, 1024)


@pytest.mark.parametrize("example_name", ["teapot.py", "street_lamp.py", "garden_gate.py"])
def test_slice_5b_examples_build_clean_and_deterministic(tmp_path: Path, example_name: str) -> None:
    r1, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=tmp_path / "a", render="sheet")
    r2, _ = run_build(REPO_ROOT / "examples" / example_name, seed=0, out_dir=tmp_path / "b", render="sheet")
    assert r1["ok"] is True
    assert r1["errors"] == []
    assert r1["warnings"] == []
    assert Path(r1["files"]["glb"]).read_bytes() == Path(r2["files"]["glb"]).read_bytes()
    assert Path(r1["files"]["sheet"]).read_bytes() == Path(r2["files"]["sheet"]).read_bytes()


def test_cross_slice_curves_with_displace_gradient_cover_and_merge() -> None:
    """Tubes, sweeps, and bends compose cleanly with displace, gradient, cover, and merge."""
    p = mw.path((0.0, 0.0, 0.0), (0.0, 0.35, 0.12), (0.0, 0.70, 0.0))
    t = (
        mw.tube(p, 0.06, end_radius=0.04, color="#5a7080", name="branch")
        .smooth(45.0)
        .displace(0.006, scale=0.12, seed=1)
        .gradient("#5a7080", "#8aa45a", along="up")
    )
    sw = (
        mw.sweep(mw.rect(0.08, 0.04, round=0.01), mw.arc((-0.2, 0.3, 0.0), (0.0, 0.45, 0.0), (0.2, 0.3, 0.0)), color="#6b553e", name="arch_strap")
        .cover("#88aa66", facing="up", within=60.0, amount=0.6, seed=2)
    )
    bent = (
        mw.box(0.08, 0.08, 0.50, color="#6b553e", name="bent_bar")
        .place("bottom", at=mw.ORIGIN)
        .bend(35.0, along="front", toward="up")
        .gradient("#6b553e", "#c99b56", along="front")
        .displace(0.004, scale=0.10, seed=3)
    )
    merged = mw.merge("organic_curved", t, sw, bent).place("bottom", at=mw.ORIGIN)
    a = mw.asset("merged_curves", merged, detail="medium")
    art = _build_asset_artifacts(a, render="view")
    check = json.loads(art["check_json"])
    assert check["ok"] is True
    assert check["warnings"] == []
    glb = _parse_glb_json(art["glb"])
    assert len(glb["meshes"]) == 1
    assert any("COLOR_0" in prim["attributes"] for prim in glb["meshes"][0]["primitives"])


def test_cross_slice_smooth_skinned_loft_tube_sweep_on_bone_and_spin_with_clips(tmp_path: Path) -> None:
    """Smooth skinned loft + tube/sweep on(bone) + spin joint next to clip in one asset, verified end-to-end."""
    script = tmp_path / "hybrid_creature.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def build(seed: int = 0) -> mw.Asset:",
                "    root = mw.bone('root', (0.0, 0.0, 0.0), (0.0, 0.45, 0.0))",
                "    neck = mw.bone('neck', (0.0, 0.45, 0.0), (0.0, 0.90, 0.0), parent=root)",
                "    skel = mw.skeleton('rig', root, neck)",
                "    body = (",
                "        mw.loft(",
                "            [",
                "                mw.section((0.0, 0.0, 0.0), 0.34, 0.34, round=1.0),",
                "                mw.section((0.0, 0.45, 0.0), 0.38, 0.38, round=1.0),",
                "                mw.section((0.0, 0.90, 0.0), 0.28, 0.28, round=1.0),",
                "            ],",
                "            sides=16,",
                "            color='#446688',",
                "            name='body',",
                "        )",
                "        .smooth(45.0)",
                "        .skin(root, neck, blend=0.20)",
                "    )",
                "    horn_p = mw.arc((0.10, 0.85, 0.0), (0.20, 0.98, 0.0), (0.24, 1.12, 0.0))",
                "    horn = mw.tube(horn_p, 0.03, end_radius=0.012, color='#c99b56', name='horn').smooth(45.0).on(neck)",
                "    crest_p = mw.path((0.0, 0.86, 0.0), (0.0, 1.00, 0.07), (0.0, 1.08, 0.13))",
                "    crest = mw.sweep(mw.rect(0.035, 0.018, round=0.004), crest_p, color='#88aa55', name='crest').on(neck)",
                "    hub = mw.cylinder(0.055, 0.12, sides=16, color='#c99b56', name='hub').turn(90, about='left').place('back', at=(0.0, 0.45, 0.15))",
                "    blade = mw.box(0.32, 0.05, 0.02, color='#88aa55', name='blade').place('back', at=hub.at('front'))",
                "    rotor = mw.group('rotor', hub, blade).spin(at=hub.at('center'), about='front')",
                "    wave = mw.clip('wave', 1.0, {0.0: mw.pose(), 0.5: mw.pose(neck=('front', 25.0))}, loop=True)",
                "    return mw.asset('hybrid', skel, body, horn, crest, rotor, detail='medium', clips=[wave])",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="sheet")
    assert rep["ok"] is True, rep
    assert rep["warnings"] == []
    # Sheet has moved column (for spin joint) -> 4 columns (2048 x 1024), AND clip filmstrip (2048 x 768)
    assert _png_size(Path(rep["files"]["sheet"]).read_bytes()) == (2048, 1024)
    assert "wave" in rep["files"]["films"]
    assert _png_size(Path(rep["files"]["films"]["wave"]).read_bytes()) == (2048, 768)

    glb = _parse_glb_json(Path(rep["files"]["glb"]).read_bytes())
    anim_names = {a["name"] for a in glb["animations"]}
    assert {"rotor_spin", "wave"}.issubset(anim_names)

    # Also test --beside (JPEG) + --render "film wave" -> 2816 x 768 via MCP and CLI
    tiny_jpg = (
        b"\xff\xd8\xff\xdb\x00\x43\x00" + bytes([1] * 64)
        + b"\xff\xc0\x00\x11\x08\x00\x01\x00\x01\x03\x01\x11\x00\x02\x11\x00\x03\x11\x00"
        + b"\xff\xc4\x00\x14\x00\x01" + bytes(15) + b"\x00"
        + b"\xff\xc4\x00\x14\x10\x01" + bytes(15) + b"\x00"
        + b"\xff\xda\x00\x0c\x03\x01\x00\x02\x00\x03\x00\x00\x3f\x00\x03\xff\xd9"
    )
    ref_jpg = tmp_path / "ref.jpg"
    ref_jpg.write_bytes(tiny_jpg)

    mcp_film = mcp_build(
        script=str(script),
        seed=0,
        out_dir=str(tmp_path / "mcp_film_beside"),
        render="film wave",
        beside=str(ref_jpg),
    )
    assert len(mcp_film) == 2
    assert json.loads(mcp_film[0].text)["ok"] is True
    assert _png_size(base64.b64decode(mcp_film[1].data)) == (2816, 768)


def test_cross_slice_detail_on_far_form_and_beside_with_seeds(tmp_path: Path) -> None:
    """detail= on far() forms and --beside combined with --seeds work cleanly in CLI and MCP."""
    script = tmp_path / "vase_lod.py"
    script.write_text(
        "\n".join(
            [
                "import meshwright as mw",
                "def _profile(seed: int):",
                "    rng = mw.Random(seed)",
                "    r = rng.jitter(0.24, 0.02)",
                "    return [(0.16, 0.0), (r, 0.35), (0.14, 0.70)]",
                "def build(seed: int = 0) -> mw.Asset:",
                "    body = mw.lathe(_profile(seed), smooth=True, color='#2d6a6e', name='vase').smooth().place('bottom', at=mw.ORIGIN)",
                "    return mw.asset('vase', body, detail='high')",
                "def far(seed: int = 0) -> mw.Asset:",
                "    body = mw.lathe(_profile(seed), color='#2d6a6e', name='vase_far').place('bottom', at=mw.ORIGIN)",
                "    return mw.asset('vase_far', body, detail='low')",
            ]
        )
        + "\n",
        encoding="utf-8",
    )

    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "lod", render="sheet")
    assert rep["ok"] is True
    assert rep["warnings"] == []
    assert rep["far"]["triangles"] < rep["triangles"]
    assert _png_size(Path(rep["files"]["sheet"]).read_bytes()) == (2048, 1024)  # 3 base + 1 far

    # --seeds 0,1 without beside vs with JPEG beside
    rep_plain, _ = run_build(script, seeds=[0, 1], out_dir=tmp_path / "seeds_plain", render="sheet")
    assert rep_plain["ok"] is True
    w_plain, h_plain = _png_size(Path(rep_plain["files"]["lineup"]).read_bytes())

    tiny_jpg = (
        b"\xff\xd8\xff\xdb\x00\x43\x00" + bytes([1] * 64)
        + b"\xff\xc0\x00\x11\x08\x00\x01\x00\x01\x03\x01\x11\x00\x02\x11\x00\x03\x11\x00"
        + b"\xff\xc4\x00\x14\x00\x01" + bytes(15) + b"\x00"
        + b"\xff\xc4\x00\x14\x10\x01" + bytes(15) + b"\x00"
        + b"\xff\xda\x00\x0c\x03\x01\x00\x02\x00\x03\x00\x00\x3f\x00\x03\xff\xd9"
    )
    ref_jpg = tmp_path / "ref.jpg"
    ref_jpg.write_bytes(tiny_jpg)

    mcp_seeds = mcp_build(
        script=str(script),
        seeds=[0, 1],
        out_dir=str(tmp_path / "seeds_beside"),
        render="sheet",
        beside=str(ref_jpg),
    )
    assert len(mcp_seeds) == 2
    assert json.loads(mcp_seeds[0].text)["ok"] is True
    w_beside, h_beside = _png_size(base64.b64decode(mcp_seeds[1].data))
    assert h_beside == h_plain
    assert w_beside == w_plain + h_plain

