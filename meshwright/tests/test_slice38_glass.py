"""Slice 38, item 2: glass reads as glass in the weathered catalogue looks.

The dial pipeline (every turned look) drew glass and liquids as opaque surfaces, so the potion
bottles read as white ceramic in `gritty` and `weathered_realistic`. The measure: what is seen
through each bottle's glass at its liquid. Opaque glass hides the liquid (a pale, grey patch);
transparent glass shows it, so the patch keeps the liquid's hue and most of its saturation. Each
weathered look is compared with the same look without weathering, so the look's own grading
(saturation, contrast) is common to both and only weathering's effect is measured.
"""

from __future__ import annotations

import colorsys
from pathlib import Path

import pytest

from meshwright._looks import load_catalogue
from meshwright._runner import run_build
from test_looks import _decode_png_rgb

REPO_ROOT = Path(__file__).resolve().parents[1]
BOTTLES = REPO_ROOT / "examples" / "potion_bottles.py"
WEATHER_DIALS = ("weathering", "wetness", "moss", "dust", "snow")
# Centres of the three liquids in the 768 px front-left view (the octagonal bottle's amber, the
# round flask's green, the tall bottle's red below its label), each sampled 21 px square.
LIQUIDS = {"amber": (255, 425), "green": (372, 455), "red": (520, 560)}


def _weathered_looks() -> list[dict]:
    return [
        lk
        for lk in load_catalogue()
        if any(float(lk["dials"].get(k, 0.0) or 0.0) > 0.0 for k in WEATHER_DIALS)
    ]


def _look_json(lk: dict, weathered: bool) -> dict:
    dials = dict(lk["dials"])
    if not weathered:
        for k in WEATHER_DIALS:
            dials[k] = 0.0
    return {"preset": lk["preset"], **dials}


def _patch_hsv(png: Path, centre: tuple[int, int]) -> tuple[float, float, float]:
    w, h, rgb = _decode_png_rgb(png)
    cx, cy = centre
    sums = [0.0, 0.0, 0.0]
    n = 0
    for y in range(cy - 10, cy + 11):
        for x in range(cx - 10, cx + 11):
            i = (y * w + x) * 3
            for c in range(3):
                sums[c] += rgb[i + c]
            n += 1
    r, g, b = (s / n / 255.0 for s in sums)
    return colorsys.rgb_to_hsv(r, g, b)


def _hue_gap(a: float, b: float) -> float:
    d = abs(a - b) % 1.0
    return min(d, 1.0 - d)


def test_catalogue_has_weathered_looks() -> None:
    names = {lk["name"] for lk in _weathered_looks()}
    assert {"gritty", "weathered_realistic"} <= names


@pytest.mark.parametrize("look_name", [lk["name"] for lk in _weathered_looks()])
def test_bottles_glass_keeps_transparency_and_hue_under_weathering(
    tmp_path: Path, look_name: str
) -> None:
    lk = next(x for x in _weathered_looks() if x["name"] == look_name)
    views = {}
    for weathered in (True, False):
        out = tmp_path / ("w" if weathered else "clean")
        report, _ = run_build(
            BOTTLES, out_dir=out, render="view", look=_look_json(lk, weathered), timeout=300
        )
        assert report["ok"], report["errors"]
        views[weathered] = out / "potion_bottles.png"
    for name, centre in LIQUIDS.items():
        h_w, s_w, _ = _patch_hsv(views[True], centre)
        h_c, s_c, _ = _patch_hsv(views[False], centre)
        # Seen through the glass, the liquid is coloured (opaque glass gave s < 0.03; transparent
        # glass 0.15 to 0.53 in gritty's drained colour) ...
        assert s_c > 0.08, (look_name, name, s_c)
        assert s_w > 0.08, (look_name, name, s_w)
        # ... and weathering keeps most of its saturation and its hue.
        assert s_w >= 0.6 * s_c, (look_name, name, s_w, s_c)
        assert _hue_gap(h_w, h_c) <= 0.05, (look_name, name, h_w, h_c)
