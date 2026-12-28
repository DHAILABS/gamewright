"""Slice 39c, round 2: findings from the rest of the hosted alpha's test run."""

from __future__ import annotations

import json
import re
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _guides, _library, _packs
from meshwright._runner import run_build
from meshwright.mcp_server import format_mcp_build_reply


def _build(tmp_path: Path, name: str, body: str, **kw):
    script = tmp_path / f"{name}.py"
    script.write_text(body, encoding="utf-8")
    kw.setdefault("render", "none")
    kw.setdefault("timeout", 300)
    rep, text = run_build(script, seed=0, out_dir=tmp_path / f"out_{name}", **kw)
    assert rep.get("ok"), rep.get("errors")
    return rep, text


def _codes(rep: dict) -> list[str]:
    return [w.get("code") for w in rep.get("warnings") or []]


# --- allowances --------------------------------------------------------------------------------

ISLETS = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    main = mw.cylinder(1.0, 0.5, color="#6a8a4a", name="main_top").place("bottom", at=mw.ORIGIN)
    rock = mw.box(0.4, 0.3, 0.4, color="#777777", name="main_rock").place("bottom", at=main.at("top"))
    isl = []
    for i in range(3):
        a = mw.box(0.3, 0.2, 0.3, color="#6a8a4a", name=f"islet{i}_top").place("bottom", at=mw.ORIGIN).move(left=2.0 + i, up=1.0)
        b = mw.box(0.15, 0.15, 0.15, color="#777777", name=f"islet{i}_rock").place("bottom", at=a.at("top"))
        isl.append(mw.group(f"islet{i}", a, b))
    mw.allow(CHECK, WHAT, reason="the islets float")
    return mw.asset("island", main, rock, *isl)
"""


@pytest.mark.parametrize("what", ["isl", "[g.name for g in isl]"])
def test_allowing_the_floating_groups_by_object_or_by_name_silences_floating_parts(tmp_path: Path, what: str) -> None:
    body = ISLETS.replace("CHECK", '"floating_parts"').replace("WHAT", what)
    rep, _ = _build(tmp_path, "islets", body)
    assert "floating_parts" not in _codes(rep), rep["warnings"]
    assert any(a["check"] == "floating_parts" for a in rep["allowances"])


def test_the_floating_family_name_is_still_accepted(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "islets_family", ISLETS.replace("CHECK", '"floating"').replace("WHAT", "isl"))
    assert "floating_parts" not in _codes(rep), rep["warnings"]


TIPS = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    foot = mw.box(0.1, 1.0, 0.1, color="#777777", name="foot").place("bottom", at=mw.ORIGIN)
    arm = mw.box(2.0, 0.2, 0.4, color="#777777", name="arm").place("bottom", at=foot.at("top")).move(left=0.95)
    top = mw.group("top", arm)
    ALLOW
    return mw.asset("sign", foot, top)
"""


def test_tips_over_names_no_part_and_is_allowed_with_or_without_parts(tmp_path: Path) -> None:
    plain, _ = _build(tmp_path, "tips_plain", TIPS.replace("ALLOW", ""))
    assert "tips_over" in _codes(plain)
    for i, allow in enumerate(['mw.allow("tips_over", reason="hangs from a wall")',
                               'mw.allow("tips_over", top, reason="hangs from a wall")']):
        rep, _ = _build(tmp_path, f"tips_{i}", TIPS.replace("ALLOW", allow))
        assert "tips_over" not in _codes(rep), (allow, rep["warnings"])


def test_an_unknown_check_name_is_refused_with_the_real_ones() -> None:
    part = mw.box(0.1, 0.1, 0.1, color="#777777", name="orb")
    with pytest.raises(ValueError) as e:
        mw.allow("floating_part", part, reason="typo")
    msg = str(e.value)
    assert "no check is called 'floating_part'" in msg
    assert "floating_parts" in msg and "tips_over" in msg
    mw.allow("floating", part, reason="the family name")  # still fine


# --- small engine messages ---------------------------------------------------------------------


def test_box_round_too_large_names_round_and_the_limit() -> None:
    with pytest.raises(ValueError) as e:
        mw.box(0.12, 0.07, 0.02, round=0.01)
    msg = str(e.value)
    assert msg.startswith("box: round=0.01 must be less than half the box's smallest side")
    assert "round=0.0095 or less" in msg
    assert "bevel" not in msg


def test_leg_takes_bone_names_as_well_as_bones() -> None:
    rig = mw.rig.humanoid(height=1.8)
    by_name = mw.leg("LeftUpperLeg", "LeftLowerLeg", "LeftFoot")
    by_bone = mw.leg(rig.bone("LeftUpperLeg"), rig.bone("LeftLowerLeg"), rig.bone("LeftFoot"))
    assert repr(by_name) == repr(by_bone)
    with pytest.raises(ValueError):
        mw.leg("", "LeftLowerLeg", "LeftFoot")
    with pytest.raises(TypeError, match="bone's name"):
        mw.leg(3, "LeftLowerLeg", "LeftFoot")


