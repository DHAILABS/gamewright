"""Slice 29b, stages 3 and 4: fits that work in the chosen material (`mw.fit`), holes true to size
(`mw.hole`), text checked against the material, and painted detail turned into relief or reported
lost (`report["print"]["lost_detail"]`)."""

from __future__ import annotations

from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

FIT = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    # A 20 x 10 x 20 mm block, and a 10 mm cube on a hinge resting on its top.
    block = mw.box(0.02, 0.01, 0.02, color="#808080", name="block")
    cube = mw.box(0.01, 0.01, 0.01, color="#a04030", name="cube").place("bottom", at=(0, 0.005, 0))
    lid = mw.group("lid", cube).hinge((0, 0.01, -0.005), about="right", max=90)
    return mw.asset("fit_block", block, lid, mw.fit("{kind}", lid, block{extra}){allow})
'''


def _fit_script(tmp: Path, kind: str = "slip", extra: str = "", allow: str = "") -> Path:
    p = tmp / "fit_block.py"
    p.write_text(FIT.replace("{kind}", kind).replace("{extra}", extra).replace("{allow}", allow), encoding="utf-8")
    return p


def _build(script: Path, out: Path, **opts):
    opts.setdefault("format", "stl")
    report, _ = run_build(script, out_dir=out, render="none", print_opts=opts)
    assert report["ok"], report.get("errors")
    return report


def test_mw_fit_and_hole_check_their_arguments() -> None:
    a = mw.box(0.01, 0.01, 0.01, color="#808080", name="a")
    f = mw.fit("slip", a, "b")
    assert f["kind"] == "slip" and f["a"] == ["a"] and f["b"] == ["b"]
    assert mw.fit("hinge", a, "b")["kind"] == "hinge_in_place"
    with pytest.raises(ValueError, match="unknown kind"):
        mw.fit("glue", a, "b")
    with pytest.raises(ValueError, match="named part"):
        mw.fit("slip", mw.box(0.01, 0.01, 0.01, color="#808080"), "b")
    h = mw.hole(2.0, at=(0, 0, 0), axis="front", part="plate")
    assert h["axis"] == [0.0, 0.0, 1.0] and h["part"] == ["plate"]
    with pytest.raises(ValueError, match="axis"):
        mw.hole(2.0, at=(0, 0, 0), axis="sideways")
    with pytest.raises(ValueError, match="diameter_mm"):
        mw.hole(0.0, at=(0, 0, 0))


def test_slip_fit_clearance_follows_the_material(tmp_path: Path) -> None:
    script = _fit_script(tmp_path)
    built = {}
    for oid, want in (("resin_standard", 0.15), ("pla", 0.3)):
        r = _build(script, tmp_path / oid, process=f"shop:{oid}")
        fit = r["print"]["fits"][0]
        assert fit["kind"] == "slip" and fit["clearance_mm"] == want
        assert fit["built_median_mm"] == pytest.approx(want, abs=0.25 * fit["cell_mm"])
        # The cube printed apart, the clearance cut from its face on the block.
        cube = [o for o in r["print"]["objects"] if "cube" in o["parts"]][0]
        assert cube["size"][2] == pytest.approx(10.0 - want, abs=0.5 * fit["cell_mm"])
        built[oid] = cube["size"][2]
    assert built["resin_standard"] > built["pla"]
    # Its own clearance wins over the offer's.
    r = _build(_fit_script(tmp_path, extra=", clearance_mm=0.5"), tmp_path / "own", process="shop:pla")
    assert r["print"]["fits"][0]["clearance_mm"] == 0.5


def test_fit_without_a_shop_uses_the_process_clearance(tmp_path: Path) -> None:
    r = _build(_fit_script(tmp_path), tmp_path / "out", process="fdm")
    assert r["print"]["fits"][0]["clearance_mm"] == 0.3
    assert "shop" not in r["print"] and "quote" not in r["print"]


def test_hinge_in_place_prints_assembled_with_its_gap(tmp_path: Path) -> None:
    script = _fit_script(tmp_path, kind="hinge_in_place")
    r = _build(script, tmp_path / "ok", process="shop:pla")
    pr = r["print"]
    fit = pr["fits"][0]
    assert fit["printed_in_place"] and fit["clearance_mm"] == 0.5
    assert len(pr["objects"]) == 1, "printed assembled, as one object"
    codes = {w["code"] for w in pr["warnings"]}
    assert "print_floating" not in codes and "print_fit_fuses" not in codes
    assert fit["built_median_mm"] == pytest.approx(0.5, abs=0.25 * fit["cell_mm"])
    # A gap under what the material keeps open fuses.
    r = _build(_fit_script(tmp_path, kind="hinge_in_place", extra=", clearance_mm=0.2"), tmp_path / "tight", process="shop:pla")
    assert any(w["code"] == "print_fit_fuses" for w in r["warnings"])


def test_fit_naming_a_missing_part_is_an_error(tmp_path: Path) -> None:
    p = tmp_path / "bad.py"
    p.write_text(
        "import meshwright as mw\n\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    a = mw.box(0.01, 0.01, 0.01, color='#808080', name='a')\n"
        "    return mw.asset('bad', a, mw.fit('slip', a, 'nothing'))\n",
        encoding="utf-8",
    )
    report, _ = run_build(p, out_dir=tmp_path / "out", render="none", print_opts={"format": "stl"})
    assert not report["ok"] and report["errors"][0]["code"] == "invalid_print"
    assert "nothing" in report["errors"][0]["message"]
    # Without printing, mw.fit changes nothing (the glb builds as without it).
    report, _ = run_build(p, out_dir=tmp_path / "glb", render="none")
    assert report["ok"] and "print" not in report


HOLE = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    plate = mw.box(0.02, 0.003, 0.02, color="#808080", name="plate")
    return mw.asset("hole_plate", plate, mw.hole(2.0, at=(0, 0.0015, 0), axis="up", part=plate))
'''


