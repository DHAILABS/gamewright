"""Slice 23c (brief section 1 and 2b items 9, 10): scatter findings from the web session's carousel
assets (mushroom house, fruit cart, mountain stream; frozen copies) and its film's valley."""

from __future__ import annotations

import json
import struct
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
FROZEN = REPO_ROOT / "tests" / "assets" / "web_frozen"
HOUSE = FROZEN / "mushroom_house.py"
CART = FROZEN / "fruit_cart.py"
STREAM = FROZEN / "mountain_stream.py"


def _glb_json(path: Path) -> dict:
    raw = path.read_bytes()
    n = struct.unpack("<I", raw[12:16])[0]
    return json.loads(raw[20 : 20 + n].decode("utf-8"))


def _variant(tmp_path: Path, src: Path, name: str, swaps: list[tuple[str, str]]) -> Path:
    text = src.read_text(encoding="utf-8")
    for a, b in swaps:
        assert a in text, a
        text = text.replace(a, b)
    p = tmp_path / f"{name}.py"
    p.write_text(text, encoding="utf-8")
    return p


def _codes(rep: dict) -> list[str]:
    return [w["code"] for w in rep["warnings"]]


def _slab(w: float = 1.0) -> mw.Part:
    return mw.box(w, 0.1, w, color="#6b5a45", name="slab").place("bottom", at=mw.ORIGIN)


def _ball(r: float, name: str, color: str = "#c0402a") -> mw.Part:
    prof = [(0.0, 0.0), (r * 0.7, r * 0.3), (r, r), (r * 0.7, r * 1.7), (0.0, 2 * r)]
    return mw.lathe(prof, sides=10, smooth=True, color=color, name=name)


def _pal() -> mw.Palette:
    return mw.palette({"a": "#6b5a45", "b": "#c0402a", "c": "#3f8f34", "d": "#2a8a2a", "e": "#8a8a80"})


# --- 1.1 merge keeps the item's settings ------------------------------------------------------------


def _flower(name: str) -> mw.Group:
    stalk = mw.cylinder(0.008, 0.12, sides=6, color="#3f8f34", name=f"{name}_stalk").place("bottom", at=mw.ORIGIN)
    head = _ball(0.03, f"{name}_head").place("bottom", at=stalk.at("top"))
    return mw.group(name, stalk, head)


def test_merged_scatter_part_keeps_outline_in_the_build(tmp_path: Path) -> None:
    body = (
        "import meshwright as mw\n\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    slab = mw.box(1.0, 0.1, 1.0, color='#6b5a45', name='slab').place('bottom', at=mw.ORIGIN)\n"
        "    stalk = mw.cylinder(0.008, 0.12, sides=6, color='#3f8f34', name='stalk').place('bottom', at=mw.ORIGIN)\n"
        "    head = mw.cylinder(0.03, 0.02, sides=10, color='#c0402a', name='head').place('bottom', at=stalk.at('top'))\n"
        "    item = mw.group('flower', stalk, head).outline(OUTLINE)\n"
        "    s = mw.scatter(item, over=slab, facing='up', count=10, spacing=0.02, merge=True, name='flowers', seed=3)\n"
        "    return mw.asset('fl', slab, s, palette=mw.palette({'a': '#6b5a45', 'b': '#3f8f34', 'c': '#c0402a'}), style='toon')\n"
    )
    out = {}
    for label, ov in (("off", "None"), ("default", "0.018")):
        p = tmp_path / f"fl_{label}.py"
        p.write_text(body.replace("OUTLINE", ov))
        rep, _ = run_build(p, out_dir=tmp_path / label, render="none", timeout=120)
        out[label] = rep["outline_triangles"]
    # Outline off on the item: the merged scatter draws no outline hull, only the slab's.
    slab_only = 12
    assert out["off"] == slab_only, out
    assert out["default"] > slab_only


# --- 1.2 one warning per scatter and item part -------------------------------------------------------


def test_house_without_merge_gives_one_warning_per_scattered_item(tmp_path: Path) -> None:
    p = _variant(tmp_path, HOUSE, "house_unmerged", [
        ("sink=0.05, merge=True, name=\"grass_tufts\"", "sink=0.05, name=\"grass_tufts\""),
        ("sink=0.04, merge=True, name=\"flowers\"", "sink=0.04, name=\"flowers\""),
    ])
    rep, _ = run_build(p, out_dir=tmp_path / "out", render="sheet", timeout=300)
    assert rep["ok"], rep["errors"]
    per_copy = [w for w in rep["warnings"] if w["code"] in ("toon_banding", "outline_gap", "faceted_curve")
                and (w.get("part") or "").startswith(("grass_tufts_", "flowers_"))]
    # At most one line per scatter, item part and check (was about 35 lines).
    keys = [(w["code"], w.get("node"), w["message"].split("'")[3] if w.get("parts") else w.get("part")) for w in per_copy]
    assert len(keys) == len(set(keys)), keys
    assert len(per_copy) <= 6, [w["message"] for w in per_copy]
    names = {e["name"] for e in rep["scatter"]["scatters"]}
    assert names == {"grass_tufts", "flowers"}


