"""Slice 29b, stages 1 and 2: a print shop's catalogue (profiles, `process="shop:<offer>"`, the
offer's limits judging the checks), a price at once (`report["print"]["quote"]`) and the order block
a shop acts on (`report["print"]["order"]`), and the print preview (`--render "print preview"`)."""

from __future__ import annotations

import copy
import hashlib
import json
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _print_shop as shop
from meshwright._runner import run_build

SCRIPT = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    base = mw.box(0.03, 0.01, 0.02, color="#a04030", name="block")
    knob = mw.cylinder(0.004, 0.01, color="#3050a0", name="knob").place("bottom", at=base.at("top"))
    return mw.asset("shop_block", base, knob{extra})
'''


def _script(tmp: Path, extra: str = "") -> Path:
    p = tmp / "shop_block.py"
    p.write_text(SCRIPT.replace("{extra}", extra), encoding="utf-8")
    return p


def _example() -> dict:
    return json.loads(shop.EXAMPLE_PATH.read_text(encoding="utf-8"))


def test_example_profile_is_valid_and_marked_as_examples() -> None:
    prof = shop.load(shop.EXAMPLE_PATH)
    ids = [o["id"] for o in prof["offers"]]
    for want in ("pla", "petg", "tpu", "resin_standard", "resin_tough", "resin_flexible", "pa12"):
        assert want in ids
    assert prof["example_prices"] is True
    assert "example" in prof["title"].lower()
    procs = {o["id"]: o["process"] for o in prof["offers"]}
    assert procs["pla"] == "fdm" and procs["resin_standard"] == "resin" and procs["pa12"] == "nylon"


@pytest.mark.parametrize(
    "change, match",
    [
        (lambda p: p.update(format="other"), "format"),
        (lambda p: p.update(version=99), "version"),
        (lambda p: p.update(currency=5), "currency"),
        (lambda p: p["offers"].append(dict(p["offers"][0])), "twice"),
        (lambda p: p["offers"][0].update(process="laser"), "process"),
        (lambda p: p["offers"][0]["colours"].update(red="crimson"), "colour"),
        (lambda p: p["offers"][0]["finishes"].update(standard="shiny"), "finish"),
        (lambda p: p["offers"][0]["limits_mm"].update(min_wall=-1), "min_wall"),
        (lambda p: p["offers"][0]["fits_mm"].update(wobble=0.1), "fit"),
        (lambda p: p["offers"][0]["price"].update(round=0), "round"),
    ],
)
def test_bad_profiles_are_refused(change, match) -> None:
    p = copy.deepcopy(_example())
    change(p)
    with pytest.raises(shop.ShopError, match=match):
        shop.validate(p)


def test_offer_resolves_to_process_and_material_limits() -> None:
    core, ctx = shop.resolve({"process": "shop:resin_standard", "colour": "white"})
    assert core["process"] == "resin"
    assert core["min_detail"] == 0.1 and core["min_wall"] == 0.6 and core["min_hole"] == 0.5
    assert ctx is not None and ctx["colour"] == "white" and ctx["finish"] == "standard"
    assert core["relief"]["materials"] is True
    assert core["preview"]["finish"] == "satin" and core["preview"]["layer_mm"] == 0.05
    # A limit the script gives still wins over the offer's.
    core, _ = shop.resolve({"process": "shop:pla", "min_wall": 2.0})
    assert core["min_wall"] == 2.0 and core["min_detail"] == 0.4
    with pytest.raises(shop.ShopError, match="no offer 'gold'"):
        shop.resolve({"process": "shop:gold"})
    with pytest.raises(shop.ShopError, match="no colour 'purple'"):
        shop.resolve({"process": "shop:pla", "colour": "purple"})
    with pytest.raises(shop.ShopError, match="no finish"):
        shop.resolve({"process": "shop:pla", "finish": "chrome"})
    with pytest.raises(shop.ShopError, match="shop offer"):
        shop.resolve({"process": "fdm", "colour": "red"})
    # Without a shop, slice 29's processes keep their output: no relief option is added.
    core, ctx = shop.resolve({"process": "fdm"})
    assert ctx is None and "relief" not in core


def test_mw_print_takes_shop_options() -> None:
    p = mw.print(process="shop:pla", colour="red", finish="standard")
    assert p["process"] == "shop:pla" and p["colour"] == "red"
    with pytest.raises(ValueError, match="no offer"):
        mw.print(process="shop:unobtainium")


def test_quote_math_is_deterministic_and_rounded() -> None:
    prof = shop.load(shop.EXAMPLE_PATH)
    pla = shop.offer(prof, "pla")
    prep = {"volume_mm3": 150000.0, "area_mm2": 20000.0, "size_mm": [80, 60, 40], "supports": True, "support": {"column_volume_mm3": 2000.0}}
    q = shop.quote(prep, pla, prof)
    # Shell 1.2 mm x 20 000 mm² = 24 000 mm³, plus 20% of the other 126 000 mm³.
    assert q["material_cm3"] == pytest.approx(24.0 + 25.2)
    assert q["support_cm3"] == pytest.approx(0.3)
    subtotal = (49.2 + 0.3) * 0.15 + 4.0
    assert not q["minimum_applied"]
    assert q["subtotal"] == pytest.approx(subtotal)
    # 11.425 rounds half up to the shop's 0.05 step.
    assert q["price"] == 11.45
    assert q["currency"] == "EUR" and q["example_prices"] is True and "example prices" in q["note"]
    assert q == shop.quote(prep, pla, prof)
    # Resin is priced solid; powder has no supports; the minimum applies to small prints.
    res = shop.quote(prep, shop.offer(prof, "resin_standard"), prof)
    assert res["material_cm3"] == pytest.approx(150.0)
    pa = shop.quote(dict(prep, supports=False), shop.offer(prof, "pa12"), prof)
    assert pa["support_cm3"] == 0.0 and "no supports" in pa["support_method"]
    tiny = shop.quote({"volume_mm3": 100.0, "area_mm2": 100.0, "size_mm": [5, 5, 5]}, pla, prof)
    assert tiny["minimum_applied"] and tiny["price"] == 9.0


def test_worker_shop_build_gives_quote_and_order(tmp_path: Path) -> None:
    script = _script(tmp_path)
    opts = {"format": ["3mf", "stl"], "process": "shop:pla", "colour": "blue"}
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", print_opts=opts)
    assert report["ok"], report.get("errors")
    pr = report["print"]
    assert pr["process"] == "fdm"
    assert pr["limits_mm"]["min_wall"] == 1.2 and pr["limits_mm"]["min_detail"] == 0.4
    assert pr["shop"]["offer"] == "pla" and pr["shop"]["colour"] == "blue" and pr["shop"]["example_prices"]
    assert pr["material"] == "PLA" and pr["density_g_cm3"] == 1.24
    assert "the engine promises nothing" in pr["shop"]["notes_are"]
    q = pr["quote"]
    assert q["price"] >= 9.0 and q["currency"] == "EUR" and q["example_prices"]
    order = pr["order"]
    assert order["offer"] == "pla" and order["quantity"] == 1 and order["unit"] == "millimeter"
    assert order["engine"] == mw.__version__ and order["quote"]["price"] == q["price"]
    names = {f["name"] for f in order["files"]}
    assert names == {"shop_block_mm.3mf", "shop_block_mm.stl"}
    for f in order["files"]:
        path = Path(report["files"]["print"][f["name"].rsplit(".", 1)[1]])
        assert hashlib.sha256(path.read_bytes()).hexdigest() == f["sha256"]
    assert set(order["checks"]) == {"printable", "problems"}
    # No personal data in the order block.
    text = json.dumps(order).lower()
    for word in ("email", "address", "customer", "phone"):
        assert word not in text
    # The same script gives the same quote and files.
    again, _ = run_build(script, out_dir=tmp_path / "out2", render="none", print_opts=opts)
    assert again["print"]["quote"] == q
    assert [f["sha256"] for f in again["print"]["order"]["files"]] == [f["sha256"] for f in order["files"]]


def test_offer_limits_judge_the_checks(tmp_path: Path) -> None:
    # A 0.3 mm rib passes standard resin's 0.1 mm detail and fails PLA's 0.4 mm.
    script = tmp_path / "rib.py"
    script.write_text(
        "import meshwright as mw\n\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    base = mw.box(0.02, 0.003, 0.02, color='#808080', name='plate')\n"
        "    rib = mw.box(0.0003, 0.002, 0.015, color='#808080', name='rib').place('bottom', at=(0, 0.0029, 0))\n"
        "    return mw.asset('rib', base, rib)\n",
        encoding="utf-8",
    )
    codes = {}
    for oid in ("resin_standard", "pla"):
        report, _ = run_build(script, out_dir=tmp_path / oid, render="none", print_opts={"format": "stl", "process": f"shop:{oid}"})
        assert report["ok"], report.get("errors")
        codes[oid] = {w["code"] for w in report["print"]["warnings"]}
    assert "print_small_detail" in codes["pla"]
    assert "print_small_detail" not in codes["resin_standard"]


def test_profile_beside_the_script_and_too_big(tmp_path: Path) -> None:
    prof = copy.deepcopy(_example())
    prof["name"] = "tiny_shop"
    prof["example_prices"] = False
    prof["offers"] = [dict(prof["offers"][0], id="mini", limits_mm=dict(prof["offers"][0]["limits_mm"], max_size=[10, 10, 10]))]
    (tmp_path / "print_shop.json").write_text(json.dumps(prof), encoding="utf-8")
    script = _script(tmp_path)
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", print_opts={"format": "stl", "process": "shop:mini"})
    assert report["ok"], report.get("errors")
    pr = report["print"]
    assert pr["shop"]["name"] == "tiny_shop" and pr["shop"]["profile"] == "print_shop.json"
    assert "example_prices" not in pr["quote"]
    assert any(w["code"] == "print_too_big" for w in report["warnings"])
    assert report["clean"] is False and pr["order"]["checks"]["printable"] is False


def test_unknown_offer_is_an_invalid_print_error(tmp_path: Path) -> None:
    script = _script(tmp_path)
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", print_opts={"format": "stl", "process": "shop:gold"})
    assert not report["ok"]
    assert report["errors"][0]["code"] == "invalid_print" and "gold" in report["errors"][0]["message"]


def test_print_preview_picture(tmp_path: Path) -> None:
    script = _script(tmp_path)
    report, _ = run_build(
        script, out_dir=tmp_path / "out", render="print preview", print_opts={"format": "stl", "process": "shop:pa12", "finish": "raw"}
    )
    assert report["ok"], report.get("errors")
    pic = Path(report["files"]["views"]["print preview"])
    assert pic.is_file() and pic.name == "shop_block_print_preview.png"
    data = pic.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    w, h = int.from_bytes(data[16:20], "big"), int.from_bytes(data[20:24], "big")
    assert (w, h) == (1024, 1024)
    # The preview works without a shop too (slice 29's processes, a plain look).
    plain, _ = run_build(script, out_dir=tmp_path / "plain", render="print preview", print_opts={"format": "stl", "process": "resin"})
    assert plain["ok"] and Path(plain["files"]["views"]["print preview"]).is_file()
