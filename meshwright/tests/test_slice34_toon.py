"""Slice 34: toon and checks from the carousel findings (items 3.x)."""

from __future__ import annotations

import re
from pathlib import Path

from meshwright._runner import run_build

GAP = """
import meshwright as mw


def build(seed=0):
    parts = [mw.box(0.3, 0.3 + 0.3 * i, 0.3, color="#cc6644", name=f"b{i}").place("bottom", at=(0.4 * i - 0.8, 0, 0))
             for i in range(5)]
    parts.append(mw.cylinder(0.05, 2.0, sides=10, color="#4466cc", name="pole").place("bottom", at=(1.2, 0, 0)))
    return mw.asset("gap", *parts, style="toon", toon=mw.toon(outline=WIDTH))
"""


def _build(tmp_path: Path, name: str, body: str, **kw):
    script = tmp_path / f"{name}.py"
    script.write_text(body, encoding="utf-8")
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / f"out_{name}", **kw)
    return rep


def test_outline_gap_names_the_least_width_that_passes(tmp_path: Path) -> None:
    thin = _build(tmp_path, "thin", GAP.replace("WIDTH", "0.003"), render="sheet")
    gaps = [w["message"] for w in thin["warnings"] if w["code"] == "outline_gap"]
    assert gaps, thin["warnings"]
    m = re.search(r"to at least (\d+\.\d+) m \(now 0\.003 m", gaps[0])
    assert m, gaps[0]
    least = float(m.group(1))
    assert 0.003 < least <= 0.02
    wide = _build(tmp_path, "wide", GAP.replace("WIDTH", repr(least)), render="sheet")
    assert not [w for w in wide["warnings"] if w["code"] == "outline_gap"], wide["warnings"]


def test_the_toon_owl_fits_its_budgets_or_warns(tmp_path: Path) -> None:
    """Item 3.7: report["triangles"] adds the outline shells to the body. The toon owl's body counts
    against budget= and its outlines against outline_budget= (default budget=); over either, it warns."""
    owl = Path(__file__).resolve().parent / "assets" / "web_frozen" / "horned_owl.py"
    rep, _ = run_build(owl, seed=0, out_dir=tmp_path / "owl", render="none", style="toon")
    body = rep["triangles"] - rep["outline_triangles"]
    codes = {i["code"] for i in rep["errors"] + rep["warnings"]}
    assert body <= rep["budget"] or "over_budget" in codes
    assert rep["outline_triangles"] <= rep["budget"] or "outline_budget" in codes
    assert body > 21_312, "toon's clumps and feather slabs are counted in the body"
