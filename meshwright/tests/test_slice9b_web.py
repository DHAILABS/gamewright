"""Slice 9b, the web session's four findings of 5 December (20:50 and 21:10).

1. Floating pieces inside a merged part (`floating_pieces`, a defect).
2. `mw.merge`'s refusal of mixed bones names each part once and shortens long lists.
3. `part.bone` and `mw.merge_by_bone`.
4. `--render` takes a comma-separated list ("film walk, film attack").
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright._runner import normalize_render_mode, render_groups, run_build
from meshwright.mcp_server import build as mcp_build

REPO_ROOT = Path(__file__).resolve().parent.parent


# --- 1. floating pieces inside a merged part ------------------------------------------------

_ARCH = """
import meshwright as mw

def build(seed=0):
    left = mw.box(0.4, 1.0, 0.4, color="#777766", name="left").place("bottom", at=(-0.6, 0, 0))
    right = mw.box(0.4, 1.0, 0.4, color="#777766", name="right").place("bottom", at=(0.6, 0, 0))
    arch = mw.box(1.6, 0.25, 0.4, color="#777766", name="arch").place("bottom", at=(0, {arch_y}, 0))
    ruin = mw.merge("ruin", left, right, arch)
    {allow}
    return mw.asset("ruin_merge", ruin)
"""


def _arch_script(tmp_path: Path, arch_y: float, allow: str = "") -> Path:
    p = tmp_path / f"arch_{str(arch_y).replace('.', '_')}_{bool(allow)}.py"
    p.write_text(_ARCH.format(arch_y=arch_y, allow=allow), encoding="utf-8")
    return p


def test_floating_piece_inside_merged_part_is_a_defect(tmp_path: Path) -> None:
    rep, _ = run_build(_arch_script(tmp_path, 1.12), out_dir=tmp_path / "o_float", render="none")
    assert rep["ok"] is True
    assert rep["clean"] is False
    hits = [w for w in rep["warnings"] if w["code"] == "floating_pieces"]
    assert len(hits) == 1, rep["warnings"]
    w = hits[0]
    assert w["class"] == "defect"
    assert w["part"] == "ruin"
    assert w["distance_m"] == pytest.approx(0.12, abs=1e-4)
    assert w["point_m"][1] == pytest.approx(1.245, abs=1e-3)
    # floating_parts compares whole parts and still says nothing: the part rests on the ground.
    assert not any(x["code"] == "floating_parts" for x in rep["warnings"])


def test_resting_merged_pieces_and_hairline_joints_are_not_reported(tmp_path: Path) -> None:
    rep, _ = run_build(_arch_script(tmp_path, 1.0), out_dir=tmp_path / "o_rest", render="none")
    assert rep["ok"] is True and rep["clean"] is True, rep["warnings"]
    # A 4 mm joint (under 10 mm and 5% of the piece's smallest size) is a joint, not a float.
    rep2, _ = run_build(_arch_script(tmp_path, 1.004), out_dir=tmp_path / "o_joint", render="none")
    assert not any(w["code"] == "floating_pieces" for w in rep2["warnings"]), rep2["warnings"]
    # 30 mm is a float.
    rep3, _ = run_build(_arch_script(tmp_path, 1.03), out_dir=tmp_path / "o_30mm", render="none")
    assert any(w["code"] == "floating_pieces" for w in rep3["warnings"]), rep3["warnings"]


def test_floating_pieces_can_be_allowed_with_a_reason(tmp_path: Path) -> None:
    script = _arch_script(
        tmp_path, 1.12, allow='mw.allow("floating", ruin, reason="the lintel is a hovering rune")'
    )
    rep, _ = run_build(script, out_dir=tmp_path / "o_allow", render="none")
    assert rep["ok"] is True
    assert not any(w["code"] == "floating_pieces" for w in rep["warnings"])
    assert rep["allowances"][0]["used"] is True


def test_stone_ruin_from_the_web_session_has_no_floating_pieces(tmp_path: Path) -> None:
    """The ruin's wall blocks are cut 12-14 mm short to leave joints; that is not floating."""
    # A frozen copy (tests/assets/web_frozen/README.md): the web session's own script changes as it works.
    script = REPO_ROOT / "tests" / "assets" / "web_frozen" / "stone_ruin.py"
    if not script.is_file():
        pytest.skip("web/ stone ruin not in this checkout")
    rep, _ = run_build(script, out_dir=tmp_path / "o_ruin", render="none")
    assert rep["ok"] is True
    assert not any(w["code"] == "floating_pieces" for w in rep["warnings"]), rep["warnings"]


