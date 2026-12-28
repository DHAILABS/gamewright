"""Slice 38, item 5: `--seeds` and `--forms` builds carry the house style as a single build does.

Each seed's and each form's report gets `report["house_style"]` and, when a colour is off the
palette, the `house_style_drift` warning; the summary `report.json` carries the first one's entry
and lists the warnings by seed or form.
"""

from __future__ import annotations

import json
from pathlib import Path

from meshwright._runner import run_build
from test_slice37_house_style import HOUSE_SCRIPT, _drift, _project

FORMS_SCRIPT = HOUSE_SCRIPT.replace(
    "def build(seed: int = 0) -> mw.Asset:",
    'FORMS = ["full", "broken"]\n\n\ndef build(seed: int = 0, form: str = "full") -> mw.Asset:',
)
OFF = 'color="#3a7bd5"'


def _seed_report(out: Path, s: int) -> dict:
    return json.loads((out / f"sign_s{s}_report.json").read_text(encoding="utf-8"))


def _form_report(out: Path, form: str) -> dict:
    return json.loads((out / f"sign_{form}_report.json").read_text(encoding="utf-8"))


def test_seeds_carry_the_house_style(tmp_path: Path) -> None:
    out = tmp_path / "out"
    rep, _ = run_build(_project(tmp_path / "p"), out_dir=out, seeds="0,1", render="none")
    assert rep["ok"], rep.get("errors")
    assert rep["house_style"]["name"] == "hearth" and rep["house_style"]["applied"]
    for s in (0, 1):
        sr = _seed_report(out, s)
        assert sr["house_style"]["look_from"] == "house style"
        assert sr["house_style"]["max_delta_e"] == 0.0 and _drift(sr) == []
    assert _drift(rep) == []
    # The same entry a single build of that seed gets.
    single, _ = run_build(_project(tmp_path / "p"), out_dir=tmp_path / "one", render="none")
    assert _seed_report(out, 0)["house_style"] == single["house_style"]


def test_seeds_warn_drift_per_seed(tmp_path: Path) -> None:
    script = HOUSE_SCRIPT.replace('color=mw.house("accent")', OFF)
    out = tmp_path / "out"
    rep, _ = run_build(_project(tmp_path / "p", script), out_dir=out, seeds="0,1", render="none")
    assert rep["ok"] and rep["clean"] is False
    for s in (0, 1):
        sr = _seed_report(out, s)
        (w,) = _drift(sr)
        assert w["off_palette"] == ["#3a7bd5"] and sr["clean"] is False
        assert sr["house_style"]["off_palette"] == ["#3a7bd5"]
    assert sorted(w["seed"] for w in _drift(rep)) == [0, 1]


def test_forms_carry_the_house_style(tmp_path: Path) -> None:
    script = FORMS_SCRIPT.replace('color=mw.house("accent")', OFF)
    out = tmp_path / "out"
    rep, _ = run_build(
        _project(tmp_path / "p", script), out_dir=out, forms="full,broken", render="none"
    )
    assert rep["ok"], rep.get("errors")
    assert rep["house_style"]["name"] == "hearth"
    for form in ("full", "broken"):
        fr = _form_report(out, form)
        assert fr["house_style"]["off_palette"] == ["#3a7bd5"]
        assert fr["house_style"]["look_from"] == "house style" and fr["clean"] is False
        (w,) = _drift(fr)
        assert w["class"] == "advice"
    assert sorted(w["form"] for w in _drift(rep)) == ["broken", "full"]


def test_without_a_house_style_seeds_and_forms_have_no_entry(tmp_path: Path) -> None:
    p = tmp_path / "plain" / "sign.py"
    p.parent.mkdir()
    p.write_text(FORMS_SCRIPT.replace('mw.house("stone")', '"#7d7a74"')
                 .replace('mw.house("wood")', '"#8a5a33"').replace('mw.house("accent")', '"#b5402f"'),
                 encoding="utf-8")
    out = tmp_path / "out"
    rep, _ = run_build(p, out_dir=out, forms="full,broken", render="none")
    assert rep["ok"] and "house_style" not in rep
    assert "house_style" not in _form_report(out, "full")
