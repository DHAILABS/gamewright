"""Slice 26: terrain tiles, erosion, carved paths, splat layers and cliffs (`examples/cliff_path.py`)."""

from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
EXAMPLE = REPO_ROOT / "examples" / "cliff_path.py"
GODOT_BIN = shutil.which("godot")
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"


def _write(tmp_path: Path, name: str, body: str) -> Path:
    p = tmp_path / f"{name}.py"
    p.write_text("import meshwright as mw\n\n" + body, encoding="utf-8")
    return p


@pytest.mark.parametrize("style", ["realistic", "painted", "toon"])
def test_cliff_path_builds_clean_in_three_styles(tmp_path: Path, style: str) -> None:
    report, _ = run_build(EXAMPLE, out_dir=tmp_path / style, style=style, render="view", timeout=120)
    assert report["ok"] is True, report["errors"]
    assert report["warnings"] == [], report["warnings"]
    names = [p["name"] for p in report["parts"]]
    assert names == ["ground", "cliff", "cliff_rocks", "marker"]
    # Budget: the whole 8 m tile with its cliff stays under the asset's budget.
    # (toon outlines are counted in `triangles` but not against the budget, as elsewhere).
    assert report["triangles"] - report.get("outline_triangles", 0) <= report["budget"] == 20000
    assert Path(report["files"]["glb"]).stat().st_size > 0


def test_cliff_path_build_round_takes_seconds(tmp_path: Path) -> None:
    best = min(
        _timed(lambda i=i: run_build(EXAMPLE, out_dir=tmp_path / f"t{i}", style="flat", render="none"))
        for i in range(3)
    )
    assert best < 8.0, f"best of three flat builds took {best:.1f} s"


def _timed(fn) -> float:
    t0 = time.perf_counter()
    report, _ = fn()
    assert report["ok"] is True
    return time.perf_counter() - t0


def test_terrain_is_deterministic(tmp_path: Path) -> None:
    digests = []
    for i in range(2):
        report, _ = run_build(EXAMPLE, out_dir=tmp_path / f"d{i}", seed=3, style="flat", render="none")
        digests.append(hashlib.sha256(Path(report["files"]["glb"]).read_bytes()).hexdigest())
    assert digests[0] == digests[1]
    other, _ = run_build(EXAMPLE, out_dir=tmp_path / "d9", seed=4, style="flat", render="none")
    assert hashlib.sha256(Path(other["files"]["glb"]).read_bytes()).hexdigest() != digests[0]


def test_tiles_meet_themselves_and_other_seeds() -> None:
    a = mw.terrain(8.0, 8.0, kind="hills", height=1.5, seed=1, erosion=0.6, tile=True,
                   paint=mw.splat(grass="up", rock="steep"))
    b = mw.terrain(8.0, 8.0, kind="hills", height=1.5, seed=2, erosion=0.6, tile=True,
                   paint=mw.splat(grass="up", rock="steep"))
    worst = 0.0
    for k in range(41):
        t = -4.0 + 8.0 * k / 40
        # a repeated: its left (+x) edge against its own right (-x) edge, and front against back.
        worst = max(worst, abs(a.height_at(4.0, t) - a.height_at(-4.0, t)))
        worst = max(worst, abs(a.height_at(t, 4.0) - a.height_at(t, -4.0)))
        # a beside b, either way round.
        worst = max(worst, abs(a.height_at(4.0, t) - b.height_at(-4.0, t)))
        worst = max(worst, abs(a.height_at(t, -4.0) - b.height_at(t, 4.0)))
    assert worst < 1e-6, f"seam step {worst} m"
    assert abs(a.height_at(0.3, 0.2) - b.height_at(0.3, 0.2)) > 1e-3


def test_tile_seam_check_reports_a_path_crossing_one_edge(tmp_path: Path) -> None:
    good = _write(tmp_path, "good", (
        "def build(seed=0):\n"
        "    g = mw.terrain(8, 8, kind='rocky', height=1.0, seed=seed, erosion=0.4, tile=True,\n"
        "                   path=[(-4.0, 0.5), (-3.0, 0.5), (0.0, 0.8), (3.0, 0.5), (4.0, 0.5)])\n"
        "    return mw.asset('good', g)\n"
    ))
    report, _ = run_build(good, out_dir=tmp_path / "good", render="none")
    assert [w for w in report["warnings"] if w["code"] == "tile_seam"] == []
    bad = _write(tmp_path, "bad", (
        "def build(seed=0):\n"
        "    g = mw.terrain(8, 8, kind='rocky', height=1.0, seed=seed, tile=True,\n"
        "                   path=[(-4.5, 0.5), (0.0, 1.5)], path_depth=0.25)\n"
        "    return mw.asset('bad', g)\n"
    ))
    report, _ = run_build(bad, out_dir=tmp_path / "bad", render="none")
    seams = [w for w in report["warnings"] if w["code"] == "tile_seam"]
    assert len(seams) == 1 and seams[0]["part"] == "ground"
    assert seams[0]["distance_m"] > 0.05