def test_expect_gap_and_expect_within_fail_with_measured_values(tmp_path: Path) -> None:
    """Completes the brief's 'each expectation passing and failing' for gap and within."""
    script = tmp_path / "gap_within.py"
    script.write_text(
        """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    frame = mw.box(0.1, 1.0, 0.1, color="#777777", name="frame").place("bottom", at=(-0.5, 0, 0))
    door = mw.box(0.8, 1.0, 0.04, color="#555555", name="door").place("bottom", at=(0.0, 0, 0))
    glass = mw.box(0.3, 0.4, 0.3, color="#99bbcc", name="glass").place("bottom", at=(1.0, 0, 0))
    oil = mw.box(0.2, 0.45, 0.2, color="#ccaa33", name="oil").place("bottom", at=(1.0, 0, 0))
    mw.expect_gap(door, frame, axis="x", min_gap=0.001, max_gap=0.004)   # they overlap: fails
    mw.expect_gap(door, frame, axis="x", min_gap=0.0, max_gap=0.5)        # wide range: passes
    mw.expect_within(oil, glass)                                         # 5 cm above: fails
    mw.expect_within(oil, glass, margin=-0.06)                           # loose margin: passes
    return mw.asset("gap_within", frame, door, glass, oil)
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "o_gw", render="none")
    assert rep["ok"] is False
    exps = rep["expectations"]
    assert [e["kind"] for e in exps] == ["gap", "gap", "within", "within"], exps
    assert [e["passed"] for e in exps] == [False, True, False, True], exps
    assert all(isinstance(e["measured_m"], float) for e in exps)
    # within reports the smallest margin, negative when outside: oil pokes 5 cm out of the glass.
    assert exps[2]["measured_m"] == pytest.approx(-0.05, abs=0.002), exps[2]
    assert sum(1 for e in rep["errors"] if e["code"] == "expectation_failed") == 2


_DOOR = """
import meshwright as mw
def build(seed: int = 0) -> mw.Asset:
    sides = [
        mw.box(0.05, 0.6, 0.05, color="#444444", name="post_l").place("bottom", at=(-0.225, 0, 0)),
        mw.box(0.05, 0.6, 0.05, color="#444444", name="post_r").place("bottom", at=(0.225, 0, 0)),
        mw.box(0.5, 0.05, 0.05, color="#444444", name="lintel").place("bottom", at=(0, 0.6, 0)),
    ]
    # 3 mm clear of both posts, the lintel and the ground: it touches nothing.
    door = mw.box(0.394, 0.594, 0.03, color="#665544", name="door").place("bottom", at=(0, 0.003, 0))
    {hinge}
    return mw.asset("door_gap", *sides, door)
"""


def test_hinged_door_with_a_fitting_gap_is_held_by_its_hinge(tmp_path: Path) -> None:
    """Found rebuilding Neon's stove_9b: a flush-fitted, hinged door touched nothing and was
    reported floating. A joint whose pivot sits on another part holds the jointed part."""
    loose = tmp_path / "loose.py"
    loose.write_text(_DOOR.format(hinge=""), encoding="utf-8")
    rep, _ = run_build(loose, out_dir=tmp_path / "o_loose", render="none")
    assert any(w["code"] == "floating_parts" for w in rep["warnings"]), rep["warnings"]

    hinged = tmp_path / "hinged.py"
    hinged.write_text(
        _DOOR.format(hinge='door = door.hinge(at=door.at("back_left"), about="up", max=90.0)'),
        encoding="utf-8",
    )
    rep2, _ = run_build(hinged, out_dir=tmp_path / "o_hinged", render="none")
    assert rep2["ok"] is True
    assert not any(w["code"] == "floating_parts" for w in rep2["warnings"]), rep2["warnings"]

    far = tmp_path / "far_hinge.py"
    far.write_text(
        _DOOR.format(hinge='door = door.hinge(at=door.at("center"), about="up", max=90.0)'),
        encoding="utf-8",
    )
    rep3, _ = run_build(far, out_dir=tmp_path / "o_far", render="none")
    # A pivot in the middle of the door is nowhere near the frame: still floating.
    assert any(w["code"] == "floating_parts" for w in rep3["warnings"]), rep3["warnings"]


# --- Round 4: floating_pieces after the merge of slices 20, 25 and 12c ---------------------


def _floating_pieces(tmp_path: Path, body: str, tag: str, style: str = "flat") -> list[dict]:
    script = tmp_path / f"{tag}.py"
    script.write_text(
        "import meshwright as mw\n"
        "def build(seed=0):\n"
        + "".join(f"    {line}\n" for line in body.strip().splitlines())
        + f'    return mw.asset("{tag}", *parts, style="{style}")\n',
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / f"o_{tag}", render="none")
    assert rep["ok"] is True, rep["errors"]
    return [w for w in rep["warnings"] if w["code"] == "floating_pieces"]


_LEAF_COVERS = """
left = mw.box(0.4, 1.0, 0.4, color="#777766", name="left").place("bottom", at=(-0.6, 0, 0)).cover("#5f7a3a", facing="front", amount=0.5, soft=0.6, seed=1).stain("#4a3b2a", from_ground=0.3)
right = mw.box(0.4, 1.0, 0.4, color="#777766", name="right").place("bottom", at=(0.6, 0, 0)).cover("#aab09a", facing="left", amount=0.4, soft=0.8, seed=2)
arch = mw.box(1.6, 0.25, 0.4, color="#777766", name="arch").place("bottom", at=(0, ARCH_Y, 0)).cover("#ffffff", facing="up", amount=0.7, kind="snow", soft=0.5, seed=3)
ruin = mw.merge("ruin", left, right, arch).cover("#5f7a3a", facing="up", amount=0.6, soft=0.5, seed=4)
parts = [ruin]
"""


@pytest.mark.parametrize("style", ["flat", "realistic"])
def test_floating_pieces_on_merged_parts_with_leaf_covers_and_stains(tmp_path: Path, style: str) -> None:
    hits = _floating_pieces(tmp_path, _LEAF_COVERS.replace("ARCH_Y", "1.12"), f"leaf_up_{style}", style)
    assert len(hits) == 1 and hits[0]["part"] == "ruin", hits
    assert hits[0]["distance_m"] == pytest.approx(0.12, abs=2e-3)
    assert not _floating_pieces(tmp_path, _LEAF_COVERS.replace("ARCH_Y", "1.0"), f"leaf_rest_{style}", style)


def test_leaf_covers_of_a_merged_part_share_one_doubling_budget(tmp_path: Path) -> None:
    """Slice 12c applies each merged leaf's covers to its own triangles; slice 9b's promise (at
    most doubling per part for any number of covers) must hold across all of them."""
    script = tmp_path / "leaf_budget.py"
    script.write_text(
        """
import meshwright as mw
def build(seed=0):
    blocks = []
    for i in range(6):
        b = mw.box(0.5, 0.3, 0.3, color="#777766").subdivide(0.1).place("bottom", at=(0.5 * i, 0, 0))
        for k, facing in enumerate(["front", "up", "left", "back"]):
            b = b.cover("#5f7a3a", facing=facing, amount=0.5, soft=0.6, seed=10 * i + k)
        blocks.append(b)
    wall = mw.merge("wall", blocks).cover("#aab09a", facing="front", amount=0.3, soft=0.6, seed=99)
    return mw.asset("leaf_budget", wall, style="flat")
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "o_lb", render="none")
    assert rep["ok"] is True, rep["errors"]
    base = mw.asset(
        "base",
        mw.merge("wall", [mw.box(0.5, 0.3, 0.3, color="#777766").subdivide(0.1).place("bottom", at=(0.5 * i, 0, 0)) for i in range(6)]),
    ).triangles
    assert base < rep["triangles"] <= 2 * base, (base, rep["triangles"])


