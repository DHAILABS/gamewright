"""Slice 23c (brief sections 2 and 2b): terrain findings from the web session's mountain stream
(frozen copy) and its film's valley and mountain, and the three frozen carousel assets in every
style."""

from __future__ import annotations

import json
import struct
import time
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build

REPO_ROOT = Path(__file__).resolve().parent.parent
FROZEN = REPO_ROOT / "tests" / "assets" / "web_frozen"
STREAM = FROZEN / "mountain_stream.py"
STYLES = [None, "flat", "painted", "realistic", "toon"]

# What each frozen asset may still report, and why :
# - the fruit cart heaps its fruit with negative spacing, so its copies pass through each other and
#   `scatter_overlap` says so (merged scatters are checked since 23c); `pile=True` builds it clean;
# - in toon, the cart's flat boxes read flat and its basket fill is hidden, and one fern of the
#   stream shows a 4-pixel outline gap: looks of those scripts, reported, not blocking.
ALLOWED = {
    ("mushroom_house", None): set(),
    ("mountain_stream", None): set(),
    ("mountain_stream", "toon"): {"outline_gap"},
    ("fruit_cart", None): {"scatter_overlap"},
    ("fruit_cart", "toon"): {"scatter_overlap", "toon_banding", "hidden_parts"},
}


def _write(tmp_path: Path, name: str, body: str) -> Path:
    p = tmp_path / f"{name}.py"
    p.write_text("import meshwright as mw\n\n\n" + body, encoding="utf-8")
    return p


def _stream_variant(tmp_path: Path, name: str, swaps: list[tuple[str, str]]) -> Path:
    text = STREAM.read_text(encoding="utf-8")
    for a, b in swaps:
        assert text.count(a) == 1, a
        text = text.replace(a, b)
    p = tmp_path / f"{name}.py"
    p.write_text(text, encoding="utf-8")
    return p


# The mountain stream without its work-arounds: the cliff runs past the tile at both ends with the
# default taper, one path crosses the stream (under the bridge), and base= stands the tile on y = 0.
PLAIN = [
    ("face = mw.cliff([(-HALF, -0.9),", "face = mw.cliff([(-HALF - 1.0, -0.8), (-HALF, -0.9),"),
    ("(-0.4, -HALF)],\n                    height=2.4, depth=1.3, taper=False,",
     "(-0.4, -HALF), (-0.35, -HALF - 1.0)],\n                    height=2.4, depth=1.3,"),
    ("path=[stream, mw.carve(path_a, width=0.95, depth=0.07), mw.carve(path_b, width=0.95, depth=0.07)],",
     "path=[stream, mw.carve(path_a + path_b, width=0.95, depth=0.07)], base=0.05,"),
    ('    land = land.move(up=-land.at("bottom").y)\n', ""),
]


@pytest.mark.parametrize("asset", ["mushroom_house", "mountain_stream", "fruit_cart"])
@pytest.mark.parametrize("style", STYLES)
def test_frozen_assets_build_clean_in_every_style(tmp_path: Path, asset: str, style: str | None) -> None:
    report, _ = run_build(FROZEN / f"{asset}.py", out_dir=tmp_path, render="none", style=style, timeout=600)
    assert report["ok"] is True, report.get("errors")
    allowed = ALLOWED.get((asset, style), ALLOWED[(asset, None)])
    extra = [w for w in report["warnings"] if w["code"] not in allowed]
    assert extra == [], extra


def test_the_stream_without_work_arounds_builds_clean(tmp_path: Path) -> None:
    script = _stream_variant(tmp_path, "plain", PLAIN)
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=600)
    assert report["ok"] is True and report["warnings"] == [], report["warnings"] or report["errors"]


def test_a_cliff_past_the_tile_is_flush_with_its_walls() -> None:
    face = mw.cliff([(-5.5, -0.8), (-4.0, -1.0), (-1.0, -2.5), (-0.4, -5.5)], height=2.4, depth=1.3, seed=0)
    land = mw.terrain(8.0, 8.0, kind="hills", height=0.5, rise=2.0, seed=0, cliffs=[face])
    lo, hi = land.part("cliff").bounds
    glo, ghi = land.part("ground").bounds
    # Within the slab, and up to it within a millimetre on the two walls it crosses.
    assert lo.x >= glo.x - 1e-9 and lo.z >= glo.z - 1e-9 and hi.x <= ghi.x + 1e-9 and hi.z <= ghi.z + 1e-9
    assert lo.x - glo.x < 0.001 and lo.z - glo.z < 0.001, (lo, glo)


