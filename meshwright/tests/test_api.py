"""Unit tests for the meshwright Python API, primitives, palettes, and error messages."""

from __future__ import annotations

import json
import math
from pathlib import Path

import pytest

import meshwright as mw


def test_point_operations_and_immutability() -> None:
    assert mw.ORIGIN == mw.Point(0, 0, 0)
    p = mw.Point(1, 2.5, -3)
    assert (p.x, p.y, p.z) == (1.0, 2.5, -3.0)
    assert len(p) == 3
    assert p[0] == 1.0 and p[1] == 2.5 and p[2] == -3.0 and p[-1] == -3.0
    x, y, z = p
    assert (x, y, z) == (1.0, 2.5, -3.0)
    assert "Point(" in repr(p)

    moved = p.move(up=1, down=0.5, left=2, right=0.5, front=3, back=1)
    assert p == mw.Point(1, 2.5, -3)  # immutable
    assert moved == mw.Point(2.5, 3.0, -1.0)

    assert p + mw.Point(1, 1, 1) == mw.Point(2, 3.5, -2)
    assert p + (1, 1, 1) == mw.Point(2, 3.5, -2)
    assert (1, 1, 1) + p == mw.Point(2, 3.5, -2)
    assert p - (1, 0.5, -3) == mw.Point(0, 2.0, 0)
    assert (2, 3.5, 0) - p == mw.Point(1, 1.0, 3)
    assert p * 2 == mw.Point(2, 5.0, -6)
    assert 2 * p == mw.Point(2, 5.0, -6)
    assert p / 2 == mw.Point(0.5, 1.25, -1.5)
    assert -p == mw.Point(-1, -2.5, 3)
    assert +p == p
    assert hash(mw.Point(1, 2, 3)) == hash(mw.Point(1.0, 2.0, 3.0))


def test_part_and_group_transforms_are_immutable() -> None:
    b = mw.box(0.4, 0.6, 0.2, color="#a50", name="crate")
    assert b.name == "crate"
    assert b.size == pytest.approx((0.4, 0.6, 0.2))
    bmin, bmax = b.bounds
    assert bmin == mw.Point(-0.2, -0.3, -0.1)
    assert bmax == mw.Point(0.2, 0.3, 0.1)

    grounded = b.place("bottom", at=(0, 0, 0))
    assert b.at("bottom") == mw.Point(0, -0.3, 0)
    assert grounded.at("bottom") == mw.ORIGIN
    assert grounded.at("centre") == grounded.at("center")
    assert grounded.at("bottom_front_left") == grounded.at("front_left_bottom")

    renamed = grounded.named("crate_grounded")
    assert grounded.name == "crate"
    assert renamed.name == "crate_grounded"

    turned = grounded.turn(90, about="up")
    assert turned.size == pytest.approx((0.2, 0.6, 0.4))

    top = mw.box(0.2, 0.2, 0.2, color="#336699").place("bottom", at=grounded.at("top"))
    g = mw.group("stack", [grounded, (top,)])
    assert g.name == "stack"
    assert g.size == pytest.approx((0.4, 0.8, 0.2))
    g_moved = g.move(up=1.0)
    assert g.at("bottom").y == pytest.approx(0.0)
    assert g_moved.at("bottom").y == pytest.approx(1.0)


def test_box_taper() -> None:
    # Uniform taper < 1 keeps bottom footprint as bounds
    plinth = mw.box(1.0, 0.5, 0.8, color="#777777", taper=0.5, name="plinth")
    assert plinth.at("center") == mw.ORIGIN
    assert plinth.size == pytest.approx((1.0, 0.5, 0.8))

    # Asymmetric taper > 1 expands bounds along the wider top
    flare = mw.box(1.0, 0.5, 0.8, color="#777777", taper=(1.5, 0.5), name="flare")
    assert flare.at("center") == mw.ORIGIN
    assert flare.size == pytest.approx((1.5, 0.5, 0.8))
    assert mw.asset("taper_test", flare).triangles == 12

    with pytest.raises(ValueError, match="taper"):
        mw.box(1, 1, 1, color="#ffffff", taper=0)
    with pytest.raises(ValueError, match="taper"):
        mw.box(1, 1, 1, color="#ffffff", taper=(0.5, -1.0))
    with pytest.raises(ValueError, match="taper"):
        mw.box(1, 1, 1, color="#ffffff", taper=(0.5,))  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="taper"):
        mw.box(1, 1, 1, color="#ffffff", taper=True)  # type: ignore[arg-type]