# --- default sides -----------------------------------------------------------------------------


@pytest.mark.parametrize("radius,sides", [(0.02, 8), (0.04, 12), (0.1, 16), (0.2, 20), (0.3, 24), (0.45, 28), (1.0, 44), (5.0, 48)])
def test_round_parts_without_sides_or_detail_take_their_sides_from_their_radius(radius: float, sides: int) -> None:
    cyl = mw.cylinder(radius, 0.5, color="#888888")
    assert cyl.face_count == 2 * sides + 2 * (sides - 2)
    assert mw.cylinder(radius, 0.5, sides=8, color="#888888").face_count == 28
    a = mw.asset("d", mw.cylinder(radius, 0.5, color="#888888", name="c"), detail="medium")
    assert a.triangles == 2 * 24 + 2 * 22


# --- the toon budget's count -------------------------------------------------------------------

TOON_BUDGET = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    parts = [mw.cylinder(0.1, 0.5, sides=64, color="#aa5533", name=f"c{i}").place("bottom", at=mw.ORIGIN).move(left=0.3 * i)
             for i in range(12)]
    return mw.asset("budget_test", *parts, style="toon", budget=6000, apart=True)
"""


def test_a_toon_report_says_what_its_triangle_count_includes(tmp_path: Path) -> None:
    rep, text = _build(tmp_path, "toon_budget", TOON_BUDGET)
    assert rep["outline_triangles"] > 0
    assert rep["body_triangles"] + rep["outline_triangles"] == rep["triangles"]
    assert "budget=6000` judges the body" in rep["triangles_note"]
    over = rep["body_triangles"] > 6000
    assert ("over_budget" in _codes(rep)) == over
    reply = json.loads(format_mcp_build_reply(rep, text))
    assert "triangles_note" in reply or "triangles_note" in json.dumps(reply)


# --- painted dark metal ------------------------------------------------------------------------

PAINTED_IRON = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    iron = mw.material("cast_iron", tint="#33353a", coating="blacking")
    rods = [mw.rod((0.1 * i, 0.0, 0.0), (0.1 * i, 0.6, 0.0), 0.006, material=iron, name=f"rod{i}") for i in range(4)]
    base = mw.box(0.5, 0.04, 0.2, color="#7a5a3a", name="base").place("top", at=mw.ORIGIN)
    return mw.asset("rack", base, *rods, style="painted")
"""


def test_dark_iron_that_paints_pale_warns_and_says_what_works(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "painted_iron", PAINTED_IRON, render="view")
    tint = [w for w in rep["warnings"] if w["code"] == "metal_tint" and "paints pale" in w["message"]]
    assert tint, rep["warnings"]
    assert "metal=0.0" in tint[0]["message"]


# --- print: orientation, fits, advice, lettering ---------------------------------------------

STANDING_PLATE = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    plate = mw.box(0.03, 0.04, 0.004, color="#cccccc", name="plate").place("bottom", at=mw.ORIGIN)
    return mw.asset("plate", plate, print=mw.print(process="fdm"DOWN))
"""


def test_print_down_lays_the_named_face_on_the_bed(tmp_path: Path) -> None:
    up, _ = _build(tmp_path, "plate_up", STANDING_PLATE.replace("DOWN", ""))
    flat, _ = _build(tmp_path, "plate_flat", STANDING_PLATE.replace("DOWN", ', down="front"'))
    one, _ = _build(tmp_path, "plate_one", STANDING_PLATE.replace("DOWN", ', down={"plate": "back"}'))
    assert up["print"]["size"][2] == pytest.approx(40.0, abs=0.01)
    assert flat["print"]["size"][2] == pytest.approx(4.0, abs=0.01)
    assert one["print"]["size"][2] == pytest.approx(4.0, abs=0.01)
    assert flat["print"]["options"]["down"] == {"*": "front"}
    assert "down" not in up["print"]["options"]
    with pytest.raises(ValueError, match="unknown face"):
        mw.print(down="sideways")


def test_print_down_with_an_unknown_object_names_the_objects(tmp_path: Path) -> None:
    script = tmp_path / "bad_down.py"
    script.write_text(STANDING_PLATE.replace("DOWN", ', down={"lid": "top"}'), encoding="utf-8")
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out_bad", render="none", timeout=120)
    text = json.dumps(rep)
    assert "no printed object" in text and "plate" in text


FIT_SEPARATE = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    base = mw.box(0.04, 0.01, 0.04, color="#cccccc", name="base").place("bottom", at=mw.ORIGIN)
    lid = mw.box(0.03, 0.004, 0.03, color="#cccccc", name="lid").place("bottom", at=base.at("top"))
    return mw.asset("box", base, lid, mw.fit("snap", lid, base), print=mw.print(process="fdm", separate=True))
"""