# --- 1.3 report["scatter"] for every scatter ----------------------------------------------------------


def test_house_and_cart_report_every_scatter(tmp_path: Path) -> None:
    rep, _ = run_build(HOUSE, out_dir=tmp_path / "house", render="none", timeout=300)
    by = {e["name"]: e for e in rep["scatter"]["scatters"]}
    assert set(by) == {"grass_tufts", "flowers"} and all(e["merged"] for e in by.values())
    assert by["grass_tufts"]["copies"] == 22 and by["flowers"]["copies"] == 12
    rep, _ = run_build(CART, out_dir=tmp_path / "cart", render="none", timeout=300)
    names = {e["name"] for e in rep["scatter"]["scatters"]}
    assert len(names) == 6 and "crate_apples_layer1" in names


# --- 1.4 a scatter over a mound: warn when short; negative spacing; pile ------------------------------


def _mound() -> mw.Part:
    prof = [(0.35, 0.0), (0.3, 0.08), (0.18, 0.16), (0.0, 0.19)]
    return mw.lathe(prof, sides=24, smooth=True, color="#6b5a45", name="mound")


def test_scatter_over_a_mound_that_falls_short_says_so(tmp_path: Path) -> None:
    p = tmp_path / "mound.py"
    p.write_text(
        "import meshwright as mw\n\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    prof = [(0.35, 0.0), (0.3, 0.08), (0.18, 0.16), (0.0, 0.19)]\n"
        "    mound = mw.lathe(prof, sides=24, smooth=True, color='#6b5a45', name='mound')\n"
        "    apple = mw.lathe([(0.0, 0.0), (0.04, 0.02), (0.05, 0.05), (0.035, 0.09), (0.0, 0.1)], sides=10, smooth=True, color='#c0402a', name='apple')\n"
        "    s = mw.scatter(apple, over=mound, facing='up', count=26, name='fruit', seed=2)\n"
        "    return mw.asset('mound', mound, s, palette=mw.palette({'a': '#6b5a45', 'b': '#c0402a'}), style='flat')\n"
    )
    rep, _ = run_build(p, out_dir=tmp_path / "o", render="none", timeout=120)
    e = rep["scatter"]["scatters"][0]
    assert e["wanted"] == 26 and e["copies"] < 26
    assert {"scatter_short", "scatter_empty"} & set(_codes(rep)), rep["warnings"]


def test_pile_heaps_copies_that_touch_and_do_not_pass_through(tmp_path: Path) -> None:
    p = tmp_path / "pile.py"
    p.write_text(
        "import meshwright as mw\n\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    prof = [(0.2, 0.0), (0.17, 0.05), (0.1, 0.1), (0.0, 0.11)]\n"
        "    mound = mw.lathe(prof, sides=24, smooth=True, color='#6b5a45', name='mound')\n"
        "    apple = mw.lathe([(0.0, 0.0), (0.04, 0.02), (0.05, 0.05), (0.035, 0.09), (0.0, 0.1)], sides=10, smooth=True, color='#c0402a', name='apple')\n"
        "    s = mw.scatter(apple, over=mound, facing='up', count=26, pile=True, tilt=20, name='fruit', seed=2)\n"
        "    return mw.asset('pile', mound, s, palette=mw.palette({'a': '#6b5a45', 'b': '#c0402a'}), style='flat')\n"
    )
    rep, _ = run_build(p, out_dir=tmp_path / "o", render="none", timeout=120)
    e = rep["scatter"]["scatters"][0]
    assert e["copies"] == 26, e
    assert e["overlapping"] == 0 and e["floating"] == 0, e
    bad = {"scatter_overlap", "scatter_floating", "floating_parts", "scatter_short", "scatter_empty"}
    assert not bad & set(_codes(rep)), rep["warnings"]
    # Heaped: some copies rest on others, above the mound's own top.
    tops = [p["bounds_m"]["min"][1] for p in rep["parts"] if p["name"].startswith("fruit_")]
    assert max(tops) > 0.11


def test_pile_refuses_region_and_merge() -> None:
    with pytest.raises(ValueError, match="pile"):
        mw.scatter(_ball(0.03, "b"), region=1.0, count=5, pile=True)
    with pytest.raises(ValueError, match="pile"):
        mw.scatter(_ball(0.03, "b"), over=_slab(), count=5, pile=True, merge=True)
    with pytest.raises(TypeError, match="pile"):
        mw.scatter(_ball(0.03, "b"), over=_slab(), count=5, pile=1)


