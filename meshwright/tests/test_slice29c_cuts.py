"""Slice 29c: cuts, holes and lettering as geometry. `Part.cut/union/intersect`, `Part.drill`
(with `report["holes"]`, an addition), `mw.text` as a 2D shape, `Part.engrave/emboss`, the
warnings `boolean_missed`, `text_overflow` and `shape_overflow`, an open part as an error, the
same bytes twice, and the speed targets (best of three against the brief's limits)."""

from __future__ import annotations

import importlib.util
import math
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO = Path(__file__).resolve().parent.parent
TARGETS = REPO / "tests" / "targets" / "29c-cuts" / "targets"


def _codes(report: dict) -> list[str]:
    return [w["code"] for w in report.get("warnings", [])]


def _build(tmp: Path, body: str, name: str = "cut_test") -> dict:
    script = tmp / f"{name}.py"
    script.write_text(
        "import meshwright as mw\n\n\ndef build(seed: int = 0) -> mw.Asset:\n" + body,
        encoding="utf-8",
    )
    report, _ = run_build(script, out_dir=tmp / "out", render="none")
    return report


def _load(path: Path):
    spec = importlib.util.spec_from_file_location(path.stem, path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def _best_of_three(fn) -> float:
    best = math.inf
    for _ in range(3):
        t0 = time.perf_counter()
        fn()
        best = min(best, time.perf_counter() - t0)
    return best


def test_text_is_a_2d_shape() -> None:
    s = mw.text("ANNA", 0.01)
    assert isinstance(s, mw.Shape2D)
    assert 0.0095 < s.height < 0.0125  # capitals 10 mm tall plus the stroke's width
    assert s.width > 3 * 0.006
    (x0, y0), (x1, y1) = s.bounds
    assert abs((x0 + x1) / 2) < 2e-5 and abs((y0 + y1) / 2) < 0.002  # centred
    polys = s.outlines()
    assert len(polys) >= 4  # A, N, N, A
    a_rings = [p for p in polys if len(p) == 2]
    assert a_rings, "an A has a hole"
    assert mw.text("ANNA", 0.01).outlines() == polys  # deterministic
    left = mw.text("ANNA", 0.01, align="left")
    assert abs(left.bounds[0][0]) < 0.002
    moved = s.move(0.01, 0.0)
    assert abs(moved.bounds[0][0] - (x0 + 0.01)) < 1e-12
    with pytest.raises(ValueError):
        mw.text("", 0.01)


def test_cut_union_intersect_build_closed(tmp_path: Path) -> None:
    report = _build(
        tmp_path,
        '    block = mw.box(0.04, 0.02, 0.03, color="#b08050", name="block").move(up=0.01)\n'
        '    rod = mw.cylinder(0.006, 0.05, sides=32, color="#304060")\n'
        '    cut = block.cut(rod.move(up=0.01), cap_color="#202020")\n'
        '    joined = mw.box(0.02, 0.02, 0.02, color="#507050", name="joined").union(mw.box(0.02, 0.02, 0.02, color="#705050").move(left=0.01, up=0.01)).move(left=0.05, up=0.01)\n'
        '    both = mw.box(0.02, 0.02, 0.02, color="#505070", name="both").intersect(mw.cylinder(0.012, 0.03, sides=32, color="#707050")).move(right=0.05, up=0.01)\n'
        '    return mw.asset("cuts", cut, joined, both, mw.allow("floating_parts", reason="three test pieces"))\n',
    )
    assert report["ok"], report.get("errors")
    codes = _codes(report)
    for bad in ("boolean_missed", "faceted_curve", "open_mesh", "non_manifold"):
        assert bad not in codes, report["warnings"]


def test_drill_lists_holes_in_report(tmp_path: Path) -> None:
    report = _build(
        tmp_path,
        '    plate = mw.box(0.06, 0.005, 0.03, color="#909090", name="plate").move(up=0.0025)\n'
        '    plate = plate.drill(0.004, on="top", at=[(-0.02, 0.0), (0.02, 0.0)])\n'
        '    plate = plate.drill(0.003, on="front", at=(0.0, 0.0), depth=0.01, countersink=0.0045)\n'
        '    return mw.asset("plate", plate)\n',
    )
    assert report["ok"], report.get("errors")
    holes = report["holes"]
    assert len(holes) == 3
    top = [h for h in holes if h["on"] == "top"]
    assert [h["diameter_mm"] for h in top] == [4.0, 4.0]
    assert all(h["through"] for h in top)
    assert sorted(round(h["at_m"][0], 4) for h in top) == [-0.02, 0.02]
    front = [h for h in holes if h["on"] == "front"][0]
    assert front["through"] is False and abs(front["depth_m"] - 0.01) < 1e-12
    assert abs(front["countersink_m"] - 0.0045) < 1e-12
    assert front["part"] == "plate"


def test_engrave_and_emboss_and_overflow(tmp_path: Path) -> None:
    report = _build(
        tmp_path,
        '    tag = mw.box(0.05, 0.004, 0.02, color="#c0a060", name="tag").move(up=0.002)\n'
        '    tag = tag.engrave(mw.text("ANNA", 0.008), 0.0008, on="top", color="#503010")\n'
        '    tag = tag.emboss(mw.text("15", 0.0025), 0.0006, on="front")\n'
        '    return mw.asset("tag", tag)\n',
    )
    assert report["ok"], report.get("errors")
    assert "text_overflow" not in _codes(report)
    over = _build(
        tmp_path,
        '    tag = mw.box(0.05, 0.004, 0.02, color="#c0a060", name="tag").move(up=0.002)\n'
        '    tag = tag.emboss(mw.text("TOO LONG FOR IT", 0.008), 0.0006, on="top")\n'
        '    return mw.asset("tag", tag)\n',
        name="over",
    )
    assert "text_overflow" in _codes(over)
    shape = _build(
        tmp_path,
        '    tag = mw.box(0.05, 0.004, 0.02, color="#c0a060", name="tag").move(up=0.002)\n'
        '    tag = tag.engrave(mw.circle(0.012), 0.001, on="top")\n'
        '    return mw.asset("tag", tag)\n',
        name="shape_over",
    )
    assert "shape_overflow" in _codes(shape), shape.get("errors")


def test_engrave_around_a_cylinder(tmp_path: Path) -> None:
    report = _build(
        tmp_path,
        '    can = mw.cylinder(0.03, 0.08, sides=64, color="#8090a0", name="can").move(up=0.04)\n'
        '    can = can.engrave(mw.text("MESH", 0.012), 0.0015, on="around")\n'
        '    return mw.asset("can", can)\n',
    )
    assert report["ok"], report.get("errors")
    assert "text_overflow" not in _codes(report)


def test_missed_cutter_warns(tmp_path: Path) -> None:
    report = _build(
        tmp_path,
        '    block = mw.box(0.04, 0.02, 0.03, color="#909090", name="block").move(up=0.01)\n'
        '    far = mw.box(0.01, 0.01, 0.01, color="#303030").move(left=1.0)\n'
        '    return mw.asset("missed", block.cut(far))\n',
    )
    assert report["ok"], report.get("errors")
    assert "boolean_missed" in _codes(report)


def test_intersect_of_apart_parts_is_an_error() -> None:
    # (An open part is an error too; every part the script API makes is closed, so that case is
    # tested in Rust, tests_slice29c::open_shape_is_an_error.)
    a = mw.box(0.02, 0.02, 0.02, color="#909090", name="a")
    b = mw.box(0.02, 0.02, 0.02, color="#303030").move(left=0.1)
    with pytest.raises(ValueError, match="do not overlap"):
        a.intersect(b)


def test_same_bytes_twice(tmp_path: Path) -> None:
    body = (
        '    block = mw.box(0.04, 0.02, 0.03, color="#909090", name="block").move(up=0.01)\n'
        '    block = block.drill(0.005, on="top").engrave(mw.text("A1", 0.008), 0.001, on="front")\n'
        '    return mw.asset("twice", block)\n'
    )
    script = tmp_path / "twice.py"
    script.write_text("import meshwright as mw\n\n\ndef build(seed: int = 0) -> mw.Asset:\n" + body, encoding="utf-8")
    run_build(script, out_dir=tmp_path / "a", render="none")
    run_build(script, out_dir=tmp_path / "b", render="none")
    assert (tmp_path / "a" / "twice.glb").read_bytes() == (tmp_path / "b" / "twice.glb").read_bytes()


NAME_TAG = REPO / "examples" / "print_name_tag.py"
STYLES = ("flat", "toon", "painted", "realistic")
LOOKS = ("storybook", "gritty", "clean_toy", "ink_wash", "poster", "pastel_toon", "weathered_realistic", "moody_painted")


@pytest.mark.parametrize("style,look", [(None, None)] + [(s, None) for s in STYLES] + [(None, lk) for lk in LOOKS])
def test_name_tag_example_builds_clean_in_every_style_and_look(style: str | None, look: str | None, tmp_path: Path) -> None:
    report, _ = run_build(NAME_TAG, out_dir=tmp_path / "out", render="none", style=style, look=look, quality="draft")
    assert report["ok"], report.get("errors")
    codes = [c for c in _codes(report) if not c.startswith("print_")]
    assert codes == [], report["warnings"]
    assert len(report["holes"]) == 1 and report["holes"][0]["diameter_mm"] == 5.0


def test_name_tag_example_prints_closed(tmp_path: Path) -> None:
    from meshwright import _print
    from meshwright._looks import _load_subject_asset

    asset = _load_subject_asset(NAME_TAG, 0)
    files, report, _ = _print.run(asset, tmp_path, {"format": "stl"}, False)
    codes = [w["code"] for w in report.get("warnings", [])]
    assert "print_open_parts" not in codes and "print_trapped_volume" not in codes
    assert report["volume_mm3"] > 60 * 22 * 3


def test_die_with_21_pips_under_one_second() -> None:
    die = _load(TARGETS / "die.py")
    die.build()
    assert _best_of_three(die.build) < 1.0


def test_cut_through_20k_triangles_under_half_a_second() -> None:
    # A lathe of 100 rings by 100 sides is about 20,000 triangles.
    prof = [(0.05 + 0.01 * math.sin(k / 6.0), 0.001 * k) for k in range(101)]
    vase = mw.lathe([(0.0, 0.0)] + prof + [(0.0, 0.1)], sides=100, name="vase")
    slot = mw.box(0.03, 0.02, 0.2).move(up=0.0)

    def go() -> None:
        vase.cut(slot)

    go()
    assert _best_of_three(go) < 0.5