def test_floating_pieces_on_blob_and_cage_parts(tmp_path: Path) -> None:
    # Two blob shapes that do not meet make one part with two pieces.
    apart = """
body = mw.blob(mw.sphere(0.2).place("bottom", at=mw.ORIGIN), mw.sphere(0.1).place("bottom", at=(0, 0.6, 0)), name="body")
parts = [body]
"""
    hits = _floating_pieces(tmp_path, apart, "blob_apart")
    assert len(hits) == 1 and hits[0]["part"] == "body", hits
    joined = """
body = mw.blob(mw.sphere(0.2).place("bottom", at=mw.ORIGIN), mw.sphere(0.1).place("bottom", at=(0, 0.33, 0)), blend=0.05, name="body")
parts = [body]
"""
    assert not _floating_pieces(tmp_path, joined, "blob_joined")

    cages = """
low = mw.cage(0.4, 0.4, 0.4, divisions=2, name="low").place("bottom", at=mw.ORIGIN)
high = mw.cage(0.3, 0.2, 0.3, divisions=2, name="high").place("bottom", at=(0, 0.6, 0))
parts = [mw.merge("stack", low, high)]
"""
    hits = _floating_pieces(tmp_path, cages, "cage_apart")
    assert len(hits) == 1 and hits[0]["part"] == "stack", hits
    assert not _floating_pieces(tmp_path, cages.replace("(0, 0.6, 0)", "(0, 0.4, 0)"), "cage_rest")


