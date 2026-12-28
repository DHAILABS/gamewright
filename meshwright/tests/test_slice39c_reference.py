"""Slice 39c, stage 2: what the reference got wrong or left out (alpha test run, round 1).

Each test answers one item of the design notes: an error that teaches
the fix, or text that says what testers had to learn by spending a build.
"""

from __future__ import annotations

import json
import textwrap
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _guides as g
from meshwright import _packs, _reference, _steer
from meshwright._runner import run_build


def _ref_line(key: str) -> str:
    text = _reference.reference_text()
    e = next(e for e in _reference.lines() if e.key == key)
    return next(ln for ln in text.splitlines() if e.line() in ln)


# --- mw.material takes a named base -------------------------------------------------------------------


def test_a_colour_as_material_base_says_to_use_tint() -> None:
    with pytest.raises(ValueError) as exc:
        mw.material("#35e0ff", glow="#35e0ff")
    msg = str(exc.value)
    assert 'unknown material base "#35e0ff"' in msg  # the old message is kept, the hint added
    assert 'mw.material("<base>", tint="#35e0ff")' in msg
    with pytest.raises(ValueError) as exc:
        mw.material("granit")
    assert "tint=" not in str(exc.value)  # a misspelt base is not called a colour
    assert "not a colour" in _ref_line("material") and "tint=" in _ref_line("material")


def test_glow_on_a_material_works_and_the_reference_says_so() -> None:
    m = mw.material("plastic_matte", tint="#203040", glow="#35e0ff", glow_strength=3.0)
    assert m.glow is not None and m.glow_strength == 3.0
    line = _ref_line("material")
    assert "`glow=`" in line and "`glow_strength=`" in line
    prop = _packs.pack_text("prop", "flat", hosted=True)
    assert line in prop


# --- blob shapes, cylinders, boxes, colliders ----------------------------------------------------------


def test_a_blob_shape_given_part_keywords_says_to_wrap_it_in_blob() -> None:
    for fn, args in ((mw.cone, (0.2, 0.5)), (mw.sphere, (0.2,)), (mw.capsule, ((0, 0, 0), (0, 1, 0), 0.1))):
        with pytest.raises(TypeError) as exc:
            fn(*args, color="#ff0000")
        msg = str(exc.value)
        assert "unexpected keyword argument 'color'" in msg and "mw.blob(" in msg
    with pytest.raises(TypeError, match="mw.lathe"):
        mw.cone(0.2, 0.5, name="spike")
    shape = mw.cone(0.2, 0.5, top_radius=0.05)  # a call that worked before is unchanged
    body = mw.blob(shape, color="#888888", name="spike")
    assert body.name == "spike"
    assert "mw.blob(" in _ref_line("cone")


def test_cylinder_sides_and_box_bevel_wall_are_on_their_reference_lines() -> None:
    assert "8 to 48 sides by radius" in _ref_line("cylinder")  # round 2: was "8 sides"
    assert "`bevel` or `wall`, not both" in _ref_line("box")
    with pytest.raises(ValueError, match="bevel"):
        mw.box(1, 1, 1, bevel=0.01, wall=0.02, color="#888888")
    assert mw.cylinder(0.3, 0.5, color="#888888").face_count == 92  # round 2: 24 sides by radius (was 8)


def test_collider_accepts_a_group_by_merging_it() -> None:
    a = mw.box(1.0, 0.1, 1.0, color="#aa0000", name="roof_top")
    b = mw.box(0.1, 1.0, 0.1, color="#aa0000", name="roof_post").place("top", at=a.at("bottom"))
    grp = mw.group("porch_roof", a, b)
    col = mw.collider(grp, kind="box")
    assert col.name == "porch_roof" and col.kind == "box"
    assert col == mw.collider(mw.merge("porch_roof", grp), kind="box")
    part_col = mw.collider(a, name="top_col")
    assert part_col.name == "top_col"
    with pytest.raises(TypeError, match="expected a meshwright.Part"):
        mw.collider("roof")
    assert "Group is merged" in _ref_line("collider")


