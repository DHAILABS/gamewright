"""Slice 39c stage 3: engine faults from the alpha test (round 1)."""

from __future__ import annotations

import itertools
import json
import re
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import run_build
from meshwright.mcp_server import format_mcp_build_reply


def _build(tmp_path: Path, name: str, body: str, **kw):
    script = tmp_path / f"{name}.py"
    script.write_text(body, encoding="utf-8")
    kw.setdefault("render", "none")
    kw.setdefault("timeout", 120)
    rep, text = run_build(script, seed=0, out_dir=tmp_path / f"out_{name}", **kw)
    assert rep.get("ok"), rep.get("errors")
    return rep, text


# --- nested library assets: allowances and palettes -------------------------------------------

ALLOW_NESTED = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    yard = mw.box(1.6, 0.1, 1.6, color="#887766", name="yard").place("bottom", at=mw.ORIGIN)
    cap = mw.box(0.3, 0.05, 0.3, color="#aa3322", name="cap").place("bottom", at=yard.at("top"))
    mw.allow("hidden_parts", "cap", reason="the cap sits under the barrel")
    barrel = mw.library().asset("barrel").build(seed).group("rain_barrel").place("bottom", at=cap.at("top"))
    return mw.asset("yard", yard, cap, barrel)
"""


def test_an_outer_allowance_keeps_its_name_beside_a_nested_library_asset(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "allow_nested", ALLOW_NESTED)
    allows = [a for a in rep["allowances"] if a["check"] == "hidden_parts"]
    assert [a["parts"] for a in allows] == [["cap"]], rep["allowances"]


PALETTE_NESTED = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"iron": "#5a5a60", "plank": "#8a6a4a"})
    yard = mw.box(1.6, 0.1, 1.6, color=pal.plank, name="yard").place("bottom", at=mw.ORIGIN)
    trim = mw.box(0.2, 0.05, 0.2, color="#123456", name="trim").place("bottom", at=yard.at("top")).move(left=0.6)
    barrel = mw.library().asset("barrel").build(seed).group("rain_barrel").place("bottom", at=yard.at("top"))
    return mw.asset("yard", yard, trim, barrel, palette=pal)
"""


def test_a_nested_library_asset_keeps_its_own_colours_off_the_outer_palette_check(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "palette_nested", PALETTE_NESTED)
    off = [w for w in rep["warnings"] if w["code"] == "off_palette"]
    assert len(off) == 1, rep["warnings"]
    parts = [e["part"] for e in off[0]["off_palette"]]
    assert parts == ["trim"], parts
    assert "rain_barrel" not in off[0]["message"]
    assert off[0]["message"].startswith("Found 1 off-palette colour(s): trim")


# --- outline_gap quotes the part's own width -------------------------------------------------

GAP_OWN = """
import meshwright as mw


def build(seed=0):
    parts = [mw.box(0.3, 0.3 + 0.3 * i, 0.3, color="#cc6644", name=f"b{i}").place("bottom", at=(0.4 * i - 0.8, 0, 0)).outline(0.003)
             for i in range(5)]
    parts.append(mw.cylinder(0.05, 2.0, sides=10, color="#4466cc", name="pole").place("bottom", at=(1.2, 0, 0)).outline(0.003))
    return mw.asset("gap", *parts, style="toon", toon=mw.toon(outline=0.045))
"""


def test_outline_gap_quotes_the_parts_own_outline_width(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "gap_own", GAP_OWN, render="sheet")
    gaps = [w["message"] for w in rep["warnings"] if w["code"] == "outline_gap"]
    assert gaps, rep["warnings"]
    for g in gaps:
        assert re.search(r"\(now 0\.003 m; this part's own part\.outline\(width\)", g), g
        assert "0.045" not in g


# --- floating_parts and the MCP reply stay short ---------------------------------------------

