"""Slice 23: `mw.scatter` end to end: the one-call forms, seeded determinism, `report["scatter"]`,
glTF instances and the budget, the two examples in three styles, Godot, and a build round's time."""

from __future__ import annotations

import json
import shutil
import struct
import subprocess
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._library import search_library
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
GODOT_BIN = shutil.which("godot")


def _glb_json(path: Path) -> dict:
    raw = path.read_bytes()
    assert raw[:4] == b"glTF"
    n = struct.unpack("<I", raw[12:16])[0]
    return json.loads(raw[20 : 20 + n].decode("utf-8"))


def _slab() -> mw.Part:
    return mw.box(1.0, 0.1, 1.0, color="#6b5a45", name="slab").place("bottom", at=mw.ORIGIN)


def _pebble() -> mw.Part:
    return mw.box(0.04, 0.02, 0.03, color="#8a8a80", name="pebble")


def _copy_bounds(asset: mw.Asset, prefix: str) -> list[tuple[float, ...]]:
    out = []
    for p in asset.parts:
        if (p.name or "").startswith(prefix):
            lo, hi = p.bounds
            out.append(tuple(round(v, 6) for v in (lo.x, lo.y, lo.z, hi.x, hi.y, hi.z)))
    return out


def test_one_call_forms_return_groups_or_a_merged_part() -> None:
    slab = _slab()
    on_top = mw.scatter(_pebble(), over=slab, facing="up", count=20, spacing=0.01, seed=1)
    assert isinstance(on_top, mw.Group) and on_top.name == "slab_scatter"
    ground = mw.scatter([_pebble(), mw.box(0.03, 0.03, 0.03, color="#777777", name="cube")], region=(1.2, 0.8),
                        at=(3.0, 0.0, 0.0), count=15, weights=[3, 1], seed=1)
    assert ground.name == "ground_scatter"
    lo, hi = ground.bounds
    assert lo.x > 3.0 - 0.65 and hi.x < 3.0 + 0.65 and lo.y > -0.01
    row = mw.scatter(_pebble(), along=mw.path([(-0.4, 0.1, 0.0), (0.4, 0.1, 0.0)], smooth=False), over=slab,
                     spacing=0.005, turn=0, sink=0, name="row")
    assert row.name == "row"
    merged = mw.scatter(_pebble(), over=slab, facing="up", count=12, merge=True, name="gravel", seed=2)
    assert isinstance(merged, mw.Part) and merged.name == "gravel"
    a = mw.asset("forms", slab, on_top, ground, row, merged, budget=5000, style="flat")
    names = [p.name for p in a.parts]
    assert sum(n.startswith("slab_scatter_pebble_") for n in names) == 20
    assert sum(n.startswith("ground_scatter_") for n in names) == 15
    # 0.8 m of path, 4 cm pebbles 5 mm apart: 17 fit.
    assert sum(n.startswith("row_pebble_") for n in names) == 17


def test_same_seed_same_copies_other_seed_other_copies() -> None:
    def build(seed: int) -> list[tuple[float, ...]]:
        slab = _slab()
        s = mw.scatter(_pebble(), over=slab, facing="up", density=60, spacing=0.02, scale=(0.8, 1.2),
                       name="grit", seed=seed)
        return _copy_bounds(mw.asset("grit", slab, s, style="flat"), "grit_")

    assert build(4) == build(4)
    assert build(4) != build(5)
    # Without seed=, the seed comes from the build seed and the scatter's name.
    slab = _slab()
    a = mw.scatter(_pebble(), over=slab, facing="up", count=10, name="a")
    b = mw.scatter(_pebble(), over=slab, facing="up", count=10, name="a")
    assert _copy_bounds(mw.asset("x", slab, a, style="flat"), "a_") == _copy_bounds(
        mw.asset("y", _slab(), b, style="flat"), "a_"
    )


def test_wrong_arguments_say_what_to_give() -> None:
    slab = _slab()
    with pytest.raises(ValueError, match="say where copies go"):
        mw.scatter(_pebble())
    with pytest.raises(ValueError, match="unknown mask"):
        mw.scatter(_pebble(), over=slab, mask="wear")
    with pytest.raises(TypeError, match="meshwright.Path"):
        mw.scatter(_pebble(), along=[(0, 0, 0), (1, 0, 0)])
    with pytest.raises(ValueError, match="only used with region"):
        mw.scatter(_pebble(), over=slab, at=(1, 0, 0))
    with pytest.raises(ValueError, match="needs a soft cover|soft cover"):
        mw.scatter(_pebble(), over=slab, mask="cover")
    with pytest.raises(ValueError, match="sides"):
        mw.scatter(_pebble(), over=slab, facing="sideways")
    with pytest.raises(ValueError, match="weights"):
        mw.scatter([_pebble()], over=slab, weights=[1, 2])