def test_a_fit_says_it_wins_over_separate(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "fit_sep", FIT_SEPARATE)
    assert rep["print"]["method"] == "grid"
    assert "a fit wins over separate=True" in rep["print"]["grid_reason"]


def test_the_mcp_reply_names_the_print_advice_the_picture_marks() -> None:
    report = {
        "ok": True, "clean": True, "errors": [], "warnings": [],
        "print": {"warnings": [
            {"code": "print_overhang", "advice": True, "point_mm": [1.0, 2.0, 3.0], "parts": ["lid"],
             "message": "print: 23 mm² faces down more steeply than 45 degrees and needs supports in fdm; most under: lid"},
            {"code": "print_thin_wall", "advice": False, "message": "print: thin"},
        ]},
    }
    reply = json.loads(format_mcp_build_reply(report, json.dumps(report)))
    assert reply["print_advice"] == [
        "print_overhang (marked) on lid: 23 mm² faces down more steeply than 45 degrees and needs supports in fdm; most under: lid"
    ]
    assert "print_advice" not in json.loads(format_mcp_build_reply({"ok": True, "warnings": []}, "{}"))


MUG = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    mug = mw.lathe([(0.0, 0.0), (0.04, 0.0), (0.042, 0.09), (0.0, 0.09)], sides=48, color="#e8e2d8", name="mug")
    mug = mug.place("bottom", at=mw.ORIGIN)
    mug = mug.CUT(mw.text("KJ", 0.02, weight=0.18), 0.0012, on="around")
    return mw.asset("mug", mug, print=mw.print(process="fdm"))
"""


@pytest.mark.parametrize("cut", ["emboss", "engrave"])
def test_lettering_round_a_mug_prints_without_slivers(tmp_path: Path, cut: str) -> None:
    rep, _ = _build(tmp_path, f"mug_{cut}", MUG.replace("CUT", cut))
    pw = rep["print"]["warnings"]
    assert not [w for w in pw if w["code"] == "print_thin_wall"], pw
    assert rep["print"]["min_mm"] > 1.0, rep["print"]["min_mm"]


def test_lettering_on_a_flat_face_is_unchanged_by_the_curve_fix() -> None:
    tag = mw.box(0.06, 0.003, 0.02, color="#cccccc", name="tag")
    a = tag.emboss(mw.text("ASTRID", 0.009, weight=0.16), 0.0008, on="top")
    assert a.face_count == tag.emboss(mw.text("ASTRID", 0.009, weight=0.16), 0.0008, on="top").face_count
    letters = mw.text("ASTRID", 0.009, weight=0.16)
    # The caps of flat letters are never split: the count is what the outline's triangulation gives.
    assert a.face_count < 2000, a.face_count
    assert letters.width > 0


# --- text that is too small to read ------------------------------------------------------------

SIGN = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    board = mw.box(1.0, 0.45, 0.04, color="#7a5a3a", name="board").place("bottom", at=mw.ORIGIN)
    board = board.text("THE GOLDEN GOOSE", on="front", height=0.06, color="#f4e0a0")
    hall = mw.box(12.0, 6.0, 8.0, color="#9a8a70", name="hall").place("bottom", at=(0, 0, -5))
    return mw.asset("sign", board, HALL style="STYLE", apart=True)
"""


@pytest.mark.parametrize("style", ["painted", "toon", "flat"])
def test_text_too_small_for_its_atlas_warns(tmp_path: Path, style: str) -> None:
    big, _ = _build(tmp_path, f"sign_big_{style}", SIGN.replace("HALL", "hall,").replace("STYLE", style))
    w = [x for x in big["warnings"] if x["code"] == "text_unreadable"]
    assert w and w[0]["part"] == "board", big["warnings"]
    assert "emboss(mw.text(" in w[0]["message"] and 'quality="final"' in w[0]["message"]
    small, _ = _build(tmp_path, f"sign_small_{style}", SIGN.replace("HALL", "").replace("STYLE", style))
    assert "text_unreadable" not in _codes(small)


# --- walk on short legs ------------------------------------------------------------------------