def test_holes_true_to_size_after_compensation(tmp_path: Path) -> None:
    p = tmp_path / "hole_plate.py"
    p.write_text(HOLE, encoding="utf-8")
    for oid, comp in (("pla", 0.2), ("resin_standard", 0.05)):
        r = _build(p, tmp_path / oid, process=f"shop:{oid}")
        hole = r["print"]["holes"][0]
        assert hole["diameter_mm"] == 2.0 and hole["compensation_mm"] == comp
        assert hole["cut_mm"] == pytest.approx(2.0 + comp)
        assert hole["measured_mm"] == pytest.approx(2.0 + comp, abs=0.03)
        assert hole["expected_print_mm"] == pytest.approx(2.0, abs=0.03)
        # The hole goes through: 2.2 mm less material in a 3 mm plate.
        assert r["print"]["volume_mm3"] == pytest.approx(20 * 20 * 3 - 3.14159 * (1 + comp / 2) ** 2 * 3, rel=0.01)


TEXT = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    plate = mw.box(0.03, 0.003, 0.02, color="#808080", name="plate")
    # Modelled letters: a 0.3 mm stroke standing 0.2 mm proud of the plate's top.
    label = mw.box(0.0003, 0.0002, 0.01, color="#202020", name="label").place("bottom", at=(-0.008, 0.0015, 0))
    plate = plate.text("OK", on="top", height=0.006, at=(0.006, 0))
    return mw.asset("text_plate", plate, label)
