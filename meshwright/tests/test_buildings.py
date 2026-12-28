"""Tests for Slice 4 building primitives: wall, opening, boards, roof, mirrored, repeat, Random, cutaway, scale."""

from __future__ import annotations

import json
import math
import struct
import subprocess
import sys
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
EXAMPLES_DIR = REPO_ROOT / "examples"


def _png_dimensions(png_bytes: bytes) -> tuple[int, int]:
    assert png_bytes.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", png_bytes[16:24])


def _run_cli(*args: str, cwd: Path | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-m", "meshwright.cli", *args],
        cwd=cwd or REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )


def test_wall_openings_facing_opening_point_and_validation() -> None:
    # Wall from right-front (-2, 0, 1) to left-front (+2, 0, 1) faces front (+Z)
    door = mw.opening(2.0, 1.0, 2.0, sill=0.0, name="door")
    slit = mw.opening(0.6, 0.3, 0.8, sill=1.5)  # auto-named opening_1
    w = mw.wall(
        mw.Point(-2.0, 0.0, 1.0),
        mw.Point(2.0, 0.0, 1.0),
        height=3.0,
        thickness=0.30,
        color="#808488",
        openings=[door, slit],
        name="front_wall",
    )

    assert w.size == pytest.approx((4.0, 3.0, 0.30), abs=1e-6)
    assert w.opening_point("door", "bottom_front") == mw.Point(0.0, 0.0, 1.15)
    assert w.opening_point("door", "top") == mw.Point(0.0, 2.0, 1.0)
    assert w.opening_point("opening_1", "center") == mw.Point(-1.4, 1.9, 1.0)

    # Opening right at the end of the wall is allowed
    w_end = mw.wall(
        (0.0, 0.0, 0.0),
        (3.0, 0.0, 0.0),
        height=2.5,
        thickness=0.25,
        color="#808488",
        openings=[mw.opening(0.5, 1.0, 2.0, sill=0.0, name="end_door")],
        name="end_wall",
    )
    assert w_end.opening_point("end_door", "right") == mw.Point(0.0, 1.0, 0.0)

    # Mismatched start.y and end.y rejected
    with pytest.raises(ValueError, match="must match"):
        mw.wall((0.0, 0.0, 0.0), (2.0, 0.5, 0.0), height=2.0, thickness=0.2, color="#888")

    # Overlapping openings rejected naming both openings and wall
    with pytest.raises(ValueError) as exc_ov:
        mw.wall(
            (0.0, 0.0, 0.0),
            (3.0, 0.0, 0.0),
            height=3.0,
            thickness=0.2,
            color="#888",
            openings=[
                mw.opening(1.0, 0.8, 1.0, sill=0.5, name="win_a"),
                mw.opening(1.3, 0.8, 1.0, sill=0.5, name="win_b"),
            ],
            name="west_wall",
        )
    assert "win_a" in str(exc_ov.value) and "win_b" in str(exc_ov.value) and "west_wall" in str(exc_ov.value)

    # Out-of-bounds opening rejected naming opening and wall
    with pytest.raises(ValueError) as exc_oob:
        mw.wall(
            (0.0, 0.0, 0.0),
            (3.0, 0.0, 0.0),
            height=3.0,
            thickness=0.2,
            color="#888",
            openings=[mw.opening(2.8, 1.0, 1.0, sill=0.5, name="far_win")],
            name="east_wall",
        )
    assert "far_win" in str(exc_oob.value) and "east_wall" in str(exc_oob.value)

    # opening_point on non-wall raises TypeError; unknown opening raises KeyError
    with pytest.raises(TypeError):
        mw.box(1.0, 1.0, 1.0, color="#888").opening_point("door")
    with pytest.raises(KeyError):
        w.opening_point("missing")