CHIBI = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rig = mw.rig.humanoid(
        hips=(0, 0.26, 0), neck=(0, 0.47, 0), head=(0, 0.83, 0),
        shoulder=(0.10, 0.45, 0), elbow=(0.17, 0.38, 0), wrist=(0.22, 0.31, 0),
        knee=(0.06, 0.14, 0.01), ankle=(0.06, 0.04, 0), toe=(0.06, 0.0, 0.09),
    )
    body = mw.box(0.22, 0.2, 0.15, round=0.03, color="#e08a3a", name="torso").place("bottom", at=(0, 0.25, 0))
    legs = []
    for sx, side in ((1, "left"), (-1, "right")):
        legs.append(mw.blob(mw.capsule((0.06 * sx, 0.26, 0), (0.06 * sx, 0.14, 0.01), radius=0.035), blend=0.0, color="#9a9aa4", name=f"thigh_{side}"))
        legs.append(mw.blob(mw.capsule((0.06 * sx, 0.14, 0.01), (0.06 * sx, 0.05, 0), radius=0.032), blend=0.0, color="#9a9aa4", name=f"shin_{side}"))
        legs.append(mw.box(0.08, 0.045, 0.13, round=0.015, color="#e08a3a", name=f"foot_{side}").place("bottom", at=(0.06 * sx, 0.0, 0.025)))
    bound = rig.bind(body, *legs)
    items = bound if isinstance(bound, list) else [bound]
    return mw.asset("chibi", rig, *items, clips=rig.clips(["walk"]), budget=40000)
"""


def test_the_preset_walk_fits_a_short_legged_rig(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "chibi", CHIBI, render="sheet")
    bad = [w for w in rep["warnings"] if w["code"] in ("foot_slides", "foot_sinks", "clip_below_ground")]
    assert not bad, bad


# --- the library's relevance floor -------------------------------------------------------------


def test_a_search_with_no_close_match_says_so_instead_of_listing_strangers() -> None:
    res = _library.search_library("chair")
    assert res["ok"] and res["results"] == [] and res["close_match"] is False
    assert "No close match" in res["message"] and "from scratch" in res["message"]
    assert res["nearest"]
    car = _library.search_library("a sports car")
    assert all(h["name"] not in ("fox", "rig_wolf") for h in car["results"]), car["results"]


def test_close_matches_keep_their_hits() -> None:
    assert [h["name"] for h in _library.search_library("table")["results"]][:1] == ["table_square"]
    assert "barrel" in [h["name"] for h in _library.search_library("barrels")["results"]]
    assert _library.search_library("")["count"] > 0


# --- the guide ---------------------------------------------------------------------------------


def test_every_pack_names_the_focus_render() -> None:
    for p in _packs.ALL_PURPOSE_IDS:
        for s in (None, *_packs.STYLE_IDS):
            assert 'render="focus: <part>"' in _packs.pack_text(p, s), (p, s)


def test_the_print_pack_does_not_ask_for_a_style() -> None:
    assert "No style was chosen" not in _packs.pack_text("print", None)
    assert "No style was chosen" in _packs.pack_text("prop", None)


def test_the_showcase_pack_points_a_nature_scene_to_the_nature_pack() -> None:
    assert "the nature pack" in _packs.pack_text("showcase", None)


def test_the_hosted_pictures_chapter_has_no_empty_code_block() -> None:
    for hosted in (False, True):
        text = _guides.guide_text("pictures", hosted=hosted)
        assert not re.search(r"^```[^\n`]*\n```", text, re.M), hosted
    assert "import_image(" in _guides.guide_text("pictures", hosted=True)
    # No chapter serves a code block emptied by its local-only lines.
    lines = _guides.guide_text("all", hosted=True).splitlines()
    fences = [i for i, ln in enumerate(lines) if ln.lstrip().startswith("```")]
    assert len(fences) % 2 == 0
    for start, end in zip(fences[::2], fences[1::2]):
        assert any(ln.strip() for ln in lines[start + 1:end]), lines[start - 2:start + 1]


def test_the_guide_answers_the_round_2_questions() -> None:
    shapes = _guides.body("shapes")
    assert "whatever the profile's heights" in shapes
    assert "in width and depth" in shapes
    assert "Anchors include every move so far" in shapes
    assert "`at=(u, v)` is metres from the part's centre" in shapes
    assert "8 to 48 sides by radius" in shapes
    rigs = _guides.body("rigs")
    for name in ("`UpperLeg`", "`LowerLeg`", "`LowerArm`", "`Toes`"):
        assert name in rigs
    creatures = _guides.body("creatures")
    assert "It moves only the legs" in creatures and "bone names" in creatures
    printing = _guides.body("printing")
    assert "Only `a` loses material" in printing and "makes no tab" in printing
    assert "also with `separate=True`" in printing
    painted = _guides.body("painted")
    assert "only warns (texture_budget)" in painted and "`texture_size=N`" in painted
    pictures = _guides.body("pictures")
    assert "text_unreadable" in pictures and "9 mm capitals read at sheet size" not in pictures
    assert 'grain=0.04' in _guides.body("stone")
    assert 'only="lid"' in _guides.body("checks")