def test_lathe_cylinder_and_band() -> None:
    # Centring rule for odd sides and shifted heights
    tri_vase = mw.lathe(
        [(0.3, 1.0), (0.5, 1.5), (0.0, 2.0)],
        sides=5,
        color=["#aa5522", "#884411"],
        cap_color="#663311",
        name="vase",
    )
    assert tri_vase.at("center").x == pytest.approx(0.0, abs=1e-12)
    assert tri_vase.at("center").y == pytest.approx(0.0, abs=1e-12)
    assert tri_vase.at("center").z == pytest.approx(0.0, abs=1e-12)
    # 1 quad segment (2*5) + 1 cone tip segment (5) + bottom cap (5-2) = 18 triangles
    assert mw.asset("vase_a", tri_vase).triangles == 18

    # Cylinder shorthand + apothem rule: 8-sided width & depth are exact 2 * radius
    drum = mw.cylinder(0.25, 0.9, sides=8, color="#7a5a3a", name="drum").place(
        "bottom", at=mw.ORIGIN
    )
    assert drum.size == pytest.approx((0.5, 0.9, 0.5))
    assert mw.asset("drum_a", drum).triangles == 2 * 8 + 2 * (8 - 2)  # 28
    drum_ring = drum.band(0.2, 0.3, thickness=0.025, color="#333333", name="drum_ring")
    assert drum_ring.size == pytest.approx((0.55, 0.1, 0.55))

    # Band follows a bulging, moved, turned lathe
    vessel = (
        mw.lathe(
            [(0.2, 0.0), (0.35, 0.4), (0.2, 0.8)],
            sides=10,
            color="#885533",
            name="vessel",
        )
        .place("bottom", at=(0.5, 0.0, -0.3))
        .turn(25, about="left")
    )
    ring = vessel.band(0.3, 0.5, thickness=0.02, color="#333333", name="ring")
    assert ring.name == "ring"
    # 2 segments (0.3->0.4, 0.4->0.5) * 2 * 10 + 2*(10-2) = 56
    assert mw.asset("vessel_a", vessel, ring).triangles == (2 * 10 * 2 + 16) + 56

    # Band refused on a box and on a rod with TypeError
    crate = mw.box(1, 1, 1, color="#555555")
    with pytest.raises(TypeError, match=r"lathe.*cylinder"):
        crate.band(0.1, 0.2, thickness=0.01, color="#222222")

    rail = mw.rod((0, 0, 0), (1, 0, 0), 0.05, color="#555555")
    with pytest.raises(TypeError, match=r"lathe.*cylinder"):
        rail.band(0.1, 0.2, thickness=0.01, color="#222222")

    # Band rejects invalid lower/upper
    with pytest.raises(ValueError, match="upper"):
        drum.band(0.5, 0.3, thickness=0.01, color="#222222")
    with pytest.raises(ValueError, match="upper"):
        drum.band(0.1, 1.5, thickness=0.01, color="#222222")


def test_rod_in_place_and_square_stick() -> None:
    stick = mw.rod((0.2, 0.0, 0.0), (0.2, 1.0, 0.0), 0.05, sides=4, color="#664422", name="post")
    assert stick.at("center").x == pytest.approx(0.2)
    assert stick.at("center").y == pytest.approx(0.5)
    assert stick.at("center").z == pytest.approx(0.0)
    assert stick.size == pytest.approx((0.1, 1.0, 0.1))
    assert stick.bounds[0].y == pytest.approx(0.0)
    assert stick.bounds[1].y == pytest.approx(1.0)
    assert mw.asset("stick_a", stick).triangles == 12

    with pytest.raises(ValueError, match="distinct"):
        mw.rod((0, 0, 0), (0, 0, 0), 0.05, color="#664422")