# --- rigs ------------------------------------------------------------------------------------------------


def test_each_rigs_build_values_and_the_four_legged_landmarks_are_documented() -> None:
    rigs = g.body("rigs")
    assert '(humanoid: `"average"`, `"slender"`, `"stocky"`, `"heavy"`)' in rigs
    assert '`build=` `"average"`, `"slender"` or `"heavy"`' in rigs
    table = g.guide_text("rigs/landmarks")
    for lm in ("hips", "withers", "head", "nose", "tail_root", "tail_tip", "hip", "stifle", "hock",
               "hind_foot", "shoulder", "elbow", "wrist", "fore_foot"):
        assert f"`{lm}`" in table, lm
    assert "`knee` is the hind knee (`stifle`)" in table and "`carpus` and\n`wrist` are one front joint" in table
    # The table's defaults are the rig's: a rig of height 1 puts each joint there.
    rig = mw.rig.quadruped(height=1.0)
    by = {b.name: b for b in rig.bones}
    assert abs(by["LeftShin"].head.y - 0.5) < 1e-9 and abs(by["LeftShin"].head.z + 0.38) < 1e-9
    # (a joint given nearly straight is nudged to a small bend: the carpus moves about a millimetre)
    assert abs(by["LeftFrontFoot"].head.y - 0.18) < 0.005 and abs(by["LeftThigh"].head.x - 0.14) < 1e-9
    assert mw.rig.quadruped(height=1.0, knee=(0.15, 0.5, -0.38)).bones == rig.bones
    with pytest.raises(ValueError, match="average, slender, heavy"):
        mw.rig.quadruped(height=1.0, build="stocky")
    # The character pack points at the table it leaves out.
    pack = _packs.pack_text("character", "painted")
    assert 'guide(topic="rigs/landmarks")' in pack


# --- only with forms --------------------------------------------------------------------------------------

_FORMS = '''
import meshwright as mw

FORMS = ("torch", "plain")


def build(seed: int = 0, form: str = "torch") -> mw.Asset:
    wall = mw.box(2.0, 1.0, 0.3, color="#777777", name="wall").place("bottom", at=mw.ORIGIN)
    parts = [wall]
    if form == "torch":
        parts.append(mw.box(0.1, 0.3, 0.1, color="#aa5500", name="torch").place("back", at=wall.at("front")).move(up=0.2))
    return mw.asset("wall_piece", *parts)
'''


def test_only_on_a_script_with_forms_builds_one_form(tmp_path: Path) -> None:
    script = tmp_path / "wall_piece.py"
    script.write_text(textwrap.dedent(_FORMS), encoding="utf-8")
    rep, _ = run_build(script, out_dir=tmp_path / "a", render="front", only="torch", timeout=120)
    assert rep["ok"], rep.get("errors")
    assert rep["only_form"] == "torch" and [p["name"] for p in rep["parts"]] == ["torch"]
    rep, _ = run_build(script, out_dir=tmp_path / "b", render="none", only="wall", forms=["plain"], timeout=120)
    assert rep["ok"] and rep["only_form"] == "plain"
    with pytest.raises(ValueError, match="only"):
        run_build(script, out_dir=tmp_path / "c", render="none", only="wall", forms=["torch", "plain"])
    # The worker itself (as the hosted service runs it) refuses two forms with a correct message.
    import subprocess
    import sys

    out = tmp_path / "d"
    subprocess.run([sys.executable, "-m", "meshwright._worker", "--script", str(script), "--out", str(out), "--render", "none",
                    "--only", "wall", "--forms", "torch,plain"], check=False, capture_output=True, timeout=120)
    bad = json.loads((out / "report.json").read_text())
    assert bad["errors"][0]["code"] == "invalid_only" and "name one form" in bad["errors"][0]["message"]
    assert "one form or the first" in _steer.fix_for("invalid_only")


# --- single views, LOD files ------------------------------------------------------------------------------