_TWO_CUBES_OBJ = """
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 1
v 1 0 1
v 1 1 1
v 0 1 1
v 0 OFFSET 0
v 1 OFFSET 0
v 1 TOP 0
v 0 TOP 0
v 0 OFFSET 1
v 1 OFFSET 1
v 1 TOP 1
v 0 TOP 1
f 1 4 3 2
f 5 6 7 8
f 1 2 6 5
f 4 8 7 3
f 1 5 8 4
f 2 3 7 6
f 9 12 11 10
f 13 14 15 16
f 9 10 14 13
f 12 16 15 11
f 9 13 16 12
f 10 11 15 14
"""


def test_floating_pieces_on_imported_mesh_parts(tmp_path: Path) -> None:
    """An imported model is an ordinary part; a floating piece inside it is reported."""
    for tag, offset in (("cubes_apart", 1.5), ("cubes_stacked", 1.0)):
        obj = tmp_path / f"{tag}.obj"
        obj.write_text(_TWO_CUBES_OBJ.replace("OFFSET", str(offset)).replace("TOP", str(offset + 1.0)), encoding="utf-8")
        proc = subprocess.run(
            [sys.executable, "-m", "meshwright.cli", "model", "import", str(obj), "--name", tag,
             "--scale", "0.2", "--to", str(tmp_path / "models")],
            capture_output=True, text=True, check=False,
        )
        assert proc.returncode == 0, proc.stdout + proc.stderr
    hits = _floating_pieces(
        tmp_path,
        'parts = [mw.mesh("cubes_apart", name="statue").place("bottom", at=mw.ORIGIN)]',
        "imported_apart",
    )
    assert len(hits) == 1 and hits[0]["part"] == "statue", hits
    assert hits[0]["distance_m"] == pytest.approx(0.1, abs=2e-3)
    assert not _floating_pieces(
        tmp_path,
        'parts = [mw.mesh("cubes_stacked", name="statue").place("bottom", at=mw.ORIGIN)]',
        "imported_stacked",
    )


def test_hinged_imported_door_is_held_by_its_hinge(tmp_path: Path) -> None:
    """The joint-pivot rule and slice 25's mesh parts agree: an imported part hung on a hinge
    beside its frame, with a fitting gap, is held."""
    obj = tmp_path / "slab.obj"
    obj.write_text(_TWO_CUBES_OBJ.split("v 0 OFFSET 0")[0] + "\n".join(_TWO_CUBES_OBJ.strip().splitlines()[16:22]) + "\n", encoding="utf-8")
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright.cli", "model", "import", str(obj), "--name", "slab",
         "--to", str(tmp_path / "models")],
        capture_output=True, text=True, check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    body = """
post = mw.box(0.05, 0.6, 0.05, color="#444444", name="post").place("bottom", at=(0.3, 0, 0))
# 3 mm clear of the post (whose right face is at x = 0.275) and above the ground: touches nothing.
door = mw.mesh("slab", name="door", size=0.5).place("left", at=(0.272, 0.3, 0.0))
HINGE
parts = [post, door]
"""
    script_loose = body.replace("HINGE", "")
    script_hinged = body.replace("HINGE", 'door = door.hinge(at=door.at("left"), about="up", max=90.0)')
    for tag, text, expect in (("door_loose", script_loose, True), ("door_hinged", script_hinged, False)):
        script = tmp_path / f"{tag}.py"
        script.write_text(
            "import meshwright as mw\ndef build(seed=0):\n"
            + "".join(f"    {line}\n" for line in text.strip().splitlines())
            + f'    return mw.asset("{tag}", *parts)\n',
            encoding="utf-8",
        )
        rep, _ = run_build(script, out_dir=tmp_path / f"o_{tag}", render="none")
        assert rep["ok"] is True, rep["errors"]
        floating = any(w["code"] == "floating_parts" for w in rep["warnings"])
        assert floating is expect, (tag, rep["warnings"])


