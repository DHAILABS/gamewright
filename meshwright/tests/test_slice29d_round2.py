"""Slice 29d, round 2: print findings from the second chat test (an enclosure of four printed parts).
Separate print objects without joints (`separate=True`, one STL each under `files["stl:<name>"]`),
warnings located on the model (`point_m`, `part`) with whose fault they are (`source`), seams between
overlapping parts said as such, sizes by name (`dims_mm`), and printing named in every game pack."""

from __future__ import annotations

import re
import struct
import zipfile
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _packs, _print
from meshwright import _guides
from meshwright._looks import _load_subject_asset

REPO = Path(__file__).resolve().parent.parent
TARGETS = REPO / "tests" / "targets" / "29d-print-findings" / "targets"
MM = 0.001


def _stl_count(path: Path) -> int:
    return struct.unpack("<I", path.read_bytes()[80:84])[0]


def test_mw_print_takes_separate() -> None:
    assert mw.print(separate=True)["separate"] is True
    with pytest.raises(ValueError, match="separate"):
        mw.print(separate="yes")  # type: ignore[arg-type]


def test_the_enclosure_prints_as_four_exact_objects_with_four_stls(tmp_path: Path) -> None:
    asset = _load_subject_asset(TARGETS / "enclosure.py", 0)
    files, rep, _ = _print.run(asset, tmp_path, None, False)
    names = [o["name"] for o in rep["objects"]]
    assert names == ["base", "body", "crown", "status_ring"]
    assert rep["method"] == "exact", rep["grid_reason"]
    assert rep["options"]["separate"] is True
    total = 0
    for o in rep["objects"]:
        assert o["method"] == "exact"
        key = f"stl:{o['name']}"
        assert Path(files[key]).name == o["file"] == f"enclosure_{o['name']}_mm.stl"
        assert _stl_count(Path(files[key])) == o["triangles"]
        total += o["triangles"]
        assert [o["dims_mm"][k] for k in ("width", "depth", "height")] == o["size"]
    # The all-in-one STL is still there, and the 3MF holds the four as named objects.
    assert _stl_count(Path(files["stl"])) == total == rep["triangles"]
    model = zipfile.ZipFile(files["3mf"]).read("3D/3dmodel.model").decode()
    assert len(re.findall(r"<object ", model)) == 4
    for n in names:
        assert f'name="{n}"' in model
    # The body's 3 mm walls read 3 mm, and no thin-wall warning, made by the print step or not.
    body = next(p for p in rep["parts"] if p["name"] == "body")
    assert abs(body["min_mm"] - 3.0) < 0.01
    codes = [w["code"] for w in rep["warnings"]]
    assert "print_thin_wall" not in codes and "print_small_detail" not in codes
    for w in rep["warnings"]:
        if w.get("point_mm") is not None:
            assert w["source"] == "model" and w["part"] in names and len(w["point_m"]) == 3


def test_without_separate_touching_parts_still_fuse(tmp_path: Path) -> None:
    base = mw.box(40 * MM, 5 * MM, 40 * MM, color="#808080", name="base").place("bottom", at=mw.ORIGIN)
    body = mw.box(30 * MM, 30 * MM, 30 * MM, color="#808080", name="body").place("bottom", at=base.at("top"))
    files, rep, _ = _print.run(mw.asset("pair", base, body, print=mw.print(process="fdm")), tmp_path, None, False)
    assert len(rep["objects"]) == 1 and rep["objects"][0]["file"] is None
    assert not any(k.startswith("stl:") for k in files)


def test_a_thin_model_wall_is_the_models_and_located_in_metres(tmp_path: Path) -> None:
    outer = mw.box(30 * MM, 20 * MM, 30 * MM, name="shell", color="#888888")
    inner = mw.box(28.4 * MM, 20 * MM, 28.4 * MM, name="in", color="#888888").move(up=0.8 * MM)
    a = mw.asset("thin", outer.cut(inner).named("shell"), print=mw.print(process="fdm", exact=False))
    _, rep, _ = _print.run(a, tmp_path, None, False)
    w = next(w for w in rep["warnings"] if w["code"] == "print_thin_wall")
    assert w["source"] == "model" and w["part"] == "shell"
    x, y, z = w["point_m"]
    # Inside the shell's own bounds in the script's metres (+Y up, centred on the origin).
    assert abs(x) <= 0.0151 and abs(y) <= 0.0101 and abs(z) <= 0.0151
    assert "print step made this" not in w["message"]


def test_a_wall_the_grid_thinned_says_so(tmp_path: Path) -> None:
    plate = mw.box(30 * MM, 1.1 * MM, 30 * MM, name="plate", color="#888888").turn(17).place("bottom", at=mw.ORIGIN)
    a = mw.asset("plate", plate, print=mw.print(process="fdm", resolution_mm=0.6))
    _, rep, _ = _print.run(a, tmp_path, None, False)
    w = next(w for w in rep["warnings"] if w["code"] == "print_thin_wall")
    assert w["source"] == "print_step"
    assert "1.1 mm thick there in the model" in w["message"] and "resolution_mm=" in w["message"]


def test_every_game_pack_names_the_print_pack() -> None:
    line = 'To 3D print it, read `guide(pack="print")`'
    for p in _packs.PURPOSES:
        for s in (None, *_packs.STYLE_IDS):
            text = _packs.pack_text(p.id, s)
            assert line in text, (p.id, s)
            assert _packs.words(p.id, s) <= _packs.WORD_LIMIT
    assert line not in _packs.pack_text("print", None)


def test_the_printing_chapter_says_round_2() -> None:
    text = _guides.body("printing")
    for words in ("separate=True", 'files["stl:<name>"]', "point_m", '"print_step"', "print_seam", "dims_mm", "Axis order"):
        assert words in text, words


def test_a_seam_between_overlapping_parts_is_not_a_small_detail(tmp_path: Path) -> None:
    # The toy robot's neck dips into its torso and head: the seam is said as such, with union.
    asset = _load_subject_asset(REPO / "examples" / "toy_robot.py", 0)
    _, rep, _ = _print.run(asset, tmp_path, {"format": "stl"}, False)
    seam = next(w for w in rep["warnings"] if w["code"] == "print_seam")
    assert seam["advice"] is True and "neck" in seam["parts"] and "part.union" in seam["message"]
    small = [w for w in rep["warnings"] if w["code"] == "print_small_detail"]
    assert not any("'neck' stands only" in w["message"] for w in small)
    assert next(p for p in rep["parts"] if p["name"] == "neck")["seam"] is True