'''


def test_text_checked_against_the_material(tmp_path: Path) -> None:
    p = tmp_path / "text_plate.py"
    p.write_text(TEXT, encoding="utf-8")
    pla = _build(p, tmp_path / "pla", process="shop:pla")
    texts = {t["kind"]: t for t in pla["print"]["text"]}
    modelled = texts["modelled"]
    assert modelled["part"] == "label" and modelled["stroke_mm"] == pytest.approx(0.3, abs=0.05)
    assert modelled["ok"] is False and modelled["needs_stroke_mm"] == 0.6
    msgs = [w["message"] for w in pla["print"]["warnings"] if w["code"] == "print_text_small"]
    assert any("label" in m and "0.6 mm" in m for m in msgs)
    # The text decal is raised by the height that works in PLA (its strokes are 0.81 mm).
    decal = [t for t in pla["print"]["text"] if t["kind"].startswith("decal")][0]
    assert decal["kind"] == "decal raised" and decal["relief_mm"] == 0.6 and decal["ok"] is True
    resin = _build(p, tmp_path / "resin", process="shop:resin_standard")
    modelled = [t for t in resin["print"]["text"] if t["kind"] == "modelled"][0]
    assert modelled["ok"] is True and modelled["needs_stroke_mm"] == 0.15
    # Raised text adds material; text_relief=0 leaves it as colour (lost in one colour).
    flat = _build(p, tmp_path / "flat", process="shop:pla", text_relief=0)
    assert pla["print"]["volume_mm3"] > flat["print"]["volume_mm3"] + 1.0
    lost = [e for e in flat["print"]["lost_detail"] if e.get("detail", "").startswith("text")]
    assert lost and "colour only" in lost[0]["reason"]


RELIEF = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    mat = mw.material("terracotta", tint="#b5422e", wear=0.18, grime=0.16, seed=seed)
    ball = mw.cylinder(0.1, 0.2, sides=48, color="#b5422e", material=mat, name="ball")
    return mw.asset("relief_ball", ball)
'''


def test_painted_detail_becomes_relief_or_is_reported_lost(tmp_path: Path) -> None:
    p = tmp_path / "relief_ball.py"
    p.write_text(RELIEF, encoding="utf-8")
    resin = _build(p, tmp_path / "resin", process="shop:resin_standard", height_mm=50)
    kept = resin["print"]["relief"]["kept"]
    assert resin["print"]["relief"]["applied"] is True
    assert any(e["part"] == "ball" and e["kept"] == "relief" and 0.1 <= e["relief_mm"] < 0.4 for e in kept)
    pla = _build(p, tmp_path / "pla", process="shop:pla", height_mm=50)
    lost = [e for e in pla["print"]["lost_detail"] if e.get("part") == "ball"]
    assert lost and "under the 0.4 mm minimum detail" in lost[0]["reason"]
    assert pla["print"]["relief"]["applied"] is False
    # The relief changes the solid; relief=False gives the plain sphere.
    plain = _build(p, tmp_path / "plain", process="shop:resin_standard", height_mm=50, relief=False)
    assert plain["print"]["triangles"] != resin["print"]["triangles"]
    assert "lost_detail" not in plain["print"]
    # Without a shop (slice 29's processes) nothing is displaced and nothing reported.
    old = _build(p, tmp_path / "old", process="resin", height_mm=50)
    assert "lost_detail" not in old["print"] and "relief" not in old["print"]


def test_target_strongbox_slip_lid_in_two_materials(tmp_path: Path) -> None:
    script = Path(__file__).resolve().parent.parent / "tests" / "targets" / "29b-print-shop" / "targets" / "strongbox_slip.py"
    gaps = {}
    for oid in ("resin_standard", "pla"):
        r = _build(script, tmp_path / oid, process=f"shop:{oid}")
        pr = r["print"]
        fit = pr["fits"][0]
        gaps[oid] = fit["built_median_mm"]
        assert fit["built_median_mm"] == pytest.approx(fit["clearance_mm"], abs=0.25 * fit["cell_mm"])
        codes = {w["code"] for w in pr["warnings"]}
        assert "print_floating" not in codes and "print_not_solid" not in codes
        assert len(pr["objects"]) == 2 and pr["quote"]["price"] > 0
    assert gaps["resin_standard"] < gaps["pla"]