def test_palette_from_dict_and_json_files(tmp_path: Path) -> None:
    pal = mw.palette({"oak": "#7a5a3a", "iron": "#2e2e30"})
    assert pal["oak"] == pal.oak
    assert pal.oak.name == "oak"
    assert pal.oak.hex == "#7a5a3a"
    assert str(pal.oak) == "#7a5a3a"
    assert "oak" in pal and len(pal) == 2
    assert list(pal) == ["oak", "iron"]

    with pytest.raises(KeyError) as exc_info:
        _ = pal["iro"]
    assert "did you mean 'iron'?" in exc_info.value.args[0]
    assert "'oak'" in exc_info.value.args[0] and "'iron'" in exc_info.value.args[0]
    with pytest.raises(AttributeError, match=r"did you mean 'oak'\?"):
        _ = pal.oaks

    # Flat JSON file
    flat_file = tmp_path / "flat.json"
    flat_file.write_text(json.dumps({"brick": "#a44", "mortar": "#cccccc"}), encoding="utf-8")
    p_flat = mw.palette(flat_file)
    assert p_flat.brick.hex == "#aa4444"
    assert p_flat.name is None

    # Named JSON file with "colors" object
    named_file = tmp_path / "named.json"
    named_file.write_text(
        json.dumps({"name": "courtyard", "colors": {"stone": "#808488", "brass": "#b59438"}}),
        encoding="utf-8",
    )
    p_named = mw.palette(str(named_file))
    assert p_named.name == "courtyard"
    assert p_named["brass"].name == "brass"
    assert p_named.brass.hex == "#b59438"


def test_move_unknown_keyword_lists_directions_and_suggests_nearest() -> None:
    pt = mw.Point(0, 0, 0)
    part = mw.box(1, 1, 1, color="#ffffff")
    grp = mw.group("g", part)
    sock = mw.socket("s", mw.ORIGIN)

    for obj in (pt, part, grp, sock):
        with pytest.raises(TypeError, match=r"'up', 'down', 'left', 'right', 'front', 'back'.*did you mean 'up'\?"):
            obj.move(top=1.0)  # type: ignore[call-arg]
        with pytest.raises(TypeError, match=r"did you mean 'front'\?"):
            obj.move(forward=0.5)  # type: ignore[call-arg]


def test_extrude_convex_concave_either_winding_and_self_intersection() -> None:
    # Convex triangle (3 pts -> 2*(3-2) + 2*3 = 8 tris)
    tri = mw.extrude([(0, 0), (1, 0), (0.5, 1)], 0.2, color="#8899aa", name="gable")
    assert tri.at("center") == mw.ORIGIN
    assert tri.size == pytest.approx((1.0, 1.0, 0.2))
    assert mw.asset("tri_a", tri).triangles == 8

    # Concave L-shape in both CCW and CW windings (6 pts -> 2*4 + 12 = 20 tris)
    l_pts = [(0, 0), (0.6, 0), (0.6, 0.2), (0.2, 0.2), (0.2, 0.8), (0, 0.8)]
    l_ccw = mw.extrude(l_pts, 0.1, color="#8899aa", name="l_ccw")
    l_cw = mw.extrude(list(reversed(l_pts)), 0.1, color="#8899aa", name="l_cw")
    assert l_ccw.size == pytest.approx((0.6, 0.8, 0.1))
    assert l_cw.size == pytest.approx((0.6, 0.8, 0.1))
    assert mw.asset("l_a", l_ccw).triangles == 20
    assert mw.asset("l_b", l_cw).triangles == 20

    # Self-intersecting bowtie names the crossing edges
    bowtie = [(0, 0), (1, 1), (1, 0), (0, 1)]
    with pytest.raises(ValueError, match=r"edge 0.*edge 2"):
        mw.extrude(bowtie, 0.1, color="#8899aa")

    with pytest.raises(ValueError, match="at least 3"):
        mw.extrude([(0, 0), (1, 0)], 0.1, color="#8899aa")


