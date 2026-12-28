"""Slice 23b round 2 (brief section 4b): terrain through the hosted service, the web session's
stream ford (frozen copy): the slab's thickness under a carve, sunk_too_deep from the ground under
a part, built-in splat layers off the palette check, and scatter masks for splat layers."""

from __future__ import annotations

import math
import shutil
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
FORD = REPO_ROOT / "tests" / "assets" / "web_frozen" / "stream_ford.py"
GODOT_BIN = shutil.which("godot")
GODOT_SCRIPT = REPO_ROOT / "tools" / "godot_check.gd"

STREAM = [(-3.0, -0.6), (-1.2, 0.1), (0.9, -0.3), (3.0, 0.5)]
PATH = [(0.3, 3.0), (0.1, 1.2), (-0.1, -1.4), (-0.4, -3.0)]


def _write(tmp_path: Path, name: str, body: str) -> Path:
    p = tmp_path / f"{name}.py"
    p.write_text("import meshwright as mw\n\n\n" + body, encoding="utf-8")
    return p


def _codes(report: dict) -> list[str]:
    return [w["code"] for w in report["warnings"]]


def _ford_variant(tmp_path: Path, name: str, *, raise_by_hand: bool, base: str | None, mask: str | None) -> Path:
    src = FORD.read_text(encoding="utf-8")
    if not raise_by_hand:
        src = src.replace("ground = ground.move(up=0.207)", "pass")
    if base is not None:
        src = src.replace('moss="hollow"),', f'moss="hollow"), base={base},')
    if mask is not None:
        src = src.replace("count=40, spacing=0.12", f"mask={mask}, count=40, spacing=0.12")
    p = tmp_path / f"{name}.py"
    p.write_text(src, encoding="utf-8")
    return p


# --- The frozen ford -----------------------------------------------------------------------------


@pytest.mark.parametrize("render", ["sheet", "none"])
def test_frozen_stream_ford_builds_clean(tmp_path: Path, render: str) -> None:
    rep, _ = run_build(FORD, out_dir=tmp_path / render, render=render, timeout=180)
    assert rep["ok"] is True, rep["errors"]
    assert rep["warnings"] == [], rep["warnings"]
    assert rep["clean"] is True


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not installed")
def test_frozen_stream_ford_loads_in_godot(tmp_path: Path) -> None:
    rep, _ = run_build(FORD, out_dir=tmp_path / "out", render="none", timeout=180)
    assert rep["ok"] is True, rep["errors"]
    proc = subprocess.run(
        [GODOT_BIN, "--headless", "--script", str(GODOT_SCRIPT), "--", rep["files"]["glb"]],
        cwd=REPO_ROOT, capture_output=True, text=True, timeout=120, check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr


# --- 1. The slab under a carve -------------------------------------------------------------------


def test_base_in_metres_keeps_a_slab_under_the_deepest_carve_and_stands_on_zero(tmp_path: Path) -> None:
    script = _ford_variant(tmp_path, "ford_base", raise_by_hand=False, base="0.1", mask=None)
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=180)
    assert rep["ok"] is True, rep["errors"]
    assert "sunk_too_deep" not in _codes(rep), rep["warnings"]
    assert "not_grounded" not in _codes(rep)
    assert abs(rep["bounds_m"]["min"][1]) < 1e-6  # the slab's bottom (and its sides) reach y = 0
    # The stream bed keeps at least 0.1 m of slab under it.
    stream = mw.carve(STREAM, width=1.3, depth=0.22, kind="stream")
    ground = mw.terrain(6.0, 6.0, kind="rocky", height=0.35, seed=0, erosion=0.4, path=[stream], base=0.1)
    bed = min(ground.height_at(x / 10.0, z) for x in range(-25, 26, 5) for z in (-0.3, -0.1, 0.1))
    assert bed >= 0.1 - 1e-6, bed
    flat = mw.terrain(2.0, 2.0, kind="flat", height=0.2, seed=0, base=0.1)
    assert flat.height_at(0.0, 0.0) >= 0.1 - 1e-6


def test_default_base_still_reports_the_sunk_tile_and_says_what_to_give(tmp_path: Path) -> None:
    script = _ford_variant(tmp_path, "ford_sunk", raise_by_hand=False, base=None, mask=None)
    rep, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=180)
    sunk = [w for w in rep["warnings"] if w["code"] == "sunk_too_deep"]
    assert [w["part"] for w in sunk] == ["ground"], sunk  # the stones on the bed are not sunk
    assert "base=<metres>" in sunk[0]["message"]


def test_base_takes_true_false_or_metres() -> None:
    with pytest.raises(TypeError, match="slab thickness in metres"):
        mw.terrain(2.0, base=-0.1)
    with pytest.raises(TypeError, match="slab thickness in metres"):
        mw.terrain(2.0, base="thick")
    assert mw.terrain(2.0, kind="flat", base=False) is not None


# --- 2. sunk_too_deep from the ground under a part ------------------------------------------------

ON_HILL = """def build(seed: int = 0) -> mw.Asset:
    ground = mw.terrain(4.0, 4.0, kind="flat", height=0.2, rise=0.6, seed=0, base=0.1)
    x, z = 0.5, 0.3
    post = mw.box(0.1, 1.2, 0.1, color="#7a5b3c", name="post").place(
        "bottom", at=mw.Point(x, ground.height_at(x, z) - {sink}, z))
    return mw.asset("on_hill", ground, post)
"""


