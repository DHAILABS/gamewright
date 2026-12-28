"""Slice 9c section 3: which way a section's width runs, grain along a path, and --only."""

from __future__ import annotations

import json
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._core import _build_asset_artifacts as core_build
from meshwright._image import import_image
from meshwright._runner import run_build

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_image_textures import _make_wood_png  # noqa: E402
from test_organic import _decode_png_rgb  # noqa: E402

BONE = "#d8cfb6"


def _size(*parts: mw.Part) -> list[float]:
    chk = json.loads(core_build(mw.asset("loft_axes", *parts), render="none")["check_json"])
    s = chk["size_m"]
    return [s["width"], s["height"], s["depth"]]


def _upright(**kw: object) -> mw.Part:
    # The jaw upright: 8 mm by 34 mm, rising 0.3 m and leaning 2 cm to the left.
    return mw.loft(
        [mw.section(mw.Point(0, 0, 0), 0.008, 0.034, **kw), mw.section(mw.Point(0.02, 0.3, 0), 0.008, 0.034, **kw)],
        sides=8,
        color=BONE,
    )


def test_section_width_runs_left_right_unless_the_path_does() -> None:
    # A near-vertical loft leaning sideways: w runs left-right, so it is thin seen from the front.
    x, _, z = _size(_upright())
    assert x < 0.02 + 0.008 + 0.002, x
    assert z > 0.034 - 0.002, z
    # Named: the width runs front-back.
    x, _, z = _size(_upright(w_along="front"))
    assert z < 0.008 + 0.002, z
    assert x > 0.02 + 0.03, x
    # A loft along the path left-right: w lies flat across it (front-back), h runs up.
    flat = mw.loft([mw.section(mw.Point(0, 0.5, 0), 0.1, 0.02), mw.section(mw.Point(0.4, 0.5, 0), 0.1, 0.02)], sides=8, color=BONE)
    x, y, z = _size(flat)
    assert abs(z - 0.1) < 0.003 and abs(y - 0.02) < 0.003, (x, y, z)
    # A loft along the path front-back: unchanged, w left-right.
    fwd = mw.loft([mw.section(mw.Point(0, 0.5, 0), 0.1, 0.02), mw.section(mw.Point(0, 0.5, 0.4), 0.1, 0.02)], sides=8, color=BONE)
    x, y, _ = _size(fwd)
    assert abs(x - 0.1) < 0.003 and abs(y - 0.02) < 0.003
    # A named direction along the path itself cannot lie across it.
    with pytest.raises(ValueError, match="w_along"):
        _size(mw.loft([mw.section(mw.Point(0, 0, 0), 0.1, 0.1, w_along="up"), mw.section(mw.Point(0, 0.4, 0), 0.1, 0.1)], color=BONE))
    with pytest.raises(ValueError, match="w_along"):
        mw.section(mw.Point(0, 0, 0), 0.1, 0.1, w_along="sideways")


def _stripe_contrast(png: Path) -> tuple[float, float]:
    """Mean colour change between neighbours across (left-right) and down the middle of the view."""
    w, h, rgb = _decode_png_rgb(png)
    x0, x1, y0, y1 = int(w * 0.44), int(w * 0.56), int(h * 0.30), int(h * 0.70)
    across = down = 0.0
    n = 0
    for y in range(y0, y1):
        for x in range(x0, x1):
            i = (y * w + x) * 3
            j = (y * w + x + 1) * 3
            k = ((y + 1) * w + x) * 3
            across += sum(abs(rgb[i + c] - rgb[j + c]) for c in range(3))
            down += sum(abs(rgb[i + c] - rgb[k + c]) for c in range(3))
            n += 1
    return across / n, down / n


def test_grain_along_runs_a_picture_along_a_tube(tmp_path: Path) -> None:
    src = tmp_path / "src.png"
    src.write_bytes(_make_wood_png(128, 128))  # stripes across its height: the grain runs along its width
    import_image(src, name="stripes", use="tile", size=0.2, source="test stripes", to=tmp_path / "textures")
    contrast = {}
    for grain in ("none", "along"):
        script = tmp_path / f"bone_{grain}.py"
        arg = ", grain='along'" if grain == "along" else ""
        script.write_text(
            "import meshwright as mw\n"
            "def build(seed=0):\n"
            f"    mat = mw.material(mw.image('stripes', size=0.2{arg}))\n"
            "    path = mw.path(mw.Point(0, 0.05, 0), mw.Point(0, 0.45, 0.01), mw.Point(0, 0.85, 0))\n"
            "    bone = mw.tube(path, 0.07, sides=24, material=mat).smooth(50.0)\n"
            "    return mw.asset('bone', bone, style='realistic')\n",
            encoding="utf-8",
        )
        rep, _ = run_build(script, out_dir=tmp_path / f"o_{grain}", render="front", quality="draft", timeout=300)
        assert rep["ok"], rep.get("errors")
        contrast[grain] = _stripe_contrast(Path(rep["files"]["png"]))
    across, down = contrast["none"]
    assert down > across, contrast  # rings round the bone
    across, down = contrast["along"]
    assert across > down, contrast  # grain along the bone
    with pytest.raises(ValueError, match="grain"):
        mw.image("stripes", grain="across")


def _walker_script(tmp_path: Path) -> Path:
    script = tmp_path / "walker.py"
    script.write_text(
        "import meshwright as mw\n"
        "import sys\n"
        f"sys.path.insert(0, {str(Path(__file__).resolve().parent)!r})\n"
        "from test_slice9c_rig_and_checks import _walker\n"
        "def build(seed=0):\n"
        "    keys = {0.0: mw.pose(), 0.5: mw.pose(spine=('right', -30.0)), 1.0: mw.pose()}\n"
        "    return _walker([mw.clip('bow', 1.0, keys)])\n",
        encoding="utf-8",
    )
    return script


def test_only_builds_and_renders_the_named_parts(tmp_path: Path) -> None:
    script = _walker_script(tmp_path)
    full, _ = run_build(script, out_dir=tmp_path / "full", render="none", timeout=120)
    assert full["ok"] and "only" not in full
    names = {p["name"] for p in full["parts"]}
    assert {"hips", "sole_l", "sole_r", "thigh_l_rod"} <= names
    rep, _ = run_build(script, out_dir=tmp_path / "soles", render="front, film bow", only="sole_*, hips", timeout=120)
    assert rep["ok"], rep.get("errors")
    assert rep["only"] == "sole_*, hips"
    assert {p["name"] for p in rep["parts"]} == {"hips", "sole_l", "sole_r"}
    assert rep["triangles"] < full["triangles"]
    assert Path(rep["files"]["renders"]["front"]).is_file() or Path(rep["files"]["png"]).is_file()
    assert Path(rep["files"]["films"]["bow"]).is_file()
    bad, _ = run_build(script, out_dir=tmp_path / "bad", render="none", only="skull", timeout=120)
    assert not bad["ok"] and bad["errors"][0]["code"] == "invalid_only"
    assert "'skull'" in bad["errors"][0]["message"] or '"skull"' in bad["errors"][0]["message"]
    with pytest.raises(ValueError, match="only"):
        run_build(script, out_dir=tmp_path / "x", render="none", only="hips", seeds=[0, 1])
