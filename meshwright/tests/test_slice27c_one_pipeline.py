"""Slice 27c: one pipeline for every look (first half).

The dial pipeline writes the flat, toon or atlas glTF family at declared switch points (`detail` 0,
`bands` 2.5, `light` 0.85), so a slider built with `pipeline="dials"` keeps each family's export
and never jumps; `style=` and `look=` of a preset agree byte for byte. The second half (deleting
the exact-preset route, so the same holds without `pipeline=`) is in
the design notes.
"""

from __future__ import annotations

import json
import shutil
import subprocess
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build
from test_look_sliders import _step_problems, _sweep_values
from test_looks import _decode_png_rgb

REPO_ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = REPO_ROOT / "examples"
CHEST = EXAMPLES / "loot_chest.py"
PRESETS = ("flat", "toon", "painted", "realistic")


def _build(tmp: Path, tag: str, script: Path = CHEST, render: str = "view", **kw) -> dict:
    kw.setdefault("quality", "draft")
    rep, _ = run_build(script, seed=0, out_dir=tmp / tag, render=render, **kw)
    assert rep["ok"], rep.get("errors")
    return rep


def _glb_json(rep: dict) -> dict:
    data = Path(rep["files"]["glb"]).read_bytes()
    n = int.from_bytes(data[12:16], "little")
    return json.loads(data[20 : 20 + n])


def _view(rep: dict) -> bytes:
    return _decode_png_rgb(Path(rep["files"]["png"]))[2]


# --- Real builds through each family never jump ------------------------------------------------

BUILT_SWEEPS = [
    ("flat", "saturation", 0.5),
    ("flat", "detail", 0.0),
    ("toon", "outline", 0.5),
    ("toon", "bands", 3.0),
    ("painted", "strokes", 0.5),
    ("painted", "light", 1.0),
    ("realistic", "gloss", 0.0),
    ("painted", "age", 0.0),
]


@pytest.mark.parametrize("preset,dial,at", BUILT_SWEEPS)
def test_a_built_slider_through_each_family_never_jumps(preset: str, dial: str, at: float, tmp_path: Path) -> None:
    """Real builds through the worker with `pipeline="dials"`: the chest's 768 px view through the
    preset's own value changes by small even steps, also where the export family switches."""
    specs = {d["name"]: d for d in [*mw.look.dials(), *mw.look.broad_dials()]}
    spec = specs[dial]
    vals = _sweep_values(float(spec["min"]), float(spec["max"]), at)
    imgs = []
    for i, v in enumerate(vals):
        rep = _build(tmp_path, f"s{i}", look=mw.look(preset, pipeline="dials", **{dial: v}))
        assert rep["look"]["pipeline"] == "dials"
        imgs.append(_view(rep))
    problems = _step_problems(f"{preset}/{dial}", vals, imgs, spec.get("switch_point"))
    assert not problems, "\n".join(problems)


# --- style= and look= agree ----------------------------------------------------------------------


@pytest.mark.parametrize("script", ["loot_chest", "toad"])
@pytest.mark.parametrize("preset", PRESETS)
def test_style_and_look_of_a_preset_agree_byte_for_byte(script: str, preset: str, tmp_path: Path) -> None:
    path = EXAMPLES / f"{script}.py"
    reps = [
        _build(tmp_path, "style", path, style=preset),
        _build(tmp_path, "name", path, look=preset),
        _build(tmp_path, "look", path, look=mw.look(preset)),
    ]
    glbs = [Path(r["files"]["glb"]).read_bytes() for r in reps]
    pngs = [Path(r["files"]["png"]).read_bytes() for r in reps]
    assert all(g == glbs[0] for g in glbs), [len(g) for g in glbs]
    assert all(p == pngs[0] for p in pngs)
    assert all(r["look"]["preset"] == preset for r in reps)


# --- The exporters' properties at the switch points ---------------------------------------------


