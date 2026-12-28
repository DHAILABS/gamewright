"""Slice 27b: shape dials (`wobble`, `chunkiness`, `softness`, `faceting`, `detail_scale`).

Each dial at 0 builds byte for byte as before; each moves the silhouette without a jump; the loot
chest stays clean (joints, contacts, the hinge, the budget) with every dial at 1; same dials, same
bytes; and the dials go through the look's JSON, dict, saved file, the worker and the report.
"""

from __future__ import annotations

import importlib.util
import json
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._core import _render_look_rgb
from meshwright._runner import run_build
from test_looks import _load_loot_chest

REPO_ROOT = Path(__file__).resolve().parent.parent
CHEST = REPO_ROOT / "examples" / "loot_chest.py"
SHAPE = ("wobble", "chunkiness", "softness", "faceting", "detail_scale")
ALL_ONE = {d: 1.0 for d in SHAPE}
# A step of a nine-step sweep may be at most this many times the larger of its neighbours.
STEP_MULTIPLE = 3.0
STEP_FLOOR = 0.002
# Warnings that would mean a dial broke the asset (rather than changed its look).
BROKEN = {
    "floating_parts",
    "floating_when_moved",
    "hinge_off_part",
    "socket_off_part",
    "not_grounded",
    "sunk_too_deep",
    "inside_out",
    "coplanar_overlap",
    "tips_over",
}


def _build(tmp: Path, tag: str, look: object, render: str = "none", script: Path = CHEST) -> dict:
    rep, _ = run_build(script, seed=0, out_dir=tmp / tag, render=render, look=look, quality="draft")
    assert rep["ok"], rep.get("errors")
    return rep


def _glb(rep: dict) -> bytes:
    return Path(rep["files"]["glb"]).read_bytes()


def test_shape_dials_are_listed_with_ranges_and_default_to_zero() -> None:
    specs = mw.look.shape_dials()
    assert [s["name"] for s in specs] == list(SHAPE)
    for s in specs:
        assert (s["min"], s["max"], s["default"]) == (0.0, 1.0, 0.0)
        assert s["description"]
    plain = mw.look("painted")
    for d in SHAPE:
        assert getattr(plain, d) == 0.0
    lk = mw.look("painted", wobble=0.25, detail_scale=0.5)
    assert (lk.wobble, lk.detail_scale, lk.softness) == (0.25, 0.5, 0.0)
    # Shape dials are their own table: the look and broad dial tables are as they were.
    names = {s["name"] for s in [*mw.look.dials(), *mw.look.broad_dials()]}
    assert not names & set(SHAPE)


@pytest.mark.parametrize("dial", SHAPE)
def test_out_of_range_shape_dials_are_refused(dial: str) -> None:
    with pytest.raises(ValueError, match=dial):
        mw.look("painted", **{dial: 1.2})
    with pytest.raises(ValueError, match=dial):
        mw.look("painted", **{dial: -0.01})


def test_shape_dials_go_through_json_dict_mix_and_a_saved_file(tmp_path: Path) -> None:
    lk = mw.look("toon", wobble=0.3, softness=0.7)
    data = json.loads(lk.to_json())
    assert (data["wobble"], data["softness"]) == (0.3, 0.7)
    assert "chunkiness" not in data  # only turned dials are written
    assert "wobble" not in json.loads(mw.look("toon").to_json())
    back = mw.look(data)
    assert (back.wobble, back.softness) == (0.3, 0.7)
    assert lk.to_dict()["wobble"] == 0.3
    half = mw.look.mix(mw.look("toon"), lk, 0.5)
    assert abs(half.wobble - 0.15) < 1e-9 and abs(half.softness - 0.35) < 1e-9
    path = lk.save(str(tmp_path / "wobbly.json"), name="wobbly")
    loaded = mw.look.load(path)
    assert (loaded.wobble, loaded.softness) == (0.3, 0.7)


@pytest.mark.parametrize("dial", SHAPE)
def test_each_shape_dial_at_zero_builds_byte_for_byte_as_before(dial: str, tmp_path: Path) -> None:
    plain = _build(tmp_path, "plain", mw.look("painted"))
    zero = _build(tmp_path, "zero", mw.look("painted", **{dial: 0.0}))
    assert _glb(zero) == _glb(plain)
    assert "shape" not in zero
    assert "shape" not in zero["look"]


def _silhouette(rgb: bytes) -> list[bool]:
    bg = rgb[0:3]
    return [
        abs(rgb[i] - bg[0]) + abs(rgb[i + 1] - bg[1]) + abs(rgb[i + 2] - bg[2]) > 24
        for i in range(0, len(rgb), 3)
    ]


def _mismatch(a: list[bool], b: list[bool]) -> float:
    return sum(x != y for x, y in zip(a, b)) / max(len(a), 1)


