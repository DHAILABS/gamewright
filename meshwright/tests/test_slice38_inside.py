"""Slice 38, item 4: inside views clip at the near plane in every style.

The flat, toon and dial rasterisers dropped a triangle reaching behind an inside view's near plane,
so a floor under the camera (one large face) was missing and the studio showed through. The room
below has a 6 m floor box; from inside, the bottom right of the view is floor in every style.
"""

from __future__ import annotations

import colorsys
from pathlib import Path

import pytest

from meshwright._runner import run_build
from test_looks import _decode_png_rgb

ROOM = """
import meshwright as mw


def build(seed: int = 0):
    floor = mw.box(6.0, 0.1, 6.0, color="#8a6a4a", name="floor").move(down=0.05)
    back = mw.box(6.0, 2.6, 0.1, color="#c9c2b0", name="back_wall").move(up=1.3, back=3.0)
    left = mw.box(0.1, 2.6, 6.0, color="#b0a990", name="left_wall").move(up=1.3, left=3.0)
    table = mw.box(1.2, 0.75, 0.8, color="#6b4a2b", name="table").move(up=0.375, back=1.0)
    return mw.asset("room", floor, back, left, table, apart=True)
"""
VIEW = "inside at=(0.5,1.4,1.8) look=(-0.5,0.6,-1.5) fov=75"


def _patch_saturation(png: Path, x0: int, y0: int, size: int) -> float:
    w, _h, rgb = _decode_png_rgb(png)
    sums = [0.0, 0.0, 0.0]
    n = 0
    for y in range(y0, y0 + size):
        for x in range(x0, x0 + size):
            i = (y * w + x) * 3
            for c in range(3):
                sums[c] += rgb[i + c]
            n += 1
    r, g, b = (s / n / 255.0 for s in sums)
    return colorsys.rgb_to_hsv(r, g, b)[1]


@pytest.mark.parametrize(
    "kw",
    [
        {"style": "flat"},
        {"style": "toon"},
        {"style": "realistic"},
        {"look": "storybook"},
        {"look": "gritty"},
    ],
    ids=["flat", "toon", "realistic", "storybook", "gritty"],
)
def test_inside_view_draws_the_floor_under_the_camera(tmp_path: Path, kw: dict) -> None:
    script = tmp_path / "room.py"
    script.write_text(ROOM, encoding="utf-8")
    report, _ = run_build(script, out_dir=tmp_path / "out", render=VIEW, timeout=300, **kw)
    assert report["ok"], report["errors"]
    # Since slice 34 a single view is also written under its own name (`files["views"]`) beside
    # `<asset>.png`; both are the inside view. Read the one the report names for this view.
    pngs = [p for p in (tmp_path / "out").glob("*.png")]
    views = report["files"].get("views") or {}
    assert len(views) == 1, (views, pngs)
    view_png = Path(next(iter(views.values())))
    if not view_png.is_absolute():
        view_png = tmp_path / "out" / view_png
    assert view_png.exists(), view_png
    # The bottom right (the floor beside the camera's feet): brown floor, not the grey studio.
    sat = _patch_saturation(view_png, 880, 900, 100)
    assert sat > 0.15, (kw, sat)