def test_a_part_set_with_height_at_is_measured_from_the_ground_under_it(tmp_path: Path) -> None:
    planted, _ = run_build(_write(tmp_path, "planted", ON_HILL.format(sink=0.15)), out_dir=tmp_path / "a", render="none")
    assert planted["ok"] is True, planted["errors"]
    assert "sunk_too_deep" not in _codes(planted), planted["warnings"]
    # Buried more than a third of its height in ground that lies above y = 0: reported now.
    buried, _ = run_build(_write(tmp_path, "buried", ON_HILL.format(sink=0.6)), out_dir=tmp_path / "b", render="none")
    sunk = [w for w in buried["warnings"] if w["code"] == "sunk_too_deep"]
    assert [w["part"] for w in sunk] == ["post"], buried["warnings"]


# --- 3. Built-in splat layers and off_palette ----------------------------------------------------

RECOLOURED = """def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({{"moss": "#3d5a2a", "path": "#7a5b3c"}})
    path = mw.carve([(-2.0, 0.0), (2.0, 0.0)], width=0.8, depth=0.05)
    ground = mw.terrain(4.0, 4.0, kind="hills", height=0.3, seed=0, path=[path],
                        paint=mw.splat(grass={grass}, dirt="path", rock="steep"))
    return mw.asset("recoloured", ground, palette=pal, style="flat")
"""


def test_built_in_layers_are_not_off_palette_and_recoloured_layers_are_checked(tmp_path: Path) -> None:
    builtin, _ = run_build(_write(tmp_path, "builtin", RECOLOURED.format(grass='"up"')), out_dir=tmp_path / "a", render="none")
    assert "off_palette" not in _codes(builtin), builtin["warnings"]
    # A layer recoloured from the palette is the script's own colour, and passes.
    own_grass = '("up", mw.material("soil", tint=pal.moss))'
    own, _ = run_build(_write(tmp_path, "own", RECOLOURED.format(grass=own_grass)), out_dir=tmp_path / "b", render="none")
    assert "off_palette" not in _codes(own), own["warnings"]
    # Recoloured off the palette: reported, and only that layer (never the built-in rock or dirt).
    off_grass = '("up", mw.material("soil", tint="#123456"))'
    off, _ = run_build(_write(tmp_path, "off", RECOLOURED.format(grass=off_grass)), out_dir=tmp_path / "c", render="none")
    w = [w for w in off["warnings"] if w["code"] == "off_palette"]
    assert len(w) == 1 and len(w[0]["off_palette"]) == 1, off["warnings"]
    assert "#58544d" not in w[0]["message"] and "#2f4019" not in w[0]["message"]


# --- 4. Scatter masks for splat layers and carves -----------------------------------------------


def _dist_to_line(p: tuple[float, float], line: list[tuple[float, float]]) -> float:
    best = math.inf
    for (ax, az), (bx, bz) in zip(line, line[1:]):
        dx, dz = bx - ax, bz - az
        t = max(0.0, min(1.0, ((p[0] - ax) * dx + (p[1] - az) * dz) / (dx * dx + dz * dz)))
        best = min(best, math.hypot(p[0] - ax - t * dx, p[1] - az - t * dz))
    return best


def _reed_feet(report: dict) -> list[tuple[float, float]]:
    feet: dict[str, list[float]] = {}
    for part in report["parts"]:
        name = part["name"]
        if not name.startswith("reeds_"):
            continue
        kind, rest = name.split("_blade_", 1)  # reeds_<kind>_blade_<blade>_<copy>
        copy = f"{kind}/{rest.split('_')[1]}"
        b = part["bounds_m"]
        c = [(b["min"][0] + b["max"][0]) / 2, (b["min"][2] + b["max"][2]) / 2]
        feet.setdefault(copy, []).extend(c)
    return [(sum(v[0::2]) / len(v[0::2]), sum(v[1::2]) / len(v[1::2])) for v in feet.values()]


def test_scatter_keeps_off_the_stream_and_the_path_with_layer_masks(tmp_path: Path) -> None:
    before, _ = run_build(FORD, out_dir=tmp_path / "before", render="none", timeout=180)
    script = _ford_variant(tmp_path, "ford_mask", raise_by_hand=False, base="0.1", mask='["not stream", "not path"]')
    after, _ = run_build(script, out_dir=tmp_path / "after", render="none", timeout=180)
    assert after["ok"] is True and after["warnings"] == [], after["warnings"] or after["errors"]
    feet_before, feet_after = _reed_feet(before), _reed_feet(after)
    assert len(feet_after) == 40
    # Without masks some reeds stand in the stream bed (1.3 m wide) or on the path (0.8 m wide).
    assert any(_dist_to_line(f, STREAM) < 0.5 or _dist_to_line(f, PATH) < 0.3 for f in feet_before)
    # With them, none does (the carves' edges are soft, so a margin inside the edge).
    assert all(_dist_to_line(f, STREAM) > 0.5 for f in feet_after), feet_after
    assert all(_dist_to_line(f, PATH) > 0.3 for f in feet_after), feet_after


def test_a_layer_mask_names_the_terrains_layers_when_unknown() -> None:
    ground = mw.terrain(3.0, kind="hills", height=0.2, seed=0, paint=mw.splat(grass="up", rock="steep"))
    reed = mw.box(0.02, 0.2, 0.02, color="#6f8a3a", name="reed")
    with pytest.raises(ValueError, match="unknown mask \"lava\".*'grass'.*'steep'"):
        mw.scatter([reed], over=ground, mask="not lava", count=5, name="reeds")
    on_grass = mw.scatter([reed], over=ground, mask="grass", count=5, name="reeds")
    assert on_grass is not None
