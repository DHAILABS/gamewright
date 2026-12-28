"""Slice 29d: print findings from the first chat test. Thickness numbers that agree (`min_mm`), the
exact path for models that are already solid (`method`, `exact=False`), how precise a grid print
is (`deviation_mm`, `print_coarse_grid`), and the print step's thread cap (`MW_PRINT_THREADS`)."""

from __future__ import annotations

import os
import struct
import subprocess
import sys
import json
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _print
from meshwright._chat import _print_check_line
from meshwright._looks import _load_subject_asset
from meshwright._runner import run_build

REPO = Path(__file__).resolve().parent.parent
TARGETS = REPO / "tests" / "targets" / "29d-print-findings" / "targets"


def _stl(path: Path) -> list[tuple[tuple[float, ...], ...]]:
    data = path.read_bytes()
    n = struct.unpack("<I", data[80:84])[0]
    out = []
    for i in range(n):
        v = struct.unpack("<12f", data[84 + 50 * i : 84 + 50 * i + 48])
        out.append((v[3:6], v[6:9], v[9:12]))
    return out


def _flat_area(tris, z: float) -> float:
    a = 0.0
    for p, q, r in tris:
        if p[2] == q[2] == r[2] == z:
            ux, uy = q[0] - p[0], q[1] - p[1]
            vx, vy = r[0] - p[0], r[1] - p[1]
            a += abs(ux * vy - uy * vx) / 2
    return a


def test_mw_print_takes_exact() -> None:
    assert mw.print(exact=False)["exact"] is False
    with pytest.raises(ValueError, match="exact"):
        mw.print(exact="no")  # type: ignore[arg-type]


def test_the_cookie_cutter_prints_exactly_with_its_edge(tmp_path: Path) -> None:
    asset = _load_subject_asset(TARGETS / "cookie_cutter.py", 0)
    files, rep, _ = _print.run(asset, tmp_path, {"format": "3mf,stl"}, False)
    assert rep["method"] == "exact" and rep["grid_reason"] is None
    assert rep["deviation_mm"]["max"] < 1e-3
    assert abs(rep["size_mm"][0] - 100.0) < 0.01
    # The 0.6 mm edge is kept: the flat bottom is 0.6 / 4 of the 4 mm lip on top.
    tris = _stl(Path(files["stl"]))
    ratio = _flat_area(tris, 0.0) / _flat_area(tris, 15.0)
    assert abs(ratio - 0.15) < 0.005, ratio
    # The true thinnest reading finds the edge (read 0.5 mm up its taper), in agreement with the warning.
    assert 0.6 <= rep["min_mm"] < 0.66 and rep["min_part"] == "wall"
    thin = next(w for w in rep["warnings"] if w["code"] == "print_thin_wall")
    assert thin["min_mm"] == rep["min_mm"]
    assert f"the thinnest patch is {round(rep['min_mm'], 3):g} mm on 'wall'" in thin["message"]
    # exact=False: the grid rounds the edge, and says by how much.
    (tmp_path / "grid").mkdir()
    _, grid, _ = _print.run(asset, tmp_path / "grid", {"format": "stl", "exact": False}, False)
    assert grid["method"] == "grid" and "exact=False" in grid["grid_reason"]
    assert 0.0 < grid["deviation_mm"]["max"] <= grid["cell_mm"]
    assert abs(grid["volume_mm3"] - rep["volume_mm3"]) / rep["volume_mm3"] < 0.01


def test_the_spatula_takes_the_grid_and_reports_it_in_agreement(tmp_path: Path) -> None:
    asset = _load_subject_asset(TARGETS / "spatula.py", 0)
    _, rep, _ = _print.run(asset, tmp_path, {"format": "stl"}, False)
    assert rep["method"] == "grid" and "overlap" in rep["grid_reason"]
    assert rep["cell_mm"] > 0.2  # 200 mm at fdm's 0.2 mm cell meets the 720-cell cap
    coarse = next(w for w in rep["warnings"] if w["code"] == "print_coarse_grid")
    assert coarse["cell_mm"] == round(rep["cell_mm"], 5) and coarse["deviation_mm"] == rep["deviation_mm"]
    assert "resolution_mm=0.2" in coarse["message"] and "lies up to" in coarse["message"]
    parts = {p["name"]: p for p in rep["parts"] if p.get("on_surface")}
    # Every part with area under the wall reads under the wall at its thinnest patch.
    for name, p in parts.items():
        if p["below_min_wall_mm2"] + p["below_min_detail_mm2"] >= 1.0:
            assert p["min_mm"] < 1.0, (name, p)
    assert rep["min_part"] == "edge" and abs(rep["min_mm"] - 0.6) < 0.05
    thin = next(w for w in rep["warnings"] if w["code"] == "print_thin_wall")
    assert "on 'edge'" in thin["message"] and thin["min_mm"] == rep["min_mm"]


def test_the_copy_back_block_quotes_the_true_reading() -> None:
    report = {
        "print": {
            "limits_mm": {"min_wall": 1.0},
            "process_what": "a filament printer",
            "parts": [{"name": "blade", "thinnest_mm": 1.85, "min_mm": 0.62}],
        }
    }
    line = _print_check_line({"code": "print_thin_wall", "parts": ["blade"]}, report, [])
    assert "blade is 0.62 mm thin at its thinnest" in line and "1.85" not in line


def test_worker_reports_method_and_deviation(tmp_path: Path) -> None:
    script = TARGETS / "cookie_cutter.py"
    out = tmp_path / "out"
    r = subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(script), "--out", str(out), "--render", "none",
         "--print", "stl", "--print-options", json.dumps({"exact": False, "process": "resin"})],
        capture_output=True, text=True, cwd=REPO, timeout=600,
    )
    assert r.returncode == 0, r.stderr
    rep = json.loads((out / "report.json").read_text())
    pr = rep["print"]
    assert pr["method"] == "grid" and pr["options"]["exact"] is False
    for key in ("min_mm", "min_part", "min_point_mm", "deviation_mm", "grid_reason"):
        assert key in pr


def test_the_thread_cap_keeps_the_files(tmp_path: Path) -> None:
    asset = _load_subject_asset(TARGETS / "spatula.py", 0)
    (tmp_path / "a").mkdir()
    (tmp_path / "b").mkdir()
    a, _, _ = _print.run(asset, tmp_path / "a", {"format": "stl"}, False)
    os.environ["MW_PRINT_THREADS"] = "2"
    try:
        b, _, _ = _print.run(asset, tmp_path / "b", {"format": "stl"}, False)
    finally:
        del os.environ["MW_PRINT_THREADS"]
    assert Path(a["stl"]).read_bytes() == Path(b["stl"]).read_bytes()


def test_run_build_print_keeps_the_glb(tmp_path: Path) -> None:
    report, _ = run_build(TARGETS / "cookie_cutter.py", out_dir=tmp_path / "o", render="none", print_opts="stl")
    assert report["ok"] and report["print"]["method"] == "exact"
