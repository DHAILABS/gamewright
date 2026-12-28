"""Slice 39b, item 4: library entries placed in an asset give no collision_loose the agent cannot fix."""

from __future__ import annotations

from pathlib import Path

import meshwright as mw
from meshwright import _core
from meshwright._library import Library
from meshwright._nest import fold_library_warnings
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
SEED_LIBRARY = REPO_ROOT / "library"

# A stall furnished from the library, enough pieces that `collision="auto"` must merge down to 16.
FURNISHED = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    lib = mw.library()
    unit = lib.asset("market_stall").build(seed).group("market_stall_unit")
    small = lib.asset("barrel").build(seed).group("barrel_small").scale(0.6).place("bottom", at=(1.9, 0, 0.9))
    big = lib.asset("barrel").build(seed + 1).group("barrel_big").place("bottom", at=(-1.9, 0, 0.6))
    chest = lib.asset("loot_chest").build(seed).group("chest").place("bottom", at=(0.0, 0, 1.2))
    churn = lib.asset("milk_churn").build(seed).group("churn").place("bottom", at=(-1.0, 0, 1.3))
    stump = lib.asset("anvil_stump").build(seed).group("stump").place("bottom", at=(1.0, 0, 1.4))
    return mw.asset("stall_furnished", unit, small, big, chest, churn, stump, apart=True,
                    collision="auto", budget=40000)
'''

BARREL = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    lib = mw.library()
    floor = mw.box(3.0, 0.1, 3.0, color="#777068", name="floor").place("bottom", at=mw.ORIGIN)
    b = lib.asset("barrel").build(seed).group("barrel_small").scale(0.7).place("bottom", at=floor.at("top"))
    crates = [mw.box(0.4, 0.4, 0.4, color="#8a6a40", name=f"crate_{i}").place("bottom", at=(-1.2 + 0.5 * i, 0.1, 1.2))
              for i in range(5)]
    return mw.asset("yard", floor, b, *crates, collision="auto", max_colliders=4, budget=4000)
'''


def _build(tmp_path: Path, name: str, text: str) -> dict:
    p = tmp_path / f"{name}.py"
    p.write_text(text, encoding="utf-8")
    rep, _ = run_build(p, out_dir=tmp_path / name, render="none", library_dir=SEED_LIBRARY, timeout=600)
    assert rep.get("ok"), rep.get("errors")
    return rep


def _codes(rep: dict) -> list[str]:
    return [w.get("code") for w in rep.get("warnings") or []]


def test_furnished_market_stall_has_no_loose_collider(tmp_path: Path) -> None:
    rep = _build(tmp_path, "stall", FURNISHED)
    assert "collision_loose" not in _codes(rep), [w["message"] for w in rep["warnings"]]
    col = rep["collision"]
    # Every merge left would have made a loose box, so the stall keeps more shapes and says so.
    assert len(col["shapes"]) > 16
    assert "max_colliders=16" in col["over_max"]


def test_placed_library_barrel_has_no_loose_collider(tmp_path: Path) -> None:
    rep = _build(tmp_path, "yard", BARREL)
    assert "collision_loose" not in _codes(rep), [w["message"] for w in rep["warnings"]]


def test_market_stall_entry_alone_stays_within_its_colliders(tmp_path: Path) -> None:
    rep, _ = run_build(SEED_LIBRARY / "market_stall" / "asset.py", out_dir=tmp_path / "ms", render="none",
                       library_dir=SEED_LIBRARY, entry_kind="asset", part_name="market_stall", timeout=600)
    assert rep.get("ok") and rep.get("clean")
    assert len(rep["collision"]["shapes"]) <= 16 and "over_max" not in rep["collision"]


def test_collision_warning_on_a_library_shape_folds_by_the_parts_it_covers() -> None:
    _core._reset_nested()
    Library(SEED_LIBRARY).asset("barrel").build(0).group("b1")
    mw.asset("own", mw.box(1, 1, 1, color="#777777", name="thing")).group("mine")
    check = {
        "warnings": [
            {"code": "collision_loose", "class": "advice", "part": "b1_col_2", "message": "loose b1"},
            {"code": "collision_loose", "class": "advice", "part": "mixed_col", "message": "loose mixed"},
        ],
        "collision": {
            "mode": "auto",
            "shapes": [
                {"name": "b1_col_2", "type": "box", "parts": ["b1_body", "b1_hoop_mid"]},
                {"name": "mixed_col", "type": "box", "parts": ["b1_body", "thing"]},
            ],
        },
    }
    out = fold_library_warnings(check)["warnings"]
    assert out[0]["from_library"] is True and out[0]["library"] == "barrel"
    assert out[0]["parts"] == ["b1_body", "b1_hoop_mid"]
    # A shape over the agent's own part as well stays as it was.
    assert out[1]["part"] == "mixed_col" and "from_library" not in out[1]