def test_path_depth_and_flatten_and_height_at() -> None:
    plain = mw.terrain(8, 8, kind="flat", height=0.2, seed=5)
    cut = mw.terrain(8, 8, kind="flat", height=0.2, seed=5, path=[(-3.0, 0.0), (3.0, 0.0)],
                     path_width=1.2, path_depth=0.15)
    for x in (-1.5, 0.0, 1.5):
        assert plain.height_at(x, 0.0) - cut.height_at(x, 0.0) == pytest.approx(0.15, abs=0.03)
    assert plain.height_at(0.0, 3.0) == pytest.approx(cut.height_at(0.0, 3.0), abs=1e-9)
    flat = mw.terrain(8, 8, kind="rocky", height=1.0, seed=5, flatten=[(1.0, 1.0, 0.6, 0.4)])
    for dx, dz in ((0, 0), (0.3, 0), (0, -0.3), (-0.25, 0.25)):
        assert flat.height_at(1.0 + dx, 1.0 + dz) == pytest.approx(0.4, abs=0.001)
    with pytest.raises(ValueError, match="no surface"):
        flat.height_at(9.0, 0.0)


def test_cliff_terrain_is_a_group_and_the_ground_meets_the_face() -> None:
    face = mw.cliff([(-3.0, -1.0), (0.0, -1.4), (3.0, -1.0)], height=2.4, seed=2, rocks=5)
    t = mw.terrain(8, 8, kind="hills", height=0.6, rise=1.0, seed=2, cliffs=[face],
                   paint=mw.splat(grass="up", rock="steep", scree="foot"))
    assert isinstance(t, mw.Group)
    assert [p.name for p in t.parts] == ["ground", "cliff", "cliff_rocks"]
    ground = t.part("ground")
    cliff = t.part("cliff")
    # In front of the face the ground sits at the cliff's foot; the face rises well above it.
    for x in (-1.0, 0.0, 1.0):
        foot = ground.height_at(x, -0.3)
        top = cliff.height_at(x, -1.9)
        assert top > foot + 1.6
    # The group gives the highest surface: the cliff's cap, or the ground just behind it.
    top = max(cliff.height_at(0.0, -1.9), ground.height_at(0.0, -1.9))
    assert t.height_at(0.0, -1.9) == pytest.approx(top)


def test_api_errors_say_what_to_do() -> None:
    with pytest.raises(ValueError, match="valid kinds are"):
        mw.terrain(8, 8, kind="volcano")
    with pytest.raises(ValueError, match="not a built-in layer"):
        mw.splat(lava="low")
    with pytest.raises(ValueError, match="valid rules are"):
        mw.splat(grass="sideways")
    with pytest.raises(ValueError, match="mixes"):
        mw.carve([(0.0, 0.0), (1.0, 0.0, 1.0)])
    with pytest.raises(ValueError, match="at least 0.3 m deep"):
        mw.cliff([(0, 0), (2, 0)], 2.0, depth=0.1)
    with pytest.raises(ValueError, match="tile"):
        mw.terrain(8, 8, tile="diagonal")
    with pytest.raises(ValueError, match="give every splat layer a material"):
        mw.terrain(8, 8, paint=mw.splat(grass="up", lava=("low", "#ff3300")))
    s = mw.splat(grass="up", lava=("low", mw.material("terracotta", tint="#c03a10")))
    assert s.layers == ["grass", "lava"]
    assert isinstance(mw.carve([(0, 0), (1, 1)], kind="stream"), mw.Carve)


def test_collision_auto_gives_the_ground_a_mesh(tmp_path: Path) -> None:
    script = _write(tmp_path, "col", (
        "def build(seed=0):\n"
        "    face = mw.cliff([(-3, -1), (3, -1.5)], 2.0, seed=1, rocks=3)\n"
        "    t = mw.terrain(8, 8, kind='hills', height=0.5, seed=1, cliffs=[face])\n"
        "    return mw.asset('col', t, collision='auto')\n"
    ))
    report, _ = run_build(script, out_dir=tmp_path / "col", render="none")
    assert report["ok"] is True
    text = json.dumps(report.get("collision", {}))
    assert "mesh" in text and "convex" not in text, text


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not found on PATH")
def test_godot_loads_cliff_path(tmp_path: Path) -> None:
    report, _ = run_build(EXAMPLE, out_dir=tmp_path / "g", render="none")
    assert report["ok"] is True and report["warnings"] == []
    glb = Path(report["files"]["glb"])
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", str(glb)],
        cwd=REPO_ROOT, capture_output=True, text=True, timeout=60, check=False,
    )
    assert proc.returncode == 0, proc.stderr
    line = next(
        ln.strip() for ln in reversed(proc.stdout.splitlines())
        if ln.strip().startswith("{") and ln.strip().endswith("}")
    )
    gd = json.loads(line)
    assert gd["triangles"] == report["triangles"]
    assert gd["meshes"] == [p["name"] for p in report["parts"]]
    for key in ("min", "max"):
        for axis in range(3):
            assert abs(gd["aabb_m"][key][axis] - report["bounds_m"][key][axis]) <= 0.001
