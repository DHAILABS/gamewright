"""Slice 27c: the findings from the hosted service and from the v2026.12.06.13 pictures.

- `look_measured` measures what the look draws, also with `--render none` (it read 0 before).
- `report["outline_triangles"]` beside `triangles`, and which count each budget limits.
- Wobble at 1 keeps the park bench clean (mirrored copies took the left part's charts) and
  every example within its budget.
- A script's own `LOOKS` are reachable by name from `--look`, the worker and `run_build`.
- `--style neutral` on a script with `look=` sets the look aside and says so.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

import pytest

from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = REPO_ROOT / "examples"
CHEST = EXAMPLES / "loot_chest.py"
BENCH = EXAMPLES / "park_bench.py"


def _build(tmp: Path, tag: str, script: Path = CHEST, **kw) -> dict:
    kw.setdefault("quality", "draft")
    rep, _ = run_build(script, seed=0, out_dir=tmp / tag, **kw)
    return rep


def test_look_measured_reads_the_look_with_render_none(tmp_path: Path) -> None:
    none = _build(tmp_path, "none", look="ink_wash", render="none")
    view = _build(tmp_path, "view", look="ink_wash", render="view")
    parts = _build(tmp_path, "parts", look="ink_wash", render="parts")
    m0, m1, mp = none["look_measured"], view["look_measured"], parts["look_measured"]
    assert m0["mean_saturation"] > 0.05 and m0["value_contrast"] > 0.1, m0
    assert abs(m0["mean_saturation"] - m1["mean_saturation"]) < 0.04, (m0, m1)
    assert abs(m0["value_contrast"] - m1["value_contrast"]) < 0.08, (m0, m1)
    # The parts tile draws part colours, not the look: it reports the look's measure.
    assert mp == m0


def test_outline_triangles_are_reported_apart_from_the_budget(tmp_path: Path) -> None:
    rep = _build(tmp_path, "story", look="storybook", render="none")
    assert rep["ok"], rep.get("errors")
    out = rep["outline_triangles"]
    assert out > 0
    own = rep["triangles"] - out
    assert own <= rep["budget"] < rep["triangles"], (own, rep["budget"], rep["triangles"])
    guide = (REPO_ROOT / "python" / "meshwright" / "guide" / "looks.md").read_text()
    assert "outline_triangles" in guide


def _codes(rep: dict) -> set[tuple[str, str | None]]:
    return {(w["code"], w.get("part")) for w in rep.get("warnings", [])}


def test_wobble_at_one_keeps_the_park_bench_clean(tmp_path: Path) -> None:
    rep = _build(tmp_path, "bench", BENCH, look={"preset": "painted", "wobble": 1, "softness": 0.8}, render="none")
    assert rep["ok"], rep.get("errors")
    bad = {c for c in _codes(rep) if c[0] in ("uv_stretch", "atlas_seam", "faceted_curve")}
    assert not bad, bad
    for p in rep["parts"]:
        if p.get("uv_stretch") is not None:
            assert p["uv_stretch"] < 3.0, (p["name"], p["uv_stretch"])


@pytest.mark.parametrize("preset", ["painted", "realistic"])
def test_wobble_at_one_keeps_the_snowy_roof_within_its_budget(preset: str, tmp_path: Path) -> None:
    rep = _build(tmp_path, preset, EXAMPLES / "snowy_roof.py", look={"preset": preset, "wobble": 1}, render="none")
    assert rep["ok"], rep.get("errors")
    assert rep["triangles"] <= rep["budget"]


def test_a_scripts_own_looks_by_name(tmp_path: Path) -> None:
    rep = _build(tmp_path, "toy", look="toy", render="none")
    assert rep["ok"], rep.get("errors")
    assert rep["look"]["shape"]["softness"] == 0.9
    heir = _build(tmp_path, "heirloom", look="heirloom", render="none")
    assert heir["ok"] and heir["look"]["shape"]["wobble"] == 0.7
    # The worker takes the name too.
    out = tmp_path / "worker"
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(CHEST), "--out", str(out),
         "--render", "none", "--quality", "draft", "--look", "toy"],
        capture_output=True, text=True, timeout=600,
    )
    wrep = json.loads((out / "report.json").read_text())
    assert wrep["ok"], (proc.stderr, wrep.get("errors"))
    assert wrep["look"] == rep["look"]
    # An unknown name lists the catalogue and the script's own looks.
    out2 = tmp_path / "unknown"
    subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(CHEST), "--out", str(out2),
         "--render", "none", "--look", "no_such_look"],
        capture_output=True, text=True, timeout=600,
    )
    urep = json.loads((out2 / "report.json").read_text())
    assert not urep["ok"]
    msg = urep["errors"][0]["message"]
    assert "unknown look 'no_such_look'" in msg and "heirloom" in msg and "storybook" in msg
    # A script without LOOKS still fails in the caller, as before.
    with pytest.raises(ValueError, match="unknown look"):
        run_build(BENCH, out_dir=tmp_path / "bench", look="toy", render="none")


def _scripts_with_look() -> list[Path]:
    return sorted(p for p in list(EXAMPLES.glob("*.py")) + list((REPO_ROOT / "library").glob("*/asset.py"))
                  if "look=" in p.read_text())


@pytest.mark.parametrize("script", _scripts_with_look(), ids=lambda p: p.parent.name if p.name == "asset.py" else p.stem)
def test_neutral_export_sets_a_scripts_look_aside(script: Path, tmp_path: Path) -> None:
    rep = _build(tmp_path, "neutral", script, style="neutral", render="none")
    assert rep["ok"], rep.get("errors")
    assert rep["style"] == "neutral"
    assert rep["look_set_aside"]
    assert "look" not in rep
    # A look given with it is still an error.
    both = _build(tmp_path, "both", script, style="neutral", look="toon", render="none")
    assert not both["ok"]
    assert "neutral" in both["errors"][0]["message"]