def test_the_ground_behind_a_cliff_reaches_its_top_across_the_tile() -> None:
    face = mw.cliff([(-4.0, 0.0), (4.0, 0.0)], height=2.0, seed=1, taper=False)
    full = mw.terrain(8.0, 8.0, kind="flat", height=0.0, seed=0, cliffs=[face], base=False)
    short = mw.terrain(8.0, 8.0, kind="flat", height=0.0, seed=0, base=False,
                       cliffs=[mw.cliff([(-4.0, 0.0), (4.0, 0.0)], height=2.0, seed=1, taper=False, fill=0.5)])
    ground_full, ground_short = full.part("ground"), short.part("ground")
    # Far behind the cliff, in a back corner.
    assert ground_full.height_at(-3.9, -3.9) > 1.5
    assert ground_short.height_at(-3.9, -3.9) < ground_full.height_at(-3.9, -3.9) - 0.25


def test_a_path_across_a_stream_leaves_the_bed_open_and_a_ford_paves_it() -> None:
    stream = mw.carve([(-4.0, 0.0), (4.0, 0.0)], width=1.4, depth=0.3, kind="stream")

    def bed(*carves: object) -> float:
        g = mw.terrain(8.0, 8.0, kind="flat", height=0.0, seed=0, path=[stream, *carves], base=False)
        return g.height_at(0.0, 0.0)

    alone = bed()
    crossed = bed(mw.carve([(0.0, 4.0), (0.0, -4.0)], width=0.9, depth=0.06))
    ford = bed(mw.carve([(0.0, 4.0), (0.0, -4.0)], width=0.9, depth=0.06, kind="ford"))
    assert abs(crossed - alone) < 0.001, (crossed, alone)
    assert ford > alone + 0.05, (ford, alone)


def test_a_stream_with_heights_lies_at_them() -> None:
    # A bed given as (x, y, z) points: the middle of the bed is at those heights (it was 0.6 of the
    # depth below them; the film saw 0.47 m). A stream only ever cuts, so the ground stands above it.
    g = mw.terrain(20.0, 8.0, kind="flat", height=0.0, seed=2, base=False,
                   path=[mw.carve([(-10.0, -0.1, 0.0), (10.0, -0.4, 0.0)], width=1.6, depth=0.4, kind="stream")])
    for x in (-6.0, -2.0, 2.0, 6.0):
        want = -0.1 + (x + 10.0) / 20.0 * -0.3
        assert abs(g.height_at(x, 0.0) - want) < 0.01, (x, g.height_at(x, 0.0), want)


def test_heights_shape_the_ground() -> None:
    ramp = mw.terrain(10.0, 10.0, heights=lambda x, z: 0.2 * x + 2.0, base=False)
    for x, z in ((-4.0, 1.0), (0.0, -3.0), (3.3, 2.2)):
        assert abs(ramp.height_at(x, z) - (0.2 * x + 2.0)) < 1e-6
    grid = mw.terrain(10.0, 10.0, heights=[[0.0, 0.0], [4.0, 4.0]], base=False)
    # Rows run from the back edge (z = -5) to the front (z = +5).
    assert abs(grid.height_at(0.0, -5.0) - 0.0) < 1e-6 and abs(grid.height_at(1.0, 0.0) - 2.0) < 1e-6
    with pytest.raises(ValueError, match="every row must have"):
        mw.terrain(10.0, 10.0, heights=[[0.0, 1.0], [2.0]])
    with pytest.raises(TypeError, match="heights"):
        mw.terrain(10.0, 10.0, heights=lambda x, z: "high")


def test_flatten_blend_is_the_authors() -> None:
    def lifted_at(blend: float | None, r: float) -> float:
        kw = {} if blend is None else {"blend": blend}
        g = mw.terrain(10.0, 10.0, kind="flat", height=0.0, flatten=[(0.0, 0.0, 0.5, 1.0)], base=False, **kw)
        return g.height_at(r, 0.0)

    assert lifted_at(None, 1.5) < 1e-6  # 0.6 m by default
    assert lifted_at(2.0, 1.5) > 0.05
    with pytest.raises(ValueError, match="blend"):
        mw.terrain(10.0, 10.0, blend=0.0)


