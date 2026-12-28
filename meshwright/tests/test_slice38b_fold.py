"""Slice 38b, stage 2: advice warnings from library parts are folded, one per entry and code."""

from __future__ import annotations

from pathlib import Path

import meshwright as mw
from meshwright import _core
from meshwright._library import Library
from meshwright._nest import fold_library_warnings
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
SEED_LIBRARY = REPO_ROOT / "library"

TOON_STALL = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    lib = mw.library()
    barrel = lib.asset("barrel")
    top = mw.box(2.0, 0.06, 1.0, color="#8a6a40", name="counter").place("bottom", at=(0, 0.9, 0))
    legs = [mw.box(0.08, 0.9, 0.08, color="#6a4a30", name=f"leg_{i}").place("bottom", at=(x, 0, z))
            for i, (x, z) in enumerate([(-0.9, -0.4), (0.9, -0.4), (-0.9, 0.4), (0.9, 0.4)])]
    left = barrel.build(seed).group("barrel_left").place("bottom", at=(-1.4, 0, 0))
    right = barrel.build(seed + 1).group("barrel_right").place("bottom", at=(1.4, 0, 0))
    # Slice 39b: toon_banding judges only parts broad on the sheet, and a chest on the counter is
    # too small among the stall for its boards to be judged; a big chest before the stall keeps
    # library advice to fold.
    goods = lib.asset("loot_chest").build(seed).group("chest").scale(2.5).place("bottom", at=(0, 0, 1.6))
    return mw.asset("stall", top, *legs, left, right, goods, apart=True, budget=8000)
'''


def _placed() -> None:
    _core._reset_nested()
    lib = Library(SEED_LIBRARY)
    lib.asset("barrel").build(0).group("b1")
    lib.asset("barrel").build(1).group("b2")
    mw.asset("own", mw.box(1, 1, 1, color="#777777", name="thing")).group("mine")


def _adv(code: str, part: str) -> dict:
    return {"code": code, "message": f"{code} on {part}", "part": part, "class": "advice"}


def test_advice_on_library_parts_folds_into_one_per_entry_and_code() -> None:
    _placed()
    check = {
        "warnings": [
            _adv("toon_banding", "b1_body"),
            _adv("toon_banding", "b2_lid"),
            _adv("toon_banding", "b1_bung"),
            _adv("hidden_parts", "b1_hoop_mid"),
            _adv("toon_banding", "counter"),
        ]
    }
    out = fold_library_warnings(check)["warnings"]
    assert [w["code"] for w in out] == ["toon_banding", "hidden_parts", "toon_banding"]
    f = out[0]
    assert f["from_library"] is True and f["library"] == "barrel" and f["class"] == "advice"
    assert f["count"] == 3 and f["groups"] == ["b1", "b2"]
    assert f["parts"] == ["b1_body", "b2_lid", "b1_bung"]
    assert "'barrel'" in f["message"] and "toon_banding on b1_body" in f["message"]
    assert out[2] == _adv("toon_banding", "counter")  # the caller's own part stays as it was


def test_defects_mixed_parts_and_plain_assets_are_not_folded() -> None:
    _placed()
    defect = {"code": "floating_parts", "message": "m", "class": "defect",
              "clusters": [{"parts": ["b1_body"]}, {"parts": ["b2_body"]}]}
    mixed = {"code": "coplanar_overlap", "message": "m", "class": "advice", "parts": ["b1_lid", "counter"]}
    plain = _adv("toon_banding", "mine_thing")  # an asset not from the library
    check = {"warnings": [defect, mixed, plain]}
    assert fold_library_warnings(check)["warnings"] == [defect, mixed, plain]


def test_pieces_made_by_a_library_part_fold_too() -> None:
    _core._reset_nested()
    frame = Library(SEED_LIBRARY).part("leg_frame")(width=1.0, depth=0.6, height=0.8)
    names = [p.name for p in mw.asset("t", frame).parts]
    check = {"warnings": [_adv("toon_banding", n) for n in names] + [_adv("toon_banding", "counter")]}
    out = fold_library_warnings(check)["warnings"]
    assert len(out) == 2
    assert out[0]["library"] == "leg_frame" and out[0]["count"] == len(names)
    assert out[0]["groups"] == [frame.name]


def test_nothing_changes_without_a_placed_library_asset() -> None:
    _core._reset_nested()
    check = {"warnings": [_adv("toon_banding", "b1_body")], "ok": True}
    assert fold_library_warnings(dict(check)) == check


def test_toon_stall_has_no_flood_from_library_parts(tmp_path: Path) -> None:
    script = tmp_path / "stall.py"
    script.write_text(TOON_STALL, encoding="utf-8")
    # toon_banding is measured on the sheet's views, so this build renders the sheet.
    report, _ = run_build(script, out_dir=tmp_path / "out", render="sheet", library_dir=SEED_LIBRARY, style="toon")
    assert report["ok"] is True, report["errors"]
    lib_parts = ("barrel_left_", "barrel_right_", "chest_")
    for w in report["warnings"]:
        if w.get("from_library"):
            assert w["library"] in ("barrel", "loot_chest")
            continue
        if w.get("class") == "advice":
            named = [w.get("part")] + list(w.get("parts") or [])
            assert not any(isinstance(n, str) and n.startswith(lib_parts) for n in named), w
    keys = [(w.get("library"), w["code"]) for w in report["warnings"] if w.get("from_library")]
    assert len(keys) == len(set(keys))
    assert keys, "the chest's toon advice should come folded"