def test_the_views_text_says_a_single_view_skips_the_view_checks(tmp_path: Path) -> None:
    views = g.guide_text("checks/views")
    assert "while still running every check" not in views
    assert "skips the checks that need the sheet's views" in views and "`checks_skipped`" in views
    script = tmp_path / "lamp.py"
    script.write_text(
        "import meshwright as mw\n\ndef build(seed=0):\n"
        "    b = mw.box(0.2, 0.4, 0.2, color='#888888', name='base').place('bottom', at=mw.ORIGIN)\n"
        "    s = mw.box(0.05, 0.05, 0.05, color='#ffee88', name='bulb').glow('#ffee88').place('bottom', at=b.at('top'))\n"
        "    return mw.asset('lamp', b, s)\n",
        encoding="utf-8",
    )
    single, _ = run_build(script, out_dir=tmp_path / "s", render="front left", style="realistic")
    assert single["checks_skipped"] == ["hidden_parts", "glow_unlit"]
    both, _ = run_build(script, out_dir=tmp_path / "b", render="sheet, front left", style="realistic")
    assert "checks_skipped" not in both
    flat, _ = run_build(script, out_dir=tmp_path / "f", render="front left")
    assert "checks_skipped" not in flat  # flat (and neutral) single views run every check, as the text says


def test_lod_files_the_report_and_the_chapter_agree(tmp_path: Path) -> None:
    script = tmp_path / "urn.py"
    script.write_text(
        "import meshwright as mw\n\ndef build(seed=0):\n"
        "    urn = mw.lathe([(0.1, 0), (0.2, 0.2), (0.12, 0.5), (0.15, 0.6)], smooth=True, sides=48, color='#aa7744', name='urn')\n"
        "    return mw.asset('urn', urn.place('bottom', at=mw.ORIGIN), lod=[1.0, 0.5, 0.2])\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "o", render="none")
    assert rep["ok"], rep.get("errors")
    files = sorted(p.name for p in (tmp_path / "o").glob("*.glb"))
    assert "urn_lod1.glb" in files and "urn_far.glb" in files and "urn_lod2.glb" not in files
    levels = rep["lod"]["levels"] if isinstance(rep["lod"], dict) else rep["lod"]
    named = [lv.get("file") for lv in levels]
    assert any(f and f.endswith("urn_lod1.glb") for f in named) and any(f and f.endswith("urn_far.glb") for f in named)
    text = g.guide_text("export/game")
    assert "so `lod=[1.0, 0.5, 0.2]` gives `_lod1` and `_far`" in text


# --- smaller gaps ---------------------------------------------------------------------------------------------


def test_the_smaller_gaps_are_documented() -> None:
    assert "world `y`" in g.body("scatter") and "a tree's crown, not its trunk" in g.body("scatter")
    assert "`painted=mw.painted(lit=True)`" in _packs.pack_text("level", "painted")
    blocks = g.guide_text("buildings/courses")
    for word in ("`shades=[...]`", "`texture`", "`chip=0.02`", "`seed=`"):
        assert word in blocks, word
    assert "(the bottom of the coil)" in g.body("curves") and "`center` is the bottom" in _ref_line("helix")
    assert "`width` runs along its axis and `height` outward" in g.body("curves")
    assert "Joints nest" in g.body("joints")


def test_helix_starts_at_its_center_and_a_swept_rect_runs_width_along_the_axis() -> None:
    coil = mw.tube(mw.helix(mw.ORIGIN, 0.1, 0.5, 3), 0.01, color="#888888", name="coil")
    lo, hi = coil.bounds
    assert abs(lo.y + 0.01) < 0.005 and abs(hi.y - 0.51) < 0.005
    tyre = mw.sweep(mw.rect(0.07, 0.02), mw.ring(mw.ORIGIN, 0.4, about="front"), color="#333333", name="tyre")
    w, h, d = tyre.size
    assert abs(d - 0.07) < 1e-6 and abs(w - 0.82) < 1e-3