def test_height_at_is_quick_on_a_large_ground() -> None:
    ground = mw.terrain(70.0, 130.0, kind="hills", height=3.0, seed=1)
    best = float("inf")
    for _ in range(3):
        t = time.perf_counter()
        for i in range(300):
            ground.height_at(-30.0 + i * 0.2, -60.0 + i * 0.4)
        best = min(best, time.perf_counter() - t)
    # It was about 25 ms a call (300 calls, 8 s) on a 55,000-triangle ground.
    assert best < 1.5, best


def test_place_foot_stands_a_leaning_trunk_on_its_foot() -> None:
    trunk = mw.rod((0.0, 0.0, 0.0), (1.0, 3.0, 0.0), 0.1, sides=8, color="#6b4a2b", name="trunk")
    at = mw.Point(2.0, 0.5, -1.0)
    by_box = trunk.place("bottom", at=at)
    by_foot = trunk.place("foot", at=at)
    foot = by_foot.at("foot")
    assert abs(foot.x - at.x) < 1e-6 and abs(foot.y - at.y) < 1e-6 and abs(foot.z - at.z) < 1e-6
    # The box's bottom middle is half the lean away from the foot.
    assert abs(by_box.at("foot").x - at.x) > 0.4
    group = mw.group("tree", [trunk]).place("foot", at=at)
    assert abs(group.at("foot").x - at.x) < 1e-6


def test_report_gives_bytes_by_mesh_and_texture(tmp_path: Path) -> None:
    script = _write(tmp_path, "crate", (
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    wood = mw.material('weathered_wood', seed=seed)\n"
        "    big = mw.box(1.0, 0.6, 0.6, material=wood, bevel=0.02, name='crate')\n"
        "    lid = mw.box(0.3, 0.05, 0.3, material=wood, name='lid').place('bottom', at=big.at('top'))\n"
        "    return mw.asset('crate', big, lid, style='realistic')\n"
    ))
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=300)
    b = report["bytes"]
    glb = Path(report["files"]["glb"]).read_bytes()
    assert b["total"] == len(glb)
    names = [m["mesh"] for m in b["meshes"]]
    assert any("crate" in n for n in names) and all(m["bytes"] > 0 and m["vertices"] > 0 for m in b["meshes"])
    assert b["textures"] and all(t["bytes"] > 0 for t in b["textures"])
    assert b["meshes_total"] + b["textures_total"] < b["total"]
    # The largest mesh comes first.
    assert b["meshes"] == sorted(b["meshes"], key=lambda m: -m["bytes"])


def test_faceted_curve_says_why_the_sides_are_kept(tmp_path: Path) -> None:
    script = _write(tmp_path, "cones", (
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    cone = mw.lathe([(0.4, 0.0), (0.0, 1.0)], sides=8, color='#557733', name='cone').smooth(80)\n"
        "    return mw.asset('cones', cone, style='flat')\n"
    ))
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=300)
    w = [w for w in report["warnings"] if w["code"] == "faceted_curve"]
    assert w and "The sides asked for are kept" in w[0]["message"] and 'mw.allow("faceted_curve"' in w[0]["message"]


def test_glb_bytes_reads_shared_meshes_once(tmp_path: Path) -> None:
    from meshwright._glb_bytes import glb_bytes

    script = _write(tmp_path, "posts", (
        "def build(seed: int = 0) -> mw.Asset:\n"
        "    post = mw.box(0.1, 1.0, 0.1, color='#776655', name='post')\n"
        "    posts = post.repeat(6, toward='left', spacing=0.5)\n"
        "    return mw.asset('posts', posts, style='flat')\n"
    ))
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none", timeout=300)
    raw = Path(report["files"]["glb"]).read_bytes()
    n = struct.unpack("<I", raw[12:16])[0]
    doc = json.loads(raw[20 : 20 + n].decode("utf-8"))
    b = glb_bytes(raw)
    assert len(b["meshes"]) == len(doc["meshes"]) < len(doc["nodes"])
