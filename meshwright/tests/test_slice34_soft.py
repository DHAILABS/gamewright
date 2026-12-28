"""Slice 34: soft goods from the carousel findings (items 2.1 to 2.5)."""

from __future__ import annotations

from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

SACKS = """
import meshwright as mw


def build(seed=0):
    mat = mw.material("burlap", tint="#c7ab7a")
    tall = mw.stuffed(mw.cylinder(0.22, 0.78, sides=24, name="form"), tie="top", settle_on="ground",
                      slump=0.1, material=mat, seed=seed, name="tall")
    squat = mw.stuffed(mw.cylinder(0.25, 0.5, sides=24, name="form2").place("bottom", at=(0.7, 0, 0)),
                       tie="top", settle_on="ground", slump=0.35, material=mat, seed=seed, name="squat")
    boxed = mw.stuffed(mw.box(0.4, 0.6, 0.3, name="form3").place("bottom", at=(-0.7, 0, 0)), tie="top",
                       settle_on="ground", material=mat, seed=seed, name="boxed")
    return mw.asset("sacks", tall, squat, boxed, apart=True, budget=40000)
"""


def _build(tmp_path: Path, name: str, body: str, **kw):
    script = tmp_path / f"{name}.py"
    script.write_text(body, encoding="utf-8")
    out = tmp_path / f"out_{name}"
    rep, _ = run_build(script, seed=0, out_dir=out, **kw)
    return rep, out


def _part(rep: dict, name: str) -> dict:
    return next(p for p in rep["parts"] if p["name"] == name)


@pytest.mark.parametrize("style", ["painted", "realistic"])
def test_a_tied_sack_keeps_its_height_and_its_uvs(tmp_path: Path, style: str) -> None:
    rep, _ = _build(tmp_path, f"sacks_{style}", SACKS, render="none", style=style)
    assert rep["ok"], rep["errors"]
    heights = {n: _part(rep, n)["bounds_m"]["max"][1] - _part(rep, n)["bounds_m"]["min"][1]
               for n in ("tall", "squat", "boxed")}
    # Before slice 34 these came out 0.45, 0.21 and 0.21 m high: flat lumps.
    assert heights["tall"] >= 0.78 * 0.8, heights
    assert heights["squat"] >= 0.5 * 0.65, heights
    assert heights["boxed"] >= 0.6 * 0.6, heights
    for n in ("tall", "squat", "boxed"):
        size = _part(rep, n)["bounds_m"]
        width = size["max"][0] - size["min"][0]
        # It slumps a little: wider than the form, never wider than about twice its height.
        assert width < 2.2 * heights[n], (n, width, heights[n])
        # Before: 25x to 3,500x.
        assert _part(rep, n)["uv_stretch"] < 1.5, (n, _part(rep, n)["uv_stretch"])
    assert not [w for w in rep["warnings"] if w["code"] == "uv_stretch"], rep["warnings"]


def test_the_stuffed_shape_gives_its_form_a_material() -> None:
    form = mw.cylinder(0.22, 0.78, name="form")  # no color= and no material=
    sack = mw.stuffed(form, tie="top", settle_on="ground", material=mw.material("burlap"), name="sack")
    assert sack.size[1] > 0.5
    mw.asset("sack", sack)
    box_form = mw.box(0.3, 0.4, 0.2, name="box_form")
    mw.asset("sack2", mw.stuffed(box_form, tie="top", settle_on="ground", material=mw.material("burlap")))


CLOTH = """
import meshwright as mw


def build(seed=0):
    top = mw.box(0.8, 0.7, 0.6, color="#7a5a3a", name="top").place("bottom", at=mw.ORIGIN)
    cloth = (
        mw.cloth(width=1.0, height=0.9, thickness=0.004, density=0.06, material=mw.material("linen"),
                 seed=seed, name="cloth")
        .turn(90, about="left")
        .place("bottom", at=top.at("top").move(up=0.005))
        .drape_over(top)
        .settle(gravity=1.0, stiffness="linen"STEPS)
    )
    return mw.asset("table", top, cloth)
"""


FRUIT_CART = Path(__file__).parent / "assets" / "web_frozen" / "fruit_cart.py"
AWNING_SETTLE = 'settle(gravity=1.0, stiffness="canvas")'


def test_settle_steps_is_a_most_and_follows_auto(tmp_path: Path) -> None:
    src = FRUIT_CART.read_text(encoding="utf-8")
    assert AWNING_SETTLE in src
    auto, out_auto = _build(tmp_path, "auto", src, render="none")
    long, out_long = _build(tmp_path, "long", src.replace(AWNING_SETTLE, AWNING_SETTLE[:-1] + ", steps=600)"),
                            render="none")
    awning = lambda rep: sorted(w["code"] for w in rep["warnings"] if w.get("part") == "awning")  # noqa: E731
    # Before slice 34, 300 to 1,500 steps gave settle_incomplete and cloth_stretched where auto was clean.
    assert awning(long) == [] and awning(auto) == [], long["warnings"]
    assert (out_auto / "fruit_cart.glb").read_bytes() == (out_long / "fruit_cart.glb").read_bytes()


def test_settle_incomplete_names_a_change_that_helps(tmp_path: Path) -> None:
    short, _ = _build(tmp_path, "short", CLOTH.replace("STEPS", ", steps=12"), render="none")
    msgs = [w["message"] for w in short["warnings"] if w["code"] == "settle_incomplete"]
    assert msgs, short["warnings"]
    assert "leave steps out" in msgs[0] and "increase steps" not in msgs[0], msgs


HOLLOW_BLOB = """
import itertools

import meshwright as mw


def build(seed=0):
    shapes = [mw.sphere(0.115).move(right=0.1 * sx, up=0.1 * sy + 0.25, front=0.1 * sz)
              for sx, sy, sz in itertools.product((-1, 1), repeat=3)]
    for ax in range(3):
        for s in (-1, 1):
            d = [0.0, 0.0, 0.0]
            d[ax] = 0.15 * s
            shapes.append(mw.sphere(0.1).move(right=d[0], up=d[1] + 0.25, front=d[2]))
    return mw.asset("melon", mw.blob(*shapes, blend=0.02, color="#6a9a3a", name="melon"))
"""


def test_a_blob_with_a_sealed_hollow_fills_it(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "melon", HOLLOW_BLOB, render="none")
    # Before slice 34: inside_out on the whole part and a floating 300-triangle shell at the centre.
    assert rep["ok"] and rep["clean"], rep["warnings"]


def test_an_asset_refuses_a_part_without_color_or_material() -> None:
    with pytest.raises(ValueError, match=r'part "bare" has neither color= nor material='):
        mw.asset("bad", mw.cylinder(0.2, 0.3, name="bare"))
    with pytest.raises(ValueError, match=r'part "inner" has neither color= nor material='):
        mw.asset("bad", mw.group("g", mw.box(0.1, 0.1, 0.1, name="inner")))
