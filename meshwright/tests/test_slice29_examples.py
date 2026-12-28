"""Slice 29: every example printed at its own size gives closed, 2-manifold solids (each edge used
once in each direction); and, where PrusaSlicer's command line is installed, the targets load there
as closed solids and slice."""

from __future__ import annotations

import json
import re
import shutil
import struct
import subprocess
from collections import Counter
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _print
from meshwright._looks import _load_subject_asset

REPO = Path(__file__).resolve().parent.parent
EXAMPLES = sorted((REPO / "examples").glob("*.py"))
TARGETS = REPO / "tests" / "targets" / "29-miniature" / "targets"


def _stl(path: Path) -> list[tuple[tuple[float, float, float], ...]]:
    data = path.read_bytes()
    n = struct.unpack("<I", data[80:84])[0]
    assert len(data) == 84 + 50 * n
    tris = []
    for i in range(n):
        v = struct.unpack("<12f", data[84 + 50 * i : 84 + 50 * i + 48])
        tris.append((v[3:6], v[6:9], v[9:12]))
    return tris


def _closed(tris: list[tuple[tuple[float, float, float], ...]]) -> tuple[int, int]:
    """(edges used other than once each way, degenerate triangles)."""
    edges: Counter[tuple[tuple[float, ...], tuple[float, ...]]] = Counter()
    degenerate = 0
    for a, b, c in tris:
        if a == b or b == c or a == c:
            degenerate += 1
        for p, q in ((a, b), (b, c), (c, a)):
            edges[(p, q)] += 1
    bad = sum(1 for (p, q), k in edges.items() if k != 1 or edges.get((q, p), 0) != 1)
    return bad, degenerate


@pytest.mark.parametrize("script", EXAMPLES, ids=[p.stem for p in EXAMPLES])
def test_every_example_prints_closed(script: Path, tmp_path: Path) -> None:
    try:
        asset = _load_subject_asset(script, 0)
    except TypeError:
        pytest.skip("not a single asset (seeds or forms)")
    files, report, _ = _print.run(asset, tmp_path, {"format": "stl"}, False)
    tris = _stl(Path(files["stl"]))
    assert len(tris) == report["triangles"] > 0
    assert _closed(tris) == (0, 0), script.stem
    assert report["volume_mm3"] > 0


def _prusa() -> tuple[str | None, str]:
    path = shutil.which("prusa-slicer")
    if path is None:
        return None, "prusa-slicer is not installed on this machine"
    try:
        out = subprocess.run([path, "--help"], capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.TimeoutExpired) as e:
        return None, f"prusa-slicer does not start: {e}"
    if out.returncode != 0:
        return None, "prusa-slicer does not start: " + (out.stderr.strip().splitlines() or ["?"])[-1][:200]
    return path, ""


PRUSA, PRUSA_WHY = _prusa()
needs_prusa = pytest.mark.skipif(PRUSA is None, reason=PRUSA_WHY)
PRUSA_TARGETS = ["warrior", "seam_wheels", "micro_gear"]


@needs_prusa
@pytest.mark.parametrize("name", PRUSA_TARGETS)
def test_targets_load_and_slice_in_prusaslicer(name: str, tmp_path: Path) -> None:
    asset = _load_subject_asset(TARGETS / f"{name}.py", 0)
    files, report, _ = _print.run(asset, tmp_path, {"format": "3mf,stl"}, False)
    for ext in ("3mf", "stl"):
        out = subprocess.run([PRUSA, "--info", files[ext]], capture_output=True, text=True, timeout=300)
        assert out.returncode == 0, out.stderr
        assert "manifold = yes" in out.stdout, out.stdout
        vols = [float(v) for v in re.findall(r"volume = ([0-9.eE+-]+)", out.stdout)]
        if vols:
            assert abs(sum(vols) - report["volume_mm3"] * (1e9 if report["unit"] == "micron" else 1)) <= 0.01 * max(
                sum(vols), 1e-9
            ), json.dumps(vols)
    if name != "micro_gear":
        g = tmp_path / f"{name}.gcode"
        out = subprocess.run(
            [PRUSA, "--export-gcode", files["3mf"], "--output", str(g)], capture_output=True, text=True, timeout=600
        )
        assert out.returncode == 0 and g.is_file(), out.stderr
    assert mw.__version__
