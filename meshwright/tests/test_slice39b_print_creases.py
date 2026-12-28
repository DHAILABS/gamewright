"""Slice 39b, item 2: a narrow gap in the crease where overlapping parts meet is advice, not a defect.

The chat-loop scripts that failed on `print_small_detail` in rc1's cold measurement build with no print
warning that is more than advice. A slot cut with `cut`, and a slot between two separate fins, narrower
than the process's minimum gap still warn.
"""

from __future__ import annotations

from pathlib import Path

import pytest

from meshwright._chat import apply_to_report
from meshwright._runner import run_build

REPO = Path(__file__).resolve().parent.parent
TARGETS = REPO / "tests" / "targets" / "39b-measure-findings" / "targets"


def _chat_build(script: Path, out: Path) -> dict:
    # As tools/chat_loop/chat_loop.py builds a round's script.
    rep, _ = run_build(script, out_dir=out, render="none", print_opts={"process": "fdm"})
    apply_to_report(rep, script)
    assert rep.get("ok"), rep.get("errors")
    return rep


def _real(rep: dict) -> list[dict]:
    return [w for w in (rep.get("print") or {}).get("warnings") or [] if not w.get("advice")]


@pytest.mark.parametrize(
    "name",
    [
        "chat_core_run1_chess_knight",
        "chat_core_run2_chess_knight",
        "chat_browse_run2_moose_cookie_cutter",
        "chat_core_run2_phone_stand",
    ],
)
def test_chat_loop_scripts_have_creases_as_advice(name: str, tmp_path: Path) -> None:
    rep = _chat_build(TARGETS / f"{name}.py", tmp_path / name)
    assert not _real(rep), [w["message"] for w in _real(rep)]
    crease = [w for w in rep["print"]["warnings"] if w["code"] == "print_crease"]
    assert len(crease) == 1 and crease[0]["advice"] is True and crease[0]["class"] == "print"
    w = crease[0]
    assert "part.union" in w["message"] and w["area_mm2"] > 0
    assert w["pairs"] and all(len(p["parts"]) == 2 for p in w["pairs"])


def test_crease_names_the_parts_that_meet(tmp_path: Path) -> None:
    rep = _chat_build(TARGETS / "chat_core_run1_chess_knight.py", tmp_path / "k")
    w = next(w for w in rep["print"]["warnings"] if w["code"] == "print_crease")
    pairs = {tuple(sorted(p["parts"])) for p in w["pairs"]}
    assert ("head", "neck") in pairs
    assert "'neck' and 'head'" in w["message"] or "'head' and 'neck'" in w["message"]


def test_print_step_gap_within_a_cell_of_the_limit_is_advice(tmp_path: Path) -> None:
    rep = _chat_build(TARGETS / "chat_browse_run1_chess_knight.py", tmp_path / "k1")
    assert not _real(rep), [w["message"] for w in _real(rep)]
    w = next(w for w in rep["print"]["warnings"] if w["code"] == "print_small_detail")
    assert w["advice"] is True and w["near_limit"] is True and w["source"] == "print_step"
    assert "resolution_mm=" in w["message"] and "exactly" in w["message"]


SLOT = '''
import meshwright as mw

MM = 0.001


def build(seed: int = 0) -> mw.Asset:
    block = mw.box(20 * MM, 10 * MM, 10 * MM, color="#3a6f8f", name="block").place("bottom", at=mw.ORIGIN)
    cutter = mw.box(0.25 * MM, 6 * MM, 12 * MM, color="#3a6f8f", name="slot").place("bottom", at=(0, 4 * MM, 0))
    return mw.asset("slotted", block.cut(cutter), print=mw.print(process="fdm"))
'''

FINS = '''
import meshwright as mw

MM = 0.001


def build(seed: int = 0) -> mw.Asset:
    base = mw.box(20 * MM, 3 * MM, 10 * MM, color="#3a6f8f", name="base").place("bottom", at=mw.ORIGIN)
    a = mw.box(3 * MM, 8 * MM, 10 * MM, color="#3a6f8f", name="fin_a").place("bottom", at=(-1.625 * MM, 2 * MM, 0))
    b = mw.box(3 * MM, 8 * MM, 10 * MM, color="#3a6f8f", name="fin_b").place("bottom", at=(1.625 * MM, 2 * MM, 0))
    return mw.asset("fins", base, a, b, print=mw.print(process="fdm"))
'''


@pytest.mark.parametrize("name,text", [("slotted", SLOT), ("fins", FINS)])
def test_a_slot_made_on_purpose_still_warns(name: str, text: str, tmp_path: Path) -> None:
    p = tmp_path / f"{name}.py"
    p.write_text(text, encoding="utf-8")
    rep = _chat_build(p, tmp_path / name)
    codes = [w["code"] for w in _real(rep)]
    assert "print_small_detail" in codes, rep["print"]["warnings"]
    small = next(w for w in _real(rep) if w["code"] == "print_small_detail")
    assert small["source"] == "model" and small["gap_area_mm2"] > 20
    # The slot's walls are never a crease (a fin may meet the base in one at the slot's bottom).
    for w in rep["print"]["warnings"]:
        if w["code"] == "print_crease":
            assert all("slot" not in p["parts"] and set(p["parts"]) != {"fin_a", "fin_b"} for p in w["pairs"])
            assert w["area_mm2"] < 0.1 * small["gap_area_mm2"]