def test_report_counts_copies_apart_and_the_glb_shares_meshes(tmp_path: Path) -> None:
    script = tmp_path / "floor.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        "    cap = mw.lathe([(0, 0), (0.03, 0), (0.02, 0.02), (0, 0.025)], sides=12, color='#a0522d', name='cap')\n"
        "    stem = mw.cylinder(0.008, 0.03, sides=10, color='#e8dcc0', name='stem').place('bottom', at=mw.ORIGIN)\n"
        "    shroom = mw.group('shroom', stem, cap.place('bottom', at=stem.at('top')))\n"
        "    s = mw.scatter(shroom, region=1.0, count=40, scale=(0.8, 1.2), name='shrooms', seed=seed)\n"
        "    return mw.asset('floor', s, budget=1500, style='flat')\n",
        encoding="utf-8",
    )
    rep, _ = run_build(script, seed=0, out_dir=tmp_path / "out", render="none", timeout=300)
    assert rep["ok"] is True, rep["errors"]
    sc = rep["scatter"]
    assert sc["copies"] == 40
    assert sc["copy_triangles"] == rep["triangles"] > 1500
    assert sc["unique_triangles"] <= 1500
    entry = sc["scatters"][0]
    assert entry["name"] == "shrooms" and entry["on"] == "ground" and entry["meshes"] <= 8
    assert set(entry) >= {"copies", "kinds", "merged", "meshes", "triangles", "unique_triangles", "tried",
                          "rejected", "floating", "overlapping"}
    assert entry["floating"] == 0 and entry["overlapping"] == 0
    j = _glb_json(Path(rep["files"]["glb"]))
    assert len(j["meshes"]) == rep["instancing"]["unique_meshes"] <= 8
    assert rep["instancing"]["meshes_saved"] >= 80 - 8
    assert not any(w["code"] in ("floating_parts", "scatter_floating") for w in rep["warnings"]), rep["warnings"]


def test_assets_without_scatter_have_no_scatter_key(tmp_path: Path) -> None:
    rep, _ = run_build(REPO_ROOT / "examples" / "bookshelf.py", seed=0, out_dir=tmp_path / "o", render="none",
                       timeout=300)
    assert rep["ok"] is True
    assert "scatter" not in rep


@pytest.mark.parametrize("style", ["realistic", "painted", "toon"])
def test_mossy_log_builds_clean_in_three_styles(tmp_path: Path, style: str) -> None:
    rep, _ = run_build(REPO_ROOT / "examples" / "mossy_log.py", seed=0, out_dir=tmp_path / style,
                       render="none", style=style, timeout=600)
    assert rep["ok"] is True, rep["errors"]
    assert not [w for w in rep["warnings"] if w["code"].startswith("scatter_") or w["code"] in
                ("floating_parts", "sunk_too_deep", "not_grounded")], rep["warnings"]
    by_name = {e["name"]: e for e in rep["scatter"]["scatters"]}
    assert set(by_name) == {"mushrooms", "pebbles", "ferns"}
    assert by_name["mushrooms"]["on"] == "log" and by_name["mushrooms"]["copies"] == 32
    assert by_name["pebbles"]["merged"] is True and by_name["pebbles"]["meshes"] == 1
    assert by_name["ferns"]["copies"] == 6
    if style != "toon":
        assert rep["instancing"]["meshes_saved"] > 40


def test_bookshelf_filled_packs_every_shelf_without_overlap(tmp_path: Path) -> None:
    rep, _ = run_build(REPO_ROOT / "examples" / "bookshelf_filled.py", seed=0, out_dir=tmp_path / "b",
                       render="none", timeout=300)
    assert rep["ok"] is True and rep["clean"] is True, (rep["errors"], rep["warnings"])
    by_name = {e["name"]: e for e in rep["scatter"]["scatters"]}
    assert by_name["books"]["copies"] >= 60 and by_name["books"]["meshes"] <= 5 * 4 * 2
    assert by_name["books_some"]["copies"] == 11
    assert all(e["overlapping"] == 0 and e["floating"] == 0 for e in by_name.values())


def test_keyword_search_finds_the_scatter_seed_entry() -> None:
    for words in ("mossy log", "mushrooms on a log", "scatter", "forest floor ferns"):
        res = search_library(words, library_dir=REPO_ROOT / "library")
        assert res["results"] and res["results"][0]["name"] == "mossy_log", (words, res["results"][:2])


def test_a_build_round_takes_seconds(tmp_path: Path) -> None:
    # Best of three against the same limit: a loaded machine slows one round, not all three.
    best = float("inf")
    for i in range(3):
        t0 = time.perf_counter()
        rep, _ = run_build(REPO_ROOT / "examples" / "mossy_log.py", seed=0, out_dir=tmp_path / f"r{i}",
                           render="none", style="flat", timeout=600)
        best = min(best, time.perf_counter() - t0)
        assert rep["ok"] is True
    assert best < 15.0, f"best of three rounds took {best:.1f} s"


@pytest.mark.skipif(GODOT_BIN is None, reason="godot not on PATH")
def test_godot_loads_scattered_instances(tmp_path: Path) -> None:
    for script, style in (("mossy_log.py", "realistic"), ("mossy_log.py", "painted"), ("bookshelf_filled.py", None)):
        rep, _ = run_build(REPO_ROOT / "examples" / script, seed=0, out_dir=tmp_path / f"{script}{style}",
                           render="none", style=style, timeout=600)
        assert rep["ok"] is True
        proc = subprocess.run(
            [GODOT_BIN, "--headless", "--script", str(REPO_ROOT / "tools" / "godot_game_check.gd"), "--",
             rep["files"]["glb"]],
            cwd=REPO_ROOT, capture_output=True, text=True, check=False, timeout=120,
        )
        assert proc.returncode == 0, proc.stdout + proc.stderr
        g = json.loads([ln for ln in proc.stdout.splitlines() if ln.strip().startswith("{")][-1])
        assert g["ok"] is True
        assert g["instancing"]["unique_mesh_ids"] < g["instancing"]["mesh_nodes"], g["instancing"]
        assert g["instancing"]["meshes_saved"] == rep["instancing"]["meshes_saved"]
        assert g["visible_triangles"] == rep["triangles"], (g["visible_triangles"], rep["triangles"])
