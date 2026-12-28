"""Slice 38b, stage 3: messages and guide lines from the cold tries."""

from __future__ import annotations

from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _guides as g
from meshwright._check_extras import budget_that_passes, explain_budget
from meshwright._runner import run_build


def _write(tmp_path: Path, text: str) -> Path:
    p = tmp_path / "s.py"
    p.write_text(text, encoding="utf-8")
    return p


def test_over_budget_names_a_budget_that_passes(tmp_path: Path) -> None:
    script = _write(
        tmp_path,
        "import meshwright as mw\n"
        "def build(seed: int = 0):\n"
        "    a = mw.cylinder(0.3, 1.0, sides=48, color='#112233', name='a').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('too_big', a, budget=20)\n",
    )
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    err = next(e for e in report["errors"] if e["code"] == "over_budget")
    tris = err["triangles"]
    assert err["budget"] == 20 and err["excess"] == tris - 20
    assert err["budget_that_passes"] == budget_that_passes(tris) > tris
    assert f"budget={err['budget_that_passes']} would pass" in err["message"]
    assert str(tris) in err["message"] and "budget of 20" in err["message"]


def test_budget_that_passes_rounds_up_and_far_forms_say_far_budget() -> None:
    assert budget_that_passes(344) == 400
    assert budget_that_passes(1000) == 1100
    assert budget_that_passes(5) == 100
    check = {"errors": [{"code": "over_budget", "message": "Far asset 'x' has 180 triangles, exceeding budget of 150 by 30 triangles.", "triangles": 180, "budget": 150}]}
    e = explain_budget(check)["errors"][0]
    assert "far_budget=200 would pass" in e["message"]
    # Applied twice (seeds share a check), the message is extended once.
    assert explain_budget(check)["errors"][0]["message"].count("would pass") == 1


def test_the_builds_style_wins_over_the_scripts(tmp_path: Path) -> None:
    script = _write(
        tmp_path,
        "import meshwright as mw\n"
        "def build(seed: int = 0):\n"
        "    a = mw.box(0.5, 0.5, 0.5, color='#a05030', name='a').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('cube', a, style='toon')\n",
    )
    own, _ = run_build(script, out_dir=tmp_path / "own", render="none")
    over, _ = run_build(script, out_dir=tmp_path / "over", render="none", style="neutral")
    assert own["style"] == "toon"
    assert over["style"] == "neutral"


def _centre(shape) -> tuple[float, float, float]:
    lo, hi = shape.bounds
    return ((lo.x + hi.x) / 2, (lo.y + hi.y) / 2, (lo.z + hi.z) / 2)


@pytest.mark.parametrize(
    ("about", "start", "goes"),
    [
        ("front", (0, 1, 0), (-1, 0, 0)),  # leans the top toward the asset's right (-X)
        ("back", (0, 1, 0), (1, 0, 0)),
        ("left", (0, 1, 0), (0, 0, 1)),  # tips it forward
        ("right", (0, 1, 0), (0, 0, -1)),  # back
        ("up", (1, 0, 0), (0, 0, -1)),  # +X goes to -Z (the front swings to the asset's left)
        ("up", (0, 0, 1), (1, 0, 0)),
        ("down", (1, 0, 0), (0, 0, 1)),
    ],
)
def test_turn_goes_the_way_the_guide_says(about: str, start, goes) -> None:
    marker = mw.box(0.1, 0.1, 0.1, color="#777777", name="m").place("center", at=start)
    turned = marker.turn(90, about=about, around=mw.ORIGIN)
    assert _centre(turned) == pytest.approx(goes, abs=1e-6)
    core = g.body("core")
    assert '`"back"` and `"down"`\n  turn the other way' in core


def test_place_bottom_on_a_turned_part_uses_its_lowest_point() -> None:
    plank = mw.box(1.0, 0.1, 0.2, color="#777777", name="p").turn(30, about="front")
    placed = plank.place("bottom", at=(0, 0.25, 0))
    lo, _ = placed.bounds
    assert lo.y == pytest.approx(0.25, abs=1e-9)
    assert '"bottom"` is its lowest point after the turn' in g.body("shapes")


def test_guide_lines_from_the_cold_tries() -> None:
    shapes = g.body("shapes")
    assert shapes.count("shape.chip(") == 1  # one signature; the legacy form only as legacy
    assert "Legacy: a float\n  first argument" in shapes
    assert "a build's `style=` wins over the script's" in g.body("core")
    export = g.body("export")
    assert '"Make it older" in `neutral`' in export and "`age` dial" in export
    assert "age shows in\n`painted` and `realistic`, not `neutral`" in g.body("realistic")
    checks = g.body("checks")
    assert '`"budget_that_passes"`' in checks
    for kind in ("a small prop", "a large prop", "a building", "a rigged character"):
        assert kind in checks
    from meshwright import mcp_server

    assert "wins over the script's `mw.asset(style=...)`" in (mcp_server.build.__doc__ or "")