def test_joints_and_sockets_api_immutability_and_uniqueness() -> None:
    panel = mw.box(0.4, 0.5, 0.02, color="#7a5a3a", name="flap").place("bottom", at=mw.ORIGIN)
    hinged = panel.hinge(at=panel.at("top_front"), about="right", max=90)
    assert hinged.name == "flap"

    # At most one joint per shape
    with pytest.raises(ValueError, match="already has a joint"):
        hinged.slider("front", max=0.2)
    with pytest.raises(ValueError, match="already has a joint"):
        hinged.hinge(at=mw.ORIGIN, about="up", max=45)

    # Bad min/max range
    with pytest.raises(ValueError, match="max"):
        panel.hinge(at=mw.ORIGIN, about="up", max=-90)
    with pytest.raises(ValueError, match=r"did you mean 'up'\?"):
        panel.hinge(at=mw.ORIGIN, about="top", max=90)
    with pytest.raises(ValueError, match=r"did you mean 'front'\?"):
        panel.slider("forward", max=0.3)

    # Socket transforms & zero size
    s = mw.socket("lantern", (0, 1, 0), facing="front")
    assert s.name == "lantern"
    assert s.size == (0.0, 0.0, 0.0)
    assert s.at() == mw.Point(0, 1, 0)
    s2 = s.move(up=0.5).turn(90, about="up", around=mw.ORIGIN)
    assert s.at() == mw.Point(0, 1, 0)  # original immutable
    assert s2.at().y == pytest.approx(1.5)

    # Socket shares unique namespace with parts and groups
    with pytest.raises(ValueError, match="flap"):
        mw.asset("dup_sock", panel, mw.socket("flap", mw.ORIGIN))


def test_asset_auto_names_and_duplicate_rejection() -> None:
    a = mw.box(0.5, 0.5, 0.5, color="#123456")
    b = mw.box(0.5, 0.5, 0.5, color="#123456").place("bottom", at=a.at("top"))
    c = mw.cylinder(0.2, 0.3, color="#123456").place("bottom", at=b.at("top"))

    built = mw.asset("pillar", a, [b, c], budget=100)
    assert built.name == "pillar"
    assert built.budget == 100
    assert built.triangles == 12 + 12 + 76  # slice 39c, round 2: a 0.2 m cylinder takes 20 sides (was 8)
    assert [p.name for p in built.parts] == ["box_1", "box_2", "cylinder_1"]

    dup1 = mw.box(0.5, 0.5, 0.5, color="#123456", name="beam")
    dup2 = mw.box(0.5, 0.5, 0.5, color="#123456", name="beam")
    with pytest.raises(ValueError, match="beam"):
        mw.asset("bad_dup", dup1, dup2)


def test_api_errors_are_clear_and_helpful() -> None:
    with pytest.raises(ValueError, match=r"width.*0"):
        mw.box(0, 1, 1, color="#ffffff")
    with pytest.raises(ValueError, match=r"height.*-2"):
        mw.box(1, -2, 1, color="#ffffff")
    with pytest.raises(ValueError, match=r"depth"):
        mw.box(1, 1, math.nan, color="#ffffff")

    with pytest.raises(TypeError, match="width"):
        mw.box(True, 1, 1, color="#ffffff")  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="color"):
        mw.box(1, 1, 1, color=123)  # type: ignore[arg-type]
    with pytest.raises(ValueError, match=r"color.*red"):
        mw.box(1, 1, 1, color="red")

    b = mw.box(1, 1, 1, color="#abcdef")

    with pytest.raises(ValueError, match=r"did you mean 'bottom_front_left'\?"):
        b.at("botom_front_left")
    with pytest.raises(ValueError, match=r"top/bottom.*left/right.*front/back"):
        b.at("up_left")
    with pytest.raises(ValueError, match=r"duplicate"):
        b.place("top_bottom", at=mw.ORIGIN)
    with pytest.raises(TypeError, match="anchor"):
        b.at(42)  # type: ignore[arg-type]

    with pytest.raises(ValueError, match=r"did you mean 'up'\?"):
        b.turn(90, about="top")
    with pytest.raises(ValueError, match=r"'up', 'down', 'left', 'right', 'front', 'back'"):
        b.turn(90, about="fornt")

    with pytest.raises(ValueError, match="at"):
        b.place("bottom", at=(0, 0))  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="at"):
        b.place("bottom", at=[0, 0, 0])  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="budget"):
        mw.asset("x", b, budget=True)  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="budget"):
        mw.asset("x", b, budget=0)
    with pytest.raises(TypeError, match="parts"):
        mw.group("g", "not_a_part")  # type: ignore[arg-type]
    with pytest.raises(ZeroDivisionError):
        _ = mw.ORIGIN / 0