def _has_color0(gj: dict) -> bool:
    return any("COLOR_0" in prim["attributes"] for m in gj["meshes"] for prim in m["primitives"])


def _flat_family(gj: dict) -> bool:
    """As `style="flat"` exports: no images, one plain material per palette colour (`COLOR_0` only
    where gradients, covers or deposits colour vertices)."""
    plain = [m for m in gj.get("materials", []) if m.get("name") != "toon_outline"]
    return (
        not gj.get("images")
        and len(plain) >= 2
        and all("baseColorTexture" not in m.get("pbrMetallicRoughness", {}) for m in plain)
        and all("toon" not in m.get("extras", {}).get("meshwright", {}) for m in plain)
    )


def _toon_materials(gj: dict) -> list[dict]:
    return [
        m
        for m in gj.get("materials", [])
        if m.get("name") != "toon_outline" and "toon" in m.get("extras", {}).get("meshwright", {})
    ]


def _unlit(gj: dict) -> bool:
    return any(
        "KHR_materials_unlit" in m.get("extensions", {})
        for m in gj.get("materials", [])
        if not m.get("name", "").startswith("outline")
    )


def test_the_switch_points_are_declared() -> None:
    specs = {d["name"]: d for d in mw.look.dials()}
    assert specs["detail"]["switch_point"] == 0.0
    assert specs["bands"]["switch_point"] == 2.5
    assert specs["light"]["switch_point"] == 0.85


def test_flat_family_at_detail_zero_and_atlas_above(tmp_path: Path) -> None:
    flat = _build(tmp_path, "d0", EXAMPLES / "barrel.py", render="none", look=mw.look("flat", saturation=0.6))
    atlas = _build(tmp_path, "d05", EXAMPLES / "barrel.py", render="none", look=mw.look("flat", detail=0.05))
    gf, ga = _glb_json(flat), _glb_json(atlas)
    assert _flat_family(gf) and "atlas" not in flat
    # The same materials, named per palette colour, as style="flat" writes.
    plain = _glb_json(_build(tmp_path, "sf", EXAMPLES / "barrel.py", render="none", style="flat"))
    assert [m["name"] for m in gf["materials"]] == [m["name"] for m in plain["materials"]]
    assert not _flat_family(ga) and ga.get("images") and "atlas" in atlas


def test_toon_family_from_bands_two_and_a_half(tmp_path: Path) -> None:
    t = _build(tmp_path, "b25", render="none", look=mw.look("toon", bands=2.5))
    n = _build(tmp_path, "b24", render="none", look=mw.look("toon", bands=2.4))
    gt, gn = _glb_json(t), _glb_json(n)
    assert _toon_materials(gt) and t["toon"]["bands"] == 3
    assert not _toon_materials(gn) and "toon" not in n
    # Below the switch the flat family still carries the outline shells, with their own material.
    assert _flat_family(gn)
    assert any(m.get("name") == "toon_outline" for m in gn["materials"])


def test_unlit_from_light_085(tmp_path: Path) -> None:
    u = _build(tmp_path, "l85", render="none", look=mw.look("painted", light=0.85))
    lit = _build(tmp_path, "l84", render="none", look=mw.look("painted", light=0.84))
    assert _unlit(_glb_json(u)) and not _unlit(_glb_json(lit))


# --- Godot ---------------------------------------------------------------------------------------

GODOT = shutil.which("godot")
LOOKS_FOR_GODOT = [
    ({"preset": "flat", "pipeline": "dials"}, "vertex"),
    ({"preset": "toon", "pipeline": "dials"}, "toon"),
    ({"preset": "painted", "pipeline": "dials"}, "unlit"),
    ({"preset": "realistic", "pipeline": "dials"}, "pbr"),
    ({"preset": "flat", "saturation": 0.7, "outline": 0.3}, "vertex"),
    ({"preset": "toon", "outline": 0.7, "simplify": 0.3}, "toon"),
    ({"preset": "painted", "warmth": 0.8}, "unlit"),
    ({"preset": "realistic", "gloss": 0.4}, "pbr"),
]