def test_boards_openings_both_runs_seed_determinism_and_independence(tmp_path: Path) -> None:
    # Changing another part in the script must NOT reshuffle boards(name='clad_a') when seed=None
    script_a = tmp_path / "boards_a.py"
    script_b = tmp_path / "boards_b.py"
    base_body = (
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    colors = ['#7a5a3a', '#6b4e33', '#8a6a45']\n"
        "    win = mw.opening(1.5, 0.6, 0.8, sill=0.8, name='win')\n"
        "    clad_a = mw.boards((-1.5, 0, 0), (1.5, 0, 0), height=2.2, thickness=0.03,\n"
        "                       board_width=0.20, colors=colors, run='up', gap=0.01,\n"
        "                       openings=[win], jitter=0.015, name='clad_a')\n"
        "    clad_h = mw.boards((-1.5, 0, -0.05), (1.5, 0, -0.05), height=2.2, thickness=0.03,\n"
        "                       board_width=0.22, colors=colors, run='along', gap=0.0,\n"
        "                       openings=[win], jitter=0.008, name='clad_h')\n"
    )
    script_a.write_text(base_body + "    return mw.asset('btest', clad_a, clad_h)\n", encoding="utf-8")
    script_b.write_text(
        base_body
        + "    extra = mw.boards((0, 0, 0.5), (1, 0, 0.5), height=1.0, thickness=0.03,\n"
        + "                      board_width=0.15, colors=colors, jitter=0.01, name='extra')\n"
        + "    return mw.asset('btest', extra, clad_a, clad_h)\n",
        encoding="utf-8",
    )

    r_a1, _ = run_build(script_a, seed=5, out_dir=tmp_path / "a1", render="none")
    r_a2, _ = run_build(script_a, seed=5, out_dir=tmp_path / "a2", render="none")
    r_b, _ = run_build(script_b, seed=5, out_dir=tmp_path / "b", render="none")

    assert r_a1["ok"] and r_a2["ok"] and r_b["ok"]
    assert (tmp_path / "a1" / "btest.glb").read_bytes() == (tmp_path / "a2" / "btest.glb").read_bytes()

    # Exact same bounds & colors on every clad_a_* part despite extra boards added before it!
    a_parts = {p["name"]: (p["color"], p["bounds_m"]) for p in r_a1["parts"] if p["name"].startswith("clad_a_")}
    b_parts = {p["name"]: (p["color"], p["bounds_m"]) for p in r_b["parts"] if p["name"].startswith("clad_a_")}
    assert a_parts == b_parts and len(a_parts) >= 12


def test_roof_gable_and_shed_geometry_courses_gables_and_ridge_point() -> None:
    base = mw.box(4.0, 2.5, 3.0, color="#888888", name="walls").place("bottom", at=mw.ORIGIN)

    gable = mw.roof(
        base,
        pitch=30.0,
        thickness=0.10,
        color="#4a382c",
        overhang=0.25,
        eaves=0.35,
        ridge="left",
        kind="gable",
        gables="#7a5a3a",
        name="main_roof",
    )
    assert gable.size[0] == pytest.approx(4.50, abs=1e-5)
    assert gable.size[2] == pytest.approx(3.70, abs=1e-5)
    expected_top = 2.5 + 1.5 * math.tan(math.radians(30.0)) + 0.10 / math.cos(math.radians(30.0))
    assert gable.bounds[1].y == pytest.approx(expected_top, abs=1e-5)
    assert tuple(gable.ridge_point("center")) == pytest.approx((0.0, expected_top, 0.0), abs=1e-5)
    assert gable.ridge_point("left").x == pytest.approx(2.25, abs=1e-5)
    assert gable.ridge_point("right").x == pytest.approx(-2.25, abs=1e-5)

    # Coursed shed roof
    shed = mw.roof(
        base,
        pitch=14.0,
        thickness=0.08,
        color="#4d5662",
        overhang=0.15,
        eaves=0.20,
        kind="shed",
        high="back",
        courses=4,
        colors=["#4d5662", "#3c444f"],
        jitter=0.01,
        gables="#777777",
        name="shed_roof",
    )
    a = mw.asset("shed_check", base, shed)
    assert a.triangles == 12 + 4 * 12 + 8 + 8 + 12

    # ridge_point on non-roof Group raises TypeError
    with pytest.raises(TypeError):
        mw.group("not_roof", base).ridge_point()