@pytest.mark.parametrize("dial", SHAPE)
def test_each_shape_dial_moves_the_silhouette_without_a_jump(dial: str) -> None:
    """Nine steps from 0 to 1 on the loot chest: the share of pixels whose inside/outside changes
    between two steps is never more than STEP_MULTIPLE times the larger of its neighbours (plus
    STEP_FLOOR), and the dial at 1 does change the picture (chunkiness, faceting and detail_scale
    on the chest work mostly inside its outline, so their silhouette may stay as it was)."""
    chest = _load_loot_chest()
    vals = [i / 8 for i in range(9)]
    imgs = [_render_look_rgb(chest, mw.look("painted", **{dial: v}).to_json(), size=160, quality="draft") for v in vals]
    sil = [_silhouette(img) for img in imgs]
    steps = [_mismatch(sil[i], sil[i + 1]) for i in range(8)]
    for i, s in enumerate(steps):
        nbrs = [steps[j] for j in (i - 1, i + 1) if 0 <= j < 8]
        assert s <= STEP_MULTIPLE * max(nbrs) + STEP_FLOOR, f"{dial}: steps {[round(x, 4) for x in steps]}"
    assert imgs[0] != imgs[8], dial


@pytest.mark.parametrize("dial", [*SHAPE, "all"])
@pytest.mark.parametrize("preset", ["flat", "toon", "painted", "realistic"])
def test_the_chest_stays_whole_at_one(preset: str, dial: str, tmp_path: Path) -> None:
    dials = ALL_ONE if dial == "all" else {dial: 1.0}
    rep = _build(tmp_path, "one", mw.look(preset, **dials))
    codes = {w["code"] for w in rep["warnings"]}
    assert not codes & BROKEN, codes
    assert rep["triangles"] <= rep["budget"] or preset == "toon"
    assert rep["shape"]["dials"] == dials
    assert rep["look"]["shape"] == dials
    # The lid's hinge and the loot socket are still there and still on their parts.
    assert rep["joints"] and rep["sockets"]


def test_shape_dials_are_deterministic(tmp_path: Path) -> None:
    look = mw.look("painted", wobble=0.6, chunkiness=0.4, softness=0.5, faceting=0.3, detail_scale=0.7)
    a = _build(tmp_path, "a", look)
    b = _build(tmp_path, "b", look)
    assert _glb(a) == _glb(b)
    assert a["shape"] == b["shape"]


def test_the_report_says_what_the_shape_dials_did(tmp_path: Path) -> None:
    rep = _build(tmp_path, "r", mw.look("painted", **ALL_ONE))
    shape = rep["shape"]
    for key in ("dials", "rows", "thickened_parts", "softened_parts", "faceted_parts", "warped_parts", "wobble_cell_m"):
        assert key in shape
    assert shape["warped_parts"] > 0 and shape["thickened_parts"] > 0 and shape["softened_parts"] > 0
    assert any(r["now"] < r["pieces"] for r in shape["rows"])
    # Faceting says so as an allowance rather than a warning.
    assert any(a["check"] == "faceted_curve" for a in rep.get("allowances", []))


def test_shape_dials_through_the_worker(tmp_path: Path) -> None:
    out = tmp_path / "worker"
    proc = subprocess.run(
        [
            sys.executable, "-m", "meshwright._worker",
            "--script", str(CHEST), "--out", str(out), "--render", "none", "--quality", "draft",
            "--look", json.dumps({"preset": "painted", "wobble": 0.5, "softness": 0.5}),
        ],
        capture_output=True, text=True, timeout=600,
    )
    rep = json.loads((out / "report.json").read_text())
    assert rep["ok"], (proc.stderr, rep.get("errors"))
    assert rep["look"]["shape"] == {"wobble": 0.5, "softness": 0.5}
    assert rep["shape"]["dials"] == {"wobble": 0.5, "softness": 0.5}


def test_a_dial_strip_of_a_shape_dial(tmp_path: Path) -> None:
    rep = _build(tmp_path, "strip", mw.look("painted"), render="dial: wobble")
    assert Path(rep["files"]["png"]).exists()


def _chest_module():
    spec = importlib.util.spec_from_file_location("loot_chest_27b", CHEST)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


@pytest.mark.parametrize("name", ["toy", "heirloom"])
def test_the_chest_as_a_toy_and_as_an_heirloom(name: str, tmp_path: Path) -> None:
    look = _chest_module().LOOKS[name]
    rep = _build(tmp_path, name, look, render="view")
    codes = {w["code"] for w in rep["warnings"]}
    assert not codes & BROKEN, codes
    assert rep["triangles"] <= rep["budget"]
    if name == "toy":
        assert look.softness > 0.5 and look.chunkiness > 0.5 and look.faceting < 0.3 and look.wobble == 0.0
    else:
        assert look.wobble > 0.5 and look.broad["age"] > 0.5