# --- 2. merge's refusal of mixed bones ------------------------------------------------------


def _rig() -> tuple[mw.Bone, mw.Bone]:
    b0 = mw.bone("base", (0.0, 0.0, 0.0), (0.0, 0.6, 0.0))
    b1 = mw.bone("head", b0.tail, (0.0, 1.0, 0.0), parent=b0)
    return b0, b1


def test_merge_mixed_bones_error_names_each_part_once_and_shortens(tmp_path: Path) -> None:
    b0, b1 = _rig()
    on_base = [
        mw.box(0.05, 0.05, 0.05, color="#888888", name=f"rivet_{i:03d}").move(right=0.06 * i).on(b0)
        for i in range(150)
    ]
    on_head = mw.box(0.1, 0.1, 0.1, color="#888888", name="visor").on(b1)
    with pytest.raises(ValueError) as exc:
        mw.merge("armour", on_base, on_head)
    msg = str(exc.value)
    assert msg.count("rivet_000") == 1
    assert msg.count("visor") == 1
    assert "rivet_149" not in msg  # shortened
    assert "and 142 more" in msg
    assert 'bone "base"' in msg and 'bone "head"' in msg
    assert len(msg) < 600, len(msg)
    assert "merge_by_bone" in msg

    loose = mw.box(0.1, 0.1, 0.1, color="#888888", name="loose")
    with pytest.raises(ValueError) as exc2:
        mw.merge("armour", on_base, loose)
    msg2 = str(exc2.value)
    assert msg2.count("rivet_000") == 1 and msg2.count('"loose"') == 1
    assert len(msg2) < 600, len(msg2)


# --- 3. part.bone and merge_by_bone ---------------------------------------------------------


def test_part_bone_reads_the_binding() -> None:
    b0, b1 = _rig()
    free = mw.box(0.1, 0.1, 0.1, color="#888888", name="free")
    assert free.bone is None
    assert free.on(b1).bone == "head"
    assert free.on(b0).on(b1).bone == "head"
    with pytest.raises(AttributeError):
        free.bone = "head"  # type: ignore[misc]
    # A part merged on one bone keeps it.
    assert mw.merge("m", free.on(b0), free.move(up=0.1).on(b0)).bone == "base"
    skinned = mw.loft(
        [mw.section((0, 0, 0), 0.3, 0.3), mw.section((0, 0.6, 0), 0.3, 0.3)],
        sides=6,
        color="#667788",
        name="tube",
    ).skin(b0, b1)
    assert skinned.bone is None


def test_merge_by_bone_returns_one_part_per_bone(tmp_path: Path) -> None:
    b0, b1 = _rig()
    a = mw.box(0.36, 0.6, 0.36, color="#445566", name="a").place("bottom", at=mw.ORIGIN).on(b0)
    b = mw.box(0.2, 0.1, 0.2, color="#ccaa44", name="b").place("bottom", at=a.at("top")).on(b0)
    c = mw.box(0.3, 0.2, 0.3, color="#667788", name="c").place("bottom", at=b1.head).on(b1)
    d = mw.box(0.1, 0.1, 0.1, color="#667788", name="d").place("bottom", at=c.at("top")).on(b1)
    merged = mw.merge_by_bone([a, c, b, d])
    assert [p.bone for p in merged] == ["base", "head"]
    assert [p.name for p in merged] == ["base_mesh", "head_mesh"]
    named = mw.merge_by_bone(a, c, b, d, mw.box(0.1, 0.1, 0.1, color="#888888"), name="body")
    assert [p.name for p in named] == ["body_base", "body_head", "body"]
    assert [p.bone for p in named] == ["base", "head", None]
    with pytest.raises(ValueError):
        mw.merge_by_bone([])

    script = tmp_path / "by_bone.py"
    script.write_text(
        """
import meshwright as mw
def build(seed=0):
    b0 = mw.bone("base", (0.0, 0.0, 0.0), (0.0, 0.6, 0.0))
    b1 = mw.bone("head", b0.tail, (0.0, 1.0, 0.0), parent=b0)
    rig = mw.skeleton("rig", b0, b1, root=b0)
    a = mw.box(0.36, 0.6, 0.36, color="#445566", name="a").place("bottom", at=mw.ORIGIN).on(b0)
    c = mw.box(0.3, 0.4, 0.3, color="#667788", name="c").place("bottom", at=b1.head).on(b1)
    return mw.asset("by_bone", rig, *mw.merge_by_bone(a, c))
""",
        encoding="utf-8",
    )
    rep, _ = run_build(script, out_dir=tmp_path / "o_bb", render="none")
    assert rep["ok"] is True, rep["errors"]
    names = sorted(p["name"] for p in rep["parts"])
    assert names == ["base_mesh", "head_mesh"]