def test_mirrored_repeat_and_random_helpers() -> None:
    # mw.Random helpers
    rng1 = mw.Random(123)
    rng2 = mw.Random(123)
    vals1 = [rng1.jitter(10.0, 0.5) for _ in range(10)]
    vals2 = [rng2.jitter(10.0, 0.5) for _ in range(10)]
    assert vals1 == vals2
    assert all(9.5 <= v <= 10.5 for v in vals1)

    for _ in range(20):
        assert rng1.pick(["a", "b", "c"], not_="b") != "b"

    shades = rng1.shades(["#111111", "#222222", "#333333"], 20)
    assert len(shades) == 20
    assert all(shades[i] != shades[i - 1] for i in range(1, len(shades)))

    # mirrored() names and hinge sign flip
    door_l = (
        mw.box(0.6, 1.4, 0.04, color="#7a5a3a", name="door_left")
        .place("bottom_left", at=mw.Point(0.65, 0.0, 0.0))
        .hinge(at=mw.Point(0.65, 0.7, 0.02), about="up", max=90.0)
    )
    door_r = door_l.mirrored(across="left", at=mw.ORIGIN)
    assert door_r.name == "door_right"
    assert door_r.at("bottom_right") == mw.Point(-0.65, 0.0, 0.0)

    # repeat() count, spacing, and naming
    merlon = mw.box(0.4, 0.4, 0.2, color="#888888", name="merlon").place("bottom", at=mw.ORIGIN)
    row = merlon.repeat(4, toward="left", spacing=0.8, name="crenels")
    assert row.name == "crenels"
    assert row.size[0] == pytest.approx(3 * 0.8 + 0.4, abs=1e-6)


def test_watchtower_and_fence_examples_build_clean_with_timings_and_cutaway(tmp_path: Path) -> None:
    # watchtower: 5-column sheet (joints + cutaway = 2560x1024), 0 warnings, cut tiles work
    out_wt = tmp_path / "wt"
    p_wt = _run_cli("build", str(EXAMPLES_DIR / "watchtower.py"), "--out", str(out_wt))
    assert p_wt.returncode == 0, p_wt.stderr + p_wt.stdout
    rep_wt = json.loads(p_wt.stdout)
    assert rep_wt["ok"] is True
    assert rep_wt["warnings"] == []
    assert _png_dimensions(Path(rep_wt["files"]["sheet"]).read_bytes()) == (2560, 1024)
    assert "render_tiles" in rep_wt["timings_ms"]
    assert "encode" in rep_wt["timings_ms"]
    assert "cut: front left" in rep_wt["timings_ms"]["render_tiles"]
    assert "cut: top" in rep_wt["timings_ms"]["render_tiles"]

    # Single-tile cutaway renders at 1024x1024
    out_cf = tmp_path / "wt_cut_fl"
    p_cf = _run_cli("build", str(EXAMPLES_DIR / "watchtower.py"), "--out", str(out_cf), "--render", "cut front left")
    assert p_cf.returncode == 0, p_cf.stderr + p_cf.stdout
    assert _png_dimensions(Path(json.loads(p_cf.stdout)["files"]["png"]).read_bytes()) == (1024, 1024)

    out_ct = tmp_path / "wt_cut_top"
    p_ct = _run_cli("build", str(EXAMPLES_DIR / "watchtower.py"), "--out", str(out_ct), "--render", "cut top")
    assert p_ct.returncode == 0, p_ct.stderr + p_ct.stdout
    assert _png_dimensions(Path(json.loads(p_ct.stdout)["files"]["png"]).read_bytes()) == (1024, 1024)

    # Requesting cut tile on asset without cutaway fails cleanly with render_error
    p_bad_cut = _run_cli("build", str(EXAMPLES_DIR / "barrel.py"), "--out", str(tmp_path / "no_cut"), "--render", "cut top")
    assert p_bad_cut.returncode == 1
    assert json.loads(p_bad_cut.stdout)["errors"][0]["code"] == "render_error"

    # fence: 4-column sheet (joints, no cutaway = 2048x1024), 0 warnings, mirrored hinges opposite axes
    out_f = tmp_path / "fence"
    p_f = _run_cli("build", str(EXAMPLES_DIR / "fence.py"), "--out", str(out_f))
    assert p_f.returncode == 0, p_f.stderr + p_f.stdout
    rep_f = json.loads(p_f.stdout)
    assert rep_f["ok"] is True
    assert rep_f["warnings"] == []
    assert _png_dimensions(Path(rep_f["files"]["sheet"]).read_bytes()) == (2048, 1024)
    joint_axes = {j["node"]: j["axis"] for j in rep_f["joints"]}
    assert joint_axes == {"gate_left": "up", "gate_right": "down"}


