"""Slice 38b, stage 1: a library asset placed inside your own asset with one call."""

from __future__ import annotations

from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _core
from meshwright._library import Library
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
SEED_LIBRARY = REPO_ROOT / "library"

STALL = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    lib = mw.library()
    barrel = lib.asset("barrel")
    top = mw.box(2.0, 0.06, 1.0, color="#8a6a40", name="counter").place("bottom", at=(0, 0.9, 0))
    legs = [mw.box(0.08, 0.9, 0.08, color="#6a4a30", name=f"leg_{i}").place("bottom", at=(x, 0, z))
            for i, (x, z) in enumerate([(-0.9, -0.4), (0.9, -0.4), (-0.9, 0.4), (0.9, 0.4)])]
    left = barrel.build(seed).group("barrel_left").place("bottom", at=(-0.6, 0.96, 0))
    right = barrel.build(seed + 1).group("barrel_right").place("bottom", at=(0.6, 0.96, 0))
    chest = lib.asset("loot_chest").build(seed).group("chest").place("bottom", at=(0, 0.96, 0))
    return mw.asset("stall", top, *legs, left, right, chest, budget=8000)
'''


def _write(tmp_path: Path, text: str, name: str = "s.py") -> Path:
    p = tmp_path / name
    p.write_text(text, encoding="utf-8")
    return p


def _barrel() -> mw.Asset:
    _core._reset_nested()
    return Library(SEED_LIBRARY).asset("barrel").build(0)


def _part_names(report: dict) -> list[str]:
    return [p["name"] for p in report.get("parts", [])] if isinstance(report.get("parts"), list) else []


def test_stall_with_two_barrels_and_a_chest_builds_without_collisions(tmp_path: Path) -> None:
    report, _ = run_build(_write(tmp_path, STALL), out_dir=tmp_path / "out", render="none", library_dir=SEED_LIBRARY)
    assert report["ok"] is True, report["errors"]
    text = (tmp_path / "out" / "report.json").read_text()
    for name in ("barrel_left_body", "barrel_right_body", "barrel_left_hoop_mid", "chest_loot", "chest_lid_board_0"):
        assert f'"{name}"' in text, name
    assert {"name": "barrel", "kind": "asset"} in report["library"]
    assert {"name": "loot_chest", "kind": "asset"} in report["library"]
    # The chest's socket is usable under its prefixed name, at its place in the stall.
    assert '"stall/chest/chest_loot"' in text
    # At most one folded warning per library entry and code.
    seen = [(w.get("library"), w["code"]) for w in report["warnings"] if w.get("from_library")]
    assert len(seen) == len(set(seen))


def test_an_asset_given_as_a_part_becomes_a_group_named_after_it() -> None:
    b = _barrel()
    floor = mw.box(2, 0.1, 2, color="#777777", name="floor")
    outer = mw.asset("yard", floor, b)
    names = [p.name for p in outer.parts]
    assert "barrel_body" in names and "barrel_lid" in names
    grouped = mw.group("goods", b)
    assert grouped.name == "goods"
    assert mw.asset("yard2", floor, grouped).triangles == outer.triangles


def test_two_copies_need_two_names_and_say_so() -> None:
    b = _barrel()
    floor = mw.box(2, 0.1, 2, color="#777777", name="floor")
    with pytest.raises(ValueError) as exc:
        mw.asset("yard", floor, b, b)
    assert '.group("barrel_2")' in str(exc.value)
    ok = mw.asset("yard", floor, b.group("barrel_a"), b.group("barrel_b").move(right=1))
    names = [p.name for p in ok.parts]
    assert "barrel_a_body" in names and "barrel_b_body" in names


def test_the_group_moves_turns_places_and_scales_as_any_group() -> None:
    b = _barrel()
    g = b.group("keg")
    w, h, d = g.size
    placed = g.place("bottom", at=(1.0, 0.5, 0.0))
    lo, hi = placed.bounds
    assert lo.y == pytest.approx(0.5, abs=1e-6)
    assert (lo.x + hi.x) / 2 == pytest.approx(1.0, abs=1e-3)
    big = g.scale(2)
    assert big.size[1] == pytest.approx(2 * h, rel=1e-6)
    lying = g.turn(90, about="front")
    assert lying.size[0] == pytest.approx(h, rel=1e-3)
    moved = g.move(up=0.25)
    assert moved.bounds[0].y == pytest.approx(g.bounds[0].y + 0.25, abs=1e-6)


def test_colours_travel_and_style_budget_palette_yield_to_the_outer_asset(tmp_path: Path) -> None:
    script = _write(
        tmp_path,
        "import meshwright as mw\n"
        "def inner():\n"
        "    pal = mw.palette({'red': '#c03020'})\n"
        "    return mw.asset('lamp', mw.box(0.2, 0.4, 0.2, color=pal.red, name='shade'), budget=2, style='toon', palette=pal)\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    floor = mw.box(1, 0.1, 1, color='#777777', name='floor')\n"
        "    lamp = inner().group('lamp').place('bottom', at=floor.at('top'))\n"
        "    return mw.asset('room', floor, lamp, budget=1000)\n",
    )
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert report["ok"] is True, report["errors"]
    codes = [w["code"] for w in report["warnings"]]
    assert "over_budget" not in codes  # the inner budget of 2 does not come along
    assert report.get("style", "flat") == "flat"  # nor its style
    outer = None
    ns: dict = {}
    exec(script.read_text(), ns)
    outer = ns["build"]()
    shade = next(p for p in outer.parts if p.name == "lamp_shade")
    assert "c03020" in repr(shade).lower()


def test_allowances_come_along_for_the_inner_pieces_only(tmp_path: Path) -> None:
    script = _write(
        tmp_path,
        "import meshwright as mw\n"
        "def inner():\n"
        "    a = mw.box(0.2, 0.2, 0.2, color='#888888', name='a')\n"
        "    b = mw.box(0.2, 0.2, 0.2, color='#888888', name='b').move(right=1)\n"
        "    mw.allow('floating_parts', reason='two loose stones')\n"
        "    return mw.asset('stones', a, b)\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    return mw.asset('yard', inner().group('pile'))\n",
    )
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert report["ok"] is True, report["errors"]
    assert "floating_parts" not in [w["code"] for w in report["warnings"]]
    allows = report.get("allowances") or []
    assert any(a.get("used") for a in allows), allows


def test_an_asset_with_a_skeleton_is_refused_with_a_way_out() -> None:
    sk = mw.skeleton("rig", [mw.bone("hip", (0, 0.5, 0), (0, 1.0, 0))])
    body = mw.box(0.2, 0.5, 0.2, color="#888888", name="body").place("bottom", at=(0, 0.5, 0))
    creature = mw.asset("imp", body, sk)
    with pytest.raises(ValueError, match="skeleton"):
        creature.group("imp")


def test_library_builds_are_recorded_with_their_entry() -> None:
    _core._reset_nested()
    lib = Library(SEED_LIBRARY)
    lib.asset("barrel").build(0).group("keg")
    mw.box(1, 1, 1, color="#777777", name="x")
    plain = mw.asset("plain", mw.box(1, 1, 1, color="#777777", name="y"))
    plain.group("other")
    recs = _core._nested_assets()
    assert [(r["group"], r["asset"], r["library"]) for r in recs] == [
        ("keg", "barrel", "barrel"),
        ("other", "plain", None),
    ]
    assert "keg_body" in recs[0]["names"]
    _core._reset_pending_checks()
    assert _core._nested_assets() == []


def test_the_library_chapter_example_builds_clean(tmp_path: Path) -> None:
    import re

    from meshwright import _guides as g

    body = g.body("library")
    section = body.split("## A Library Asset Inside Yours", 1)[1]
    code = re.search(r"```python\n(.*?)```", section, re.S).group(1)
    report, _ = run_build(
        _write(tmp_path, "import meshwright as mw\n\n\n" + code), out_dir=tmp_path / "out", render="none",
        library_dir=SEED_LIBRARY,
    )
    assert report["ok"] is True, report["errors"]
    assert report["warnings"] == [], report["warnings"]


def test_every_game_pack_without_the_library_says_how_to_place_an_entry() -> None:
    from meshwright import _packs

    for pid in _packs.PURPOSE_IDS:
        for sid in (None, *_packs.STYLE_IDS):
            text = _packs.pack_text(pid, sid)
            assert "`search_library`" in text and '.group("barrel_left")' in text, (pid, sid)