def test_frozen_cart_with_pile_in_place_of_negative_spacing_is_clean(tmp_path: Path) -> None:
    p = _variant(tmp_path, CART, "cart_pile", [("spacing=-0.02", "pile=True")])
    rep, _ = run_build(p, out_dir=tmp_path / "o", render="none", timeout=300)
    scat = [w for w in rep["warnings"] if w["code"].startswith("scatter_") or w["code"] == "floating_parts"]
    assert not scat, scat
    assert all(e["overlapping"] == 0 for e in rep["scatter"]["scatters"])


def test_negative_spacing_still_reports_copies_passing_through(tmp_path: Path) -> None:
    rep, _ = run_build(CART, out_dir=tmp_path / "o", render="none", timeout=300)
    assert "scatter_overlap" in _codes(rep)


# --- 1.5 to 1.8: clusters, avoid, covered ground, seating ---------------------------------------------


def test_clusters_over_ground_facing_up_place_what_was_asked() -> None:
    land = mw.terrain(6.0, 6.0, kind="hills", height=0.3, seed=2)
    ground = land
    # A block to avoid over a third of the tile: no cluster centre may fall in or beside it.
    block = mw.box(2.0, 3.0, 6.0, color="#8a8a80", name="block").place("bottom", at=mw.Point(2.0, -1.0, 0.0))
    tuft = mw.cylinder(0.02, 0.1, sides=6, color="#3f8f34", name="tuft")
    s = mw.scatter(tuft, over=ground, facing="up", clusters=(6, 0.5), count=22, spacing=0.03, avoid=block,
                   name="tufts", seed=4)
    a = mw.asset("cl", land, block, s, palette=_pal(), style="flat")
    n = sum(1 for p in a.parts if (p.name or "").startswith("tufts_"))
    assert n == 22, n


def test_frozen_stream_ferns_in_clusters_are_short_only_by_room(tmp_path: Path) -> None:
    p = _variant(tmp_path, STREAM, "stream_clusters", [
        ("count=20, spacing=0.2,", "count=20, spacing=0.2, clusters=(5, 1.4),"),
    ])
    rep, _ = run_build(p, out_dir=tmp_path / "o", render="none", timeout=300)
    by = {e["name"]: e for e in rep["scatter"]["scatters"]}
    # Every cluster centre stands where a fern may: none is lost to the slab's sides or bottom.
    assert by["ferns"]["copies"] >= 12, by["ferns"]
    assert "scatter_empty" not in _codes(rep)


def test_avoid_tests_inside_each_part_on_its_own() -> None:
    slab = _slab(2.0)
    boulder = mw.box(0.6, 0.5, 0.6, color="#8a8a80", name="boulder").place("bottom", at=mw.Point(0, 0.0, 0))
    # Two keep-out boxes overlapping the boulder: one odd count of crossings would let copies in.
    strip = mw.box(0.3, 0.8, 2.0, color="#8a8a80", name="strip").place("bottom", at=mw.Point(0.1, -0.1, 0))
    tuft = mw.cylinder(0.01, 0.05, sides=6, color="#3f8f34", name="tuft")
    s = mw.scatter(tuft, over=slab, facing="up", density=400, spacing=0.005, avoid=[boulder, strip], name="t", seed=5)
    a = mw.asset("av", slab, boulder, s, palette=_pal(), style="flat")
    inside = []
    for p in a.parts:
        if (p.name or "").startswith("t_"):
            lo, hi = p.bounds
            cx, cz = (lo.x + hi.x) / 2, (lo.z + hi.z) / 2
            if abs(cx) < 0.3 and abs(cz) < 0.3:
                inside.append(p.name)
    assert not inside


def test_avoid_clears_a_tall_copy_by_its_width_not_half_its_height() -> None:
    ground = _slab(12.0)
    strip = mw.box(0.4, 2.0, 12.0, color="#8a8a80", name="strip").place("bottom", at=mw.Point(0, -0.5, 0))
    tree = mw.cylinder(0.15, 8.0, sides=8, color="#3f8f34", name="tree")
    s = mw.scatter(tree, over=ground, facing="up", count=40, spacing=0.1, avoid=strip, name="trees", seed=1)
    a = mw.asset("tall", ground, s, palette=_pal(), style="flat")
    xs = [abs((p.bounds[0].x + p.bounds[1].x) / 2) for p in a.parts if (p.name or "").startswith("trees_")]
    # Half the tree's height is 4 m: copies now stand within a metre of the strip.
    assert min(xs) < 1.0, min(xs)
    assert min(xs) > 0.2 + 0.15 - 1e-6