@pytest.mark.skipif(GODOT is None, reason="godot not installed")
@pytest.mark.parametrize("look,kind", LOOKS_FOR_GODOT, ids=[str(i) for i in range(len(LOOKS_FOR_GODOT))])
def test_godot_loads_the_chest_in_every_family(look: dict, kind: str, tmp_path: Path) -> None:
    rep = _build(tmp_path, "g", render="none", look=mw.look(look.pop("preset"), **look))
    gj = _glb_json(rep)
    if kind == "vertex":
        assert _flat_family(gj)
    elif kind == "toon":
        assert _toon_materials(gj)
    elif kind == "unlit":
        assert _unlit(gj)
    else:
        assert any("normalTexture" in m for m in gj["materials"])
    proc = subprocess.run(
        [GODOT, "--headless", "--script", str(REPO_ROOT / "tools" / "godot_check.gd"), "--", rep["files"]["glb"]],
        capture_output=True,
        text=True,
        timeout=300,
    )
    assert proc.returncode == 0, proc.stdout[-2000:] + proc.stderr[-2000:]
    line = [ln for ln in proc.stdout.splitlines() if ln.strip().startswith("{")][-1]
    gd = json.loads(line)
    assert gd["triangles"] == rep["triangles"]
    assert gd["animations"], "the lid's clip"


# --- The dial pipeline's sheet, tiles and checks match the style pipelines' ---------------------

TURNED = {"preset": "painted", "warmth": 0.6}


def _codes(rep: dict) -> set[str]:
    return {w["code"] for w in rep["warnings"]}


def test_a_film_only_render_draws_only_its_films(tmp_path: Path) -> None:
    rep = _build(tmp_path, "f", EXAMPLES / "strider.py", render="film walk", look=mw.look(**TURNED))
    assert "sheet" not in rep["files"] and "png" not in rep["files"]
    assert Path(rep["files"]["films"]["walk"]).exists()
    assert rep["look_measured"]["mean_saturation"] > 0


def test_a_single_tile_sees_every_part_from_the_geometry_views(tmp_path: Path) -> None:
    rep = _build(tmp_path, "t", EXAMPLES / "cabinet.py", render="front_left", look=mw.look(**TURNED))
    raw = Path(rep["files"]["png"]).read_bytes()
    assert int.from_bytes(raw[16:20], "big") == 1024 and "sheet" not in rep["files"]
    assert all(p["visible"] is True for p in rep["parts"])


@pytest.mark.parametrize("script", ["park_bench", "potion_bottles"])
def test_small_parts_and_parts_behind_glass_are_not_hidden(script: str, tmp_path: Path) -> None:
    """The park bench's bolts, nearly buried in the slats, and the liquids inside the potion
    bottles' glass count as visible, as on `style="realistic"`'s sheet."""
    look = mw.look("realistic", pipeline="dials")
    rep = _build(tmp_path, "s", EXAMPLES / f"{script}.py", render="sheet", look=look)
    assert "hidden_parts" not in _codes(rep), rep["warnings"]


def test_glass_inside_checks_run_on_the_dial_pipeline(tmp_path: Path) -> None:
    script = tmp_path / "wafer.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    pane = mw.box(0.24, 0.24, 0.001, material=mw.material('glass'), name='wafer_pane').place('bottom', at=mw.ORIGIN)\n"
        "    return mw.asset('empty_thin_glass', pane)\n",
        encoding="utf-8",
    )
    style = _build(tmp_path, "st", script, render="none", style="realistic")
    dials = _build(tmp_path, "di", script, render="none", look=mw.look("realistic", pipeline="dials"))
    assert {"glass_thin", "transparent_inside"} <= _codes(style)
    assert {"glass_thin", "transparent_inside"} <= _codes(dials)