# --- 4. --render as a comma-separated list --------------------------------------------------

_CLIPS = """
import meshwright as mw
def build(seed=0):
    b0 = mw.bone("root", (0, 0.5, 0), (0, 1.0, 0))
    rig = mw.skeleton("rig", b0)
    p0 = mw.box(0.4, 1.0, 0.4, color="#7a5230", name="p0").place("bottom", at=mw.ORIGIN).on(b0)
    walk = mw.clip("walk", 1.0, {0.0: mw.pose(), 0.5: mw.pose(root=("left", 10.0)), 1.0: mw.pose()}, loop=True)
    attack = mw.clip("attack", 1.0, {0.0: mw.pose(), 0.5: mw.pose(root=("front", 20.0)), 1.0: mw.pose()}, loop=True)
    return mw.asset("clips_test", rig, p0, clips=[walk, attack])
"""


def test_normalize_render_list() -> None:
    assert normalize_render_mode("film walk, film attack") == "film walk, film attack"
    assert normalize_render_mode("Sheet,  focus: p0 , front_left, sheet") == "sheet, focus: p0, front left"
    assert render_groups("film walk, sheet, film attack, front") == ["film walk, film attack", "sheet", "front"]
    with pytest.raises(ValueError):
        normalize_render_mode("film walk,,film attack")
    with pytest.raises(ValueError):
        normalize_render_mode("film walk, none")
    with pytest.raises(ValueError):
        normalize_render_mode("film walk, bogus")


def test_render_film_list_draws_each_film(tmp_path: Path) -> None:
    script = tmp_path / "clips.py"
    script.write_text(_CLIPS, encoding="utf-8")
    rep, _ = run_build(script, out_dir=tmp_path / "o_films", render="film walk, film attack")
    assert rep["ok"] is True, rep["errors"]
    films = rep["files"]["films"]
    assert sorted(films) == ["attack", "walk"]
    for path in films.values():
        assert Path(path).is_file()
    assert "sheet" not in rep["files"] and "png" not in rep["files"]

    # The single-film form is unchanged.
    rep1, _ = run_build(script, out_dir=tmp_path / "o_film", render="film walk")
    assert sorted(rep1["files"]["films"]) == ["walk"]

    # An unknown clip in the list is refused, naming it.
    rep_bad, _ = run_build(script, out_dir=tmp_path / "o_bad", render="film walk, film jump")
    assert rep_bad["ok"] is False
    assert "jump" in rep_bad["errors"][0]["message"]


def test_render_mixed_list_writes_each_picture(tmp_path: Path) -> None:
    script = tmp_path / "clips.py"
    script.write_text(_CLIPS, encoding="utf-8")
    out = tmp_path / "o_mixed"
    rep, _ = run_build(script, out_dir=out, render="focus: p0, film walk, front")
    assert rep["ok"] is True, rep["errors"]
    files = rep["files"]
    assert files["png"].endswith("clips_test.png")
    renders = files["renders"]
    assert renders["focus: p0"] == files["png"]
    assert renders["front"].endswith("clips_test_front.png")
    assert Path(renders["front"]).is_file()
    assert sorted(files["films"]) == ["walk"]
    assert any(k.startswith("pass ") for k in rep["timings_ms"]["render_tiles"])

    # The worker itself takes the raw list (the hosted service calls it directly).
    out2 = tmp_path / "o_worker"
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(script), "--out", str(out2),
         "--render", "film walk, film attack"],
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    wrep = json.loads((out2 / "report.json").read_text())
    assert sorted(wrep["files"]["films"]) == ["attack", "walk"]


def test_mcp_build_returns_an_image_per_listed_render(tmp_path: Path) -> None:
    script = tmp_path / "clips.py"
    script.write_text(_CLIPS, encoding="utf-8")
    contents = mcp_build(str(script), out_dir=str(tmp_path / "o_mcp"), render="film walk, film attack")
    images = [c for c in contents if getattr(c, "type", "") == "image"]
    assert len(images) == 2