CUBES = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    cubes = []
    for i in range(300):
        x, z = (i % 20) * 0.3, (i // 20) * 0.3
        cubes.append(mw.box(0.1, 0.1, 0.1, color="#aa5533", name=f"cube_{i}").move(left=x, front=z, up=0.5))
    return mw.asset("cubes", *cubes)
"""


def test_three_hundred_loose_parts_make_a_short_reply(tmp_path: Path) -> None:
    rep, text = _build(tmp_path, "cubes", CUBES)
    fl = [w for w in rep["warnings"] if w["code"] == "floating_parts"]
    assert len(fl) == 1
    assert len(fl[0]["clusters"]) == 300, "the warning's clusters still list every cluster"
    assert "and 296 more clusters" in fl[0]["message"]
    assert len(fl[0]["message"]) < 600
    reply = format_mcp_build_reply(rep, text)
    assert len(reply) < 8000, len(reply)
    assert json.loads(reply)["full_report"]


SCATTER = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pebble = mw.box(0.05, 0.04, 0.05, color="#8a8a80", name="pebble")
    stone = mw.cylinder(0.03, 0.05, color="#6a6a60", name="stone")
    return mw.asset("pebbles", mw.scatter([pebble, stone], region=4.0, at=mw.ORIGIN, count=300, name="field", seed=seed))
"""


def test_a_three_hundred_copy_scatter_makes_a_short_reply(tmp_path: Path) -> None:
    rep, text = _build(tmp_path, "scatter", SCATTER)
    assert len(rep["parts"]) >= 270, len(rep["parts"])
    reply = format_mcp_build_reply(rep, text)
    assert len(reply) < 8000, len(reply)


ROW = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    parts = [mw.box(0.1, 0.1, 0.1, color="#aa5533", name=f"p{i}").place("bottom", at=mw.ORIGIN).move(left=0.1 * i)
             for i in range(12)]
    lone = mw.box(0.1, 0.1, 0.1, color="#aa5533", name="lone").place("bottom", at=mw.ORIGIN).move(front=1.0)
    return mw.asset("row", *parts, lone)
"""


def test_a_large_cluster_names_its_first_parts(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "row", ROW)
    fl = [w for w in rep["warnings"] if w["code"] == "floating_parts"]
    assert fl and "... 4 more" in fl[0]["message"], fl


# --- painted terrain stays closed --------------------------------------------------------------

OWN_LAYERS = dict(
    grass=("up", mw.material("soil", tint="#4a7a30")),
    moss=("high", mw.material("soil", tint="#2a4a20")),
    rock=("steep", mw.material("granite")),
)
BUILTIN_LAYERS = dict(grass="up", moss="high", rock="steep")

# Cases that opened the ground before slice 39c (59, 4, 3 and 6 open edges), and a spread of others.
TERRAIN_CASES = [
    (0, "hills", 8.0, 2.5, 0.0),
    (0, "rocky", 8.0, 1.5, 0.5),
    (3, "hills", 12.0, 1.5, 0.5),
] + list(itertools.product((1, 2), ("hills", "rocky"), (10.0,), (0.8, 2.5), (0.0,)))


@pytest.mark.parametrize("own", [True, False], ids=["own", "builtin"])
@pytest.mark.parametrize("case", TERRAIN_CASES, ids=lambda c: "-".join(map(str, c)))
def test_painted_terrain_can_be_trimmed(case, own: bool) -> None:
    seed, kind, size, height, erosion = case
    layers = OWN_LAYERS if own else BUILTIN_LAYERS
    g = mw.terrain(size, size, kind=kind, height=height, seed=seed, erosion=erosion,
                   paint=mw.splat(**layers, angle=36, noise=0.5))
    patch = g.intersect(mw.cylinder(size * 0.45, height * 3 + 1, sides=48).place("bottom", at=mw.ORIGIN))
    assert patch.face_count > 0


# --- collision="auto" ------------------------------------------------------------------------

HOUSE = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    stalk = mw.cylinder(1.2, 2.6, sides=24, color="#e8dcc0", name="stalk").place("bottom", at=mw.ORIGIN)
    cap = mw.lathe([(0.0, 0.0), (3.88, 0.0), (3.6, 0.8), (2.6, 1.9), (0.0, 2.6)], sides=32,
                   color="#c03028", name="cap").place("bottom", at=stalk.at("top")).move(down=0.2)
    door = mw.box(0.7, 1.4, 0.08, color="#6a4020", name="door").place("bottom", at=mw.ORIGIN).move(front=1.2)
    bay = mw.box(0.9, 0.8, 0.9, color="#e8dcc0", name="attic_bay").place("bottom", at=cap.at("top")).move(down=1.4, front=2.2)
    roof = mw.box(1.0, 0.1, 1.0, color="#c03028", name="attic_bay_roof").place("bottom", at=bay.at("top"))
    return mw.asset("mushroom_house", stalk, cap, door, bay, roof, collision="auto")
"""


def _shapes(rep):
    return rep["collision"]["shapes"]


def test_auto_collision_leaves_the_yard_under_a_cap_open(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "house", HOUSE)
    for s in _shapes(rep):
        assert not ({"stalk", "cap"} <= set(s["parts"])), s
    # Nothing wraps the space under the cap: every shape that reaches the ground is narrow.
    stalk = [s for s in _shapes(rep) if "stalk" in s["parts"]]
    assert stalk and all("cap" not in s["parts"] for s in stalk)


BARREL = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    return mw.asset("barrel_auto", mw.library().asset("barrel").build(seed), collision="auto")
"""


def test_auto_collision_gives_hoops_no_shapes_of_their_own(tmp_path: Path) -> None:
    rep, _ = _build(tmp_path, "barrel", BARREL)
    covered = {p for s in _shapes(rep) for p in s["parts"]}
    assert "barrel_body" in covered
    assert not [p for p in covered if "hoop" in p], _shapes(rep)


def test_collide_still_gives_trim_a_shape(tmp_path: Path) -> None:
    body = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    drum = mw.cylinder(0.3, 0.8, color="#8a6a4a", name="drum").place("bottom", at=mw.ORIGIN)
    hoop = drum.band(0.38, 0.42, thickness=0.012, color="#303338", name="hoop").collide("box")
    return mw.asset("drum", drum, hoop, collision="auto")
"""
    rep, _ = _build(tmp_path, "drum", body)
    names = [s["parts"] for s in _shapes(rep)]
    assert ["hoop"] in names, names


def test_the_market_stall_keeps_its_sixteen_shapes(tmp_path: Path) -> None:
    root = Path(__file__).resolve().parents[1]
    rep, _ = run_build(root / "examples" / "market_stall.py", seed=0, out_dir=tmp_path / "stall", render="none", timeout=120)
    assert len(_shapes(rep)) == 16


# --- grounding: a small sink is within the rule ------------------------------------------------

WHEEL = """
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    tyre = mw.cylinder(0.3, 0.07, sides=24, color="#303338", name="tyre").turn(90, about="front")
    return mw.asset("wheel", tyre.place("bottom", at=mw.ORIGIN).move(down=0.025))
"""


def test_a_wheel_sunk_25_mm_is_grounded(tmp_path: Path) -> None:
    """The rule (reported in NOTES): not_grounded looks at the asset's lowest point; sunk_too_deep
    fires when a part sinks more than a third of its own height. 25 mm on a 0.6 m tyre is 4%."""
    rep, _ = _build(tmp_path, "wheel", WHEEL)
    assert rep["bounds_m"]["min"][1] == pytest.approx(-0.025, abs=1e-4)
    codes = {w["code"] for w in rep["warnings"]}
    assert not codes & {"not_grounded", "sunk_too_deep"}, rep["warnings"]