def test_ground_under_the_cliff_is_not_scattered_on(tmp_path: Path) -> None:
    p = _variant(tmp_path, STREAM, "stream_no_cliff_avoid", [
        ("solid = [bridge, *boulders, *trees, log, land.part(\"cliff\")]", "solid = [bridge, *boulders, *trees, log]"),
    ])
    rep, _ = run_build(p, out_dir=tmp_path / "o", render="sheet", timeout=300)
    hidden = [w for w in rep["warnings"] if w["code"] == "hidden_parts"]
    assert not hidden, hidden
    by = {e["name"]: e for e in rep["scatter"]["scatters"]}
    assert by["tufts"]["rejected"].get("covered", 0) > 0


def test_default_sink_seats_every_tuft(tmp_path: Path) -> None:
    p = _variant(tmp_path, STREAM, "stream_default_sink", [("tilt=8.0, sink=0.1,", "tilt=8.0,")])
    rep, _ = run_build(p, out_dir=tmp_path / "o", render="none", timeout=300)
    assert "floating_parts" not in _codes(rep) and "scatter_floating" not in _codes(rep), rep["warnings"]


# --- 1.9 weights --------------------------------------------------------------------------------------


def test_placed_counts_follow_the_weights() -> None:
    ground = _slab(3.0)
    kinds = [mw.box(s, s * 0.6, s, color="#8a8a80", name=f"stone_{i}") for i, s in enumerate((0.05, 0.1, 0.2))]
    w = [1.0, 2.0, 2.5]
    s = mw.scatter(kinds, over=ground, facing="up", count=110, spacing=0.02, weights=w, name="stones", seed=7)
    a = mw.asset("w", ground, s, palette=_pal(), style="flat")
    counts = [sum(1 for p in a.parts if (p.name or "").startswith(f"stones_stone_{i}_")) for i in range(3)]
    total = sum(counts)
    assert total == 110
    for c, wi in zip(counts, w):
        want = total * wi / sum(w)
        assert abs(c - want) <= max(1.0, 0.1 * want), (counts, w)


# --- 1.10 nodes per copy, 1.11 triangles -------------------------------------------------------------


def test_scattered_groups_of_alike_parts_export_one_node_per_look(tmp_path: Path) -> None:
    p = tmp_path / "tufts.py"
    p.write_text(
        "import meshwright as mw\n\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    slab = mw.box(2.0, 0.1, 2.0, color='#6b5a45', name='slab').place('bottom', at=mw.ORIGIN)\n"
        "    blades = [mw.box(0.01, 0.12, 0.003, color='#3f8f34', name=f'blade_{i}').place('bottom', at=mw.ORIGIN)\n"
        "              .turn(15, about='left', around=mw.ORIGIN).turn(60 * i, about='up', around=mw.ORIGIN) for i in range(6)]\n"
        "    tuft = mw.group('tuft', *blades)\n"
        "    s = mw.scatter(tuft, over=slab, facing='up', count=40, spacing=0.02, name='tufts', seed=1)\n"
        "    return mw.asset('tufts', slab, s, palette=mw.palette({'a': '#6b5a45', 'b': '#3f8f34'}), style='flat')\n"
    )
    rep, _ = run_build(p, out_dir=tmp_path / "o", render="none", timeout=120)
    doc = _glb_json(tmp_path / "o" / "tufts.glb")
    mesh_nodes = [n for n in doc["nodes"] if "mesh" in n]
    # One mesh node per copy and one for the slab (six blades each before).
    assert len(mesh_nodes) == 40 + 1, len(mesh_nodes)
    assert rep["scatter"]["scatters"][0]["meshes"] <= 4
    # 1.11: the report says what the budget counts.
    assert rep["budget_triangles"] == rep["triangles"] - (rep["scatter"]["copy_triangles"] - rep["scatter"]["unique_triangles"])
    assert rep["budget_triangles"] < rep["triangles"]


# --- 2b.10 a full surface says so ---------------------------------------------------------------------


def test_a_full_surface_says_it_is_full(tmp_path: Path) -> None:
    p = tmp_path / "full.py"
    p.write_text(
        "import meshwright as mw\n\n"
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    patch = mw.box(0.3, 0.05, 0.3, color='#6b5a45', name='patch').place('bottom', at=mw.ORIGIN)\n"
        "    stone = mw.box(0.06, 0.03, 0.06, color='#8a8a80', name='stone')\n"
        "    s = mw.scatter(stone, over=patch, facing='up', count=160, name='stones', seed=1)\n"
        "    return mw.asset('full', patch, s, palette=mw.palette({'a': '#6b5a45', 'b': '#8a8a80'}), style='flat')\n"
    )
    rep, _ = run_build(p, out_dir=tmp_path / "o", render="none", timeout=120)
    w = next(w for w in rep["warnings"] if w["code"] == "scatter_empty")
    assert "the surface is full" in w["message"], w["message"]