def test_scale_10000_triangles_500_parts_under_2_seconds(tmp_path: Path) -> None:
    script = tmp_path / "scale_500.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    slab = mw.box(9.0, 0.2, 7.0, color='#6c7074', name='slab').place('bottom', at=mw.ORIGIN)\n"
        "    parts = [slab]\n"
        "    idx = 0\n"
        "    for ix in range(25):\n"
        "        for iz in range(20):\n"
        "            if idx >= 499:\n"
        "                break\n"
        "            x = -4.2 + ix * 0.35\n"
        "            z = -3.2 + iz * 0.33\n"
        "            h = 1.5 + ((ix + iz) % 5) * 0.4\n"
        "            col = '#8a6a45' if (ix + iz) % 2 == 0 else '#6e4b2c'\n"
        "            p = mw.cylinder(0.11, h, sides=6, color=col, name=f'post_{idx}').place(\n"
        "                'bottom', at=mw.Point(x, 0.2, z)\n"
        "            )\n"
        "            parts.append(p)\n"
        "            idx += 1\n"
        "    return mw.asset('scale_500', parts, budget=12000, cutaway=1.2)\n",
        encoding="utf-8",
    )

    t0 = time.perf_counter()
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="sheet")
    elapsed_s = time.perf_counter() - t0

    assert report["ok"] is True
    assert report["warnings"] == []
    assert len(report["parts"]) == 500
    assert report["triangles"] >= 9900
    assert elapsed_s < 2.0, f"500-part 10k-tri build took {elapsed_s:.3f}s (target < 2.0s)"


def test_roof_on_jittered_board_wall_has_no_floating_parts_and_ragged_lowers_only(
    tmp_path: Path,
) -> None:
    # 1. A jittered board wall keeps exact height so a roof seated on it has zero floating_parts
    script = tmp_path / "jittered_enclosure.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    shades = ['#7a5a3a', '#6b4e33', '#8a6a45']\n"
        "    h = 2.25\n"
        "    front = mw.boards((-1.5, 0, 1.0), (1.5, 0, 1.0), height=h, thickness=0.04,\n"
        "                      board_width=0.20, colors=shades, jitter=0.015, name='front_boards')\n"
        "    back = mw.wall((1.5, 0, -1.0), (-1.5, 0, -1.0), height=h, thickness=0.20,\n"
        "                   color=shades[0], name='back_wall')\n"
        "    left = mw.wall((1.4, 0, 0.9), (1.4, 0, -0.9), height=h, thickness=0.20,\n"
        "                   color=shades[0], name='left_wall')\n"
        "    right = mw.wall((-1.4, 0, -0.9), (-1.4, 0, 0.9), height=h, thickness=0.20,\n"
        "                    color=shades[0], name='right_wall')\n"
        "    walls = mw.group('walls', front, back, left, right)\n"
        "    top_slab = mw.roof(walls, pitch=16.0, thickness=0.10, color='#4d5662',\n"
        "                       overhang=0.20, kind='shed', high='back', gables=shades[1], name='cap_roof')\n"
        "    return mw.asset('jittered_enclosure', walls, top_slab)\n",
        encoding="utf-8",
    )
    report, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none")
    assert report["ok"] is True, report
    assert report["warnings"] == [], report["warnings"]
    front_tops = [p["bounds_m"]["max"][1] for p in report["parts"] if p["name"].startswith("front_boards_")]
    assert len(front_tops) == 15
    assert all(top == pytest.approx(2.25, abs=1e-6) for top in front_tops)
    front_zs = [p["bounds_m"]["min"][2] for p in report["parts"] if p["name"].startswith("front_boards_")]
    assert max(front_zs) - min(front_zs) > 0.005

    # 2. ragged lowers tops by [0, ragged] and never raises any board above height
    ragged_fence = mw.boards(
        (-1.5, 0, 0),
        (1.5, 0, 0),
        height=1.50,
        thickness=0.03,
        board_width=0.15,
        colors=["#7a5a3a", "#6b4e33"],
        gap=0.01,
        jitter=0.01,
        ragged=0.04,
        seed=7,
        name="ragged_run",
    )
    a = mw.asset("ragged_check", ragged_fence)
    tops = [p.bounds[1].y for p in a.parts]
    assert all(1.46 - 1e-6 <= t <= 1.50 + 1e-6 for t in tops)
    assert max(tops) - min(tops) > 0.01

    with pytest.raises(ValueError, match="ragged"):
        mw.boards((0, 0, 0), (1, 0, 0), height=1.0, thickness=0.03, board_width=0.2, colors=["#777"], ragged=-0.01)
