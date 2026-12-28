"""Slice 39b, item 5: a union of flush parts is closed, and a boolean says which step made an open input."""

from __future__ import annotations

from pathlib import Path

from meshwright._runner import run_build

REPO = Path(__file__).resolve().parent.parent
TARGETS = REPO / "tests" / "targets" / "39b-measure-findings" / "targets"


def test_enclosure_base_builds_closed_with_chained_unions(tmp_path: Path) -> None:
    # Haiku's enclosure through the hosted service: floor.union(wall_front).union(wall_back).
    rep, _ = run_build(TARGETS / "hosted_enclosure_union.py", out_dir=tmp_path / "enc", render="none",
                       print_opts={"process": "fdm"})
    assert rep["ok"], rep.get("errors")
    pr = rep["print"]
    assert not [w for w in pr["warnings"] if not w.get("advice")], pr["warnings"]
    assert not [w for w in rep["warnings"] if w["code"].startswith("print_")]


FLUSH = '''
import meshwright as mw

MM = 0.001


def build(seed: int = 0) -> mw.Asset:
    a = mw.box(10 * MM, 10 * MM, 10 * MM, color="#777777", name="a").place("bottom", at=mw.ORIGIN)
    b = mw.box(10 * MM, 10 * MM, 10 * MM, color="#777777", name="b").place("bottom", at=a.at("top"))
    c = mw.box(4 * MM, 4 * MM, 4 * MM, color="#777777", name="c").place("bottom", at=b.at("top"))
    pocket = mw.box(4 * MM, 3 * MM, 4 * MM, color="#777777", name="pocket").place("top", at=a.at("top").move(left=2 * MM))
    stack = a.cut(pocket).union(b).union(c).named("stack")
    return mw.asset("stack", stack, print=mw.print(process="fdm"))
'''


def test_stacked_cubes_and_a_level_cut_print_exactly(tmp_path: Path) -> None:
    p = tmp_path / "stack.py"
    p.write_text(FLUSH, encoding="utf-8")
    rep, _ = run_build(p, out_dir=tmp_path / "stack", render="none", print_opts={"process": "fdm"})
    assert rep["ok"], rep.get("errors")
    # One closed part: printed exactly, as its own triangles.
    assert rep["print"]["method"] == "exact", rep["print"].get("grid_reason")
    assert not [w for w in rep["print"]["warnings"] if w["code"] in ("print_not_solid", "print_floating")]


OPEN_MERGE = '''
from pathlib import Path

import meshwright as mw

HERE = Path(__file__).parent


def build(seed: int = 0) -> mw.Asset:
    (HERE / "sheet.obj").write_text("v 0 0 0\\nv 0.1 0 0\\nv 0.1 0.1 0\\nv 0 0.1 0\\nf 1 2 3\\nf 1 3 4\\n")
    sheet = mw.mesh(str(HERE / "sheet.obj"), name="sheet")
    box = mw.box(0.1, 0.1, 0.1, color="#777777", name="box").place("bottom", at=mw.ORIGIN)
    lump = mw.merge("lump", box, sheet)
    other = mw.box(0.05, 0.05, 0.05, color="#777777", name="other").place("bottom", at=(0, 0.1, 0))
    return mw.asset("open_merge", lump.union(other))
'''


def test_refusal_names_the_step_that_made_the_open_input(tmp_path: Path) -> None:
    p = tmp_path / "open_merge.py"
    p.write_text(OPEN_MERGE, encoding="utf-8")
    rep, _ = run_build(p, out_dir=tmp_path / "om", render="none")
    assert not rep["ok"]
    msg = rep["errors"][0]["message"]
    assert 'part "lump"' in msg and "the result of an earlier union, cut, intersect or mw.merge" in msg
    assert "not a closed solid" in msg
