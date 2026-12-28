"""Slice 29c, round 2: `part.drill` meets slice 29b's print holes. A drilled hole, when printed, is
cut once at its diameter plus the offer's compensation, measured, and reported in
`report["print"]["holes"]` beside `mw.hole`'s holes, each record saying which call made it
(`made_by`, an addition). And `mw.fit` works on parts made with `cut`, `union` and `intersect`."""

from __future__ import annotations

from pathlib import Path

import pytest

from meshwright._runner import run_build

PLATE = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    # A 30 x 4 x 20 mm plate with a 5 mm hole drilled from the top, and a second plate beside it
    # left solid in the model, with a 3 mm hole declared for the print only.
    plate = mw.box(0.03, 0.004, 0.02, color="#808080", name="plate").drill(0.005, on="top")
    solid = mw.box(0.02, 0.004, 0.02, color="#808080", name="solid").move(left=0.04)
    return mw.asset("plates", plate, solid, mw.hole(3.0, at=(0.04, 0.002, 0.0), axis="up", part="solid"){print})
'''


def _script(tmp: Path, print_call: str = "") -> Path:
    p = tmp / "plates.py"
    p.write_text(PLATE.replace("{print}", print_call), encoding="utf-8")
    return p


def _build(script: Path, out: Path, **opts):
    opts.setdefault("format", "stl")
    report, _ = run_build(script, out_dir=out, render="none", print_opts=opts)
    assert report["ok"], report.get("errors")
    return report


def _by(report, who):
    return [h for h in report["print"]["holes"] if h["made_by"] == who]


@pytest.mark.parametrize("offer, comp", [("pla", 0.2), ("resin_standard", 0.05)])
def test_drilled_and_declared_holes_print_true_to_size(tmp_path: Path, offer: str, comp: float) -> None:
    r = _build(_script(tmp_path), tmp_path / offer, process=f"shop:{offer}")
    holes = r["print"]["holes"]
    assert sorted(h["made_by"] for h in holes) == ["drill", "hole"]
    for who, d, part in (("drill", 5.0, "plate"), ("hole", 3.0, "solid")):
        (h,) = _by(r, who)
        assert h["part"] == [part]
        assert h["diameter_mm"] == pytest.approx(d, abs=1e-6)
        assert h["compensation_mm"] == pytest.approx(comp)
        assert h["cut_mm"] == pytest.approx(d + comp, abs=1e-6)
        # Measured with rays: the cut size, not the plain one (the drilled hole is cut once, at
        # the compensated size, not once more at its own).
        assert h["measured_mm"] == pytest.approx(d + comp, abs=0.06)
        assert h["expected_print_mm"] == pytest.approx(h["measured_mm"] - comp, abs=1e-3)
    # The same record format for both calls.
    assert set(_by(r, "drill")[0]) == set(_by(r, "hole")[0])


def test_drilled_hole_follows_the_print_scale(tmp_path: Path) -> None:
    # Printed at half size: the drilled hole is part of the model and scales with it.
    r = _build(_script(tmp_path), tmp_path / "half", process="shop:pla", scale="1:2")
    (h,) = _by(r, "drill")
    assert h["diameter_mm"] == pytest.approx(2.5, abs=1e-6)
    assert h["cut_mm"] == pytest.approx(2.7, abs=1e-6)
    assert h["measured_mm"] == pytest.approx(2.7, abs=0.06)
    # mw.hole's diameter is a print size in millimetres and does not scale.
    (k,) = _by(r, "hole")
    assert k["diameter_mm"] == pytest.approx(3.0)


def test_relief_does_not_grow_back_into_a_drilled_hole(tmp_path: Path) -> None:
    # The M8 nut's worn steel turns into relief in resin; its bore is model surface too, but
    # stays as cut (before round 2 the relief grew back into it: 7.92 mm measured).
    p = Path(__file__).resolve().parents[1] / "tests/targets/29c-cuts/targets/hex_nut.py"
    r = _build(p, tmp_path / "out", process="shop:resin_standard")
    assert r["print"]["relief"]["applied"]
    (h,) = _by(r, "drill")
    assert h["cut_mm"] == pytest.approx(8.05, abs=1e-6)
    assert h["measured_mm"] == pytest.approx(8.05, abs=0.06)


def test_no_print_holes_without_drilling(tmp_path: Path) -> None:
    p = tmp_path / "plain.py"
    p.write_text(
        "import meshwright as mw\n\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    return mw.asset('plain', mw.box(0.02, 0.004, 0.02, color='#808080', name='plain'))\n",
        encoding="utf-8",
    )
    r = _build(p, tmp_path / "out", process="shop:pla")
    assert not r["print"].get("holes")


FIT = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    # A block made by {op}, and a 10 mm cube on a hinge resting on its top.
    a = mw.box(0.02, 0.01, 0.02, color="#808080")
    block = {expr}
    cube = mw.box(0.01, 0.01, 0.01, color="#a04030", name="cube").place("bottom", at=(0, 0.005, 0))
    {cube_op}
    lid = mw.group("lid", cube).hinge((0, 0.01, -0.005), about="right", max=90)
    return mw.asset("fit_block", block, lid, mw.fit("slip", lid, block))
'''

OPS = {
    # A tunnel through the block from side to side, under the face the cube rests on.
    "cut": ("a.cut(mw.box(0.03, 0.004, 0.004, color='#808080').move(down=0.001)).named('block')", ""),
    # The block with a foot sticking out below it.
    "union": ("a.union(mw.box(0.008, 0.01, 0.008, color='#808080').move(down=0.008)).named('block')", ""),
    # The block's vertical edges rounded off by an upright cylinder 25 mm across.
    "intersect": ("a.intersect(mw.cylinder(0.0125, 0.02, sides=48, color='#808080')).named('block')", ""),
    # The other part made by a boolean: the cube with a pocket.
    "cube_cut": ("a.named('block')", "cube = cube.cut(mw.box(0.004, 0.004, 0.004, color='#808080').move(up=0.01)).named('cube')"),
}


@pytest.mark.parametrize("op", sorted(OPS))
def test_fit_works_on_boolean_parts(tmp_path: Path, op: str) -> None:
    expr, cube_op = OPS[op]
    p = tmp_path / "fit_block.py"
    p.write_text(FIT.replace("{op}", op).replace("{expr}", expr).replace("{cube_op}", cube_op), encoding="utf-8")
    r = _build(p, tmp_path / op, process="shop:pla")
    (fit,) = r["print"]["fits"]
    assert fit["kind"] == "slip" and fit["clearance_mm"] == 0.3
    assert fit["built_median_mm"] == pytest.approx(0.3, abs=0.25 * fit["cell_mm"])
    cube = [o for o in r["print"]["objects"] if "cube" in o["parts"]][0]
    assert cube["size"][2] == pytest.approx(9.7, abs=0.5 * fit["cell_mm"])
