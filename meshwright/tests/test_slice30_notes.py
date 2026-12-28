"""Slice 30: notes on a model. Locate points clicked on a built glb (part, groups, joint, bone,
script line, material, side, rest point, anchor, stale), draw numbered marks on the pictures, and
confirm the glb facts the web viewer relies on for every example."""

from __future__ import annotations

import json
import struct
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _notes
from meshwright._runner import run_build

REPO = Path(__file__).resolve().parent.parent
STRONGBOX = REPO / "examples" / "strongbox.py"
DUEL = REPO / "examples" / "skeleton_duel.py"
BENCH = REPO / "tests" / "assets" / "notes" / "notes_bench.py"
WHEELS = REPO / "tests" / "assets" / "notes" / "notes_wheels.py"
LIBRARY = REPO / "library"


def _dist(a, b) -> float:
    return sum((x - y) ** 2 for x, y in zip(a, b)) ** 0.5


def _line(script: Path, ref: str) -> str:
    """The text of the script line a `script` entry's last link names."""
    last = ref.split(" -> ")[-1]
    path, line = last.rsplit(":", 1)
    base = script.parent if not path.startswith("library") else REPO
    return (base / path).read_text(encoding="utf-8").splitlines()[int(line) - 1]


@pytest.fixture(scope="module")
def strongbox():
    return _notes.run_script(STRONGBOX)


@pytest.fixture(scope="module")
def duel():
    return _notes.run_script(DUEL)


@pytest.fixture(scope="module")
def bench():
    return _notes.run_script(BENCH, library=LIBRARY)


# --- locate: every field ---


def test_locate_on_the_strongbox_names_part_group_joint_material_side_and_script(strongbox) -> None:
    pts = [
        {"id": "n1", "point": [0, 0.41, 0], "normal": [0, 1, 0], "text": "lid top"},
        {"id": "n2", "point": [0.0, 0.15, 0.2]},
        {"id": "n3", "point": [0.3, 0.2, 0.0]},
    ]
    lid, front, side = _notes.locate_asset(strongbox, pts)
    assert lid["id"] == "n1" and lid["text"] == "lid top"
    assert lid["part"] == "lid" and lid["node"] == "lid"
    assert lid["path"] == "strongbox/lid_assembly/lid" and lid["groups"] == ["lid_assembly"]
    assert lid["group"] == "lid_assembly"
    assert lid["joint"]["kind"] == "hinge" and lid["joint"]["max"] == 105.0
    assert lid["bone"] is None
    assert lid["material"] == {"name": "cast_iron", "base": "cast_iron", "coating": "blacking"}
    assert lid["color"] == "#24262a"
    assert lid["side"] == "top"
    assert lid["stale"] is False and lid["distance"] < 0.003
    assert _dist(lid["rest_point"], [0, 0.408, 0]) < 1e-6
    assert lid["anchor"]["part"] == "lid" and lid["anchor"]["triangles"] > 0
    assert lid["script"].startswith("strongbox.py:")
    assert "lid" in _line(STRONGBOX, lid["script"])
    assert front["part"] == "body" and front["side"] == "front" and front["group"] is None
    assert front["joint"] is None
    assert "body" in _line(STRONGBOX, front["script"])
    assert side["side"] == "left"  # the asset's own left is +X


def test_instanced_rivets_are_located_by_their_own_names(strongbox) -> None:
    rep = json.loads(json.dumps(mw.locate(strongbox, [{"point": [-0.2667, 0.028, 0.2042]}])))
    a = rep[0]
    assert a["part"].startswith("body_rivet_") and a["path"].startswith("strongbox/body_rivets/")
    assert a["material"]["base"] == "brass"
    assert a["script"] is None  # a built asset passed in: no script lines


def test_merged_part_names_its_source_leaf_and_where_each_was_made(strongbox) -> None:
    # A hinge leaf: a lathed knuckle and a box leaf merged into one forged piece.
    a = _notes.locate_asset(strongbox, [{"point": [-0.231, 0.27, -0.2025]}])[0]
    assert a["part"] == "hinge_leaf_0_0"
    assert a["source_part"] == "leaf"
    assert "mw.box" in _line(STRONGBOX, a["script"])
    assert "mw.merge" in _line(STRONGBOX, a["merged_at"])


def test_library_entry_and_helper_give_the_call_chain(bench) -> None:
    board, leg, rail, strut, lid, stud = _notes.locate_asset(
        bench,
        [
            {"point": [0.1, 0.47, 0.05]},
            {"point": [0.425, 0.2, 0.15]},
            {"point": [0.2, 0.12, 0.015]},
            {"point": [0.0, 0.25, 0.015]},
            {"point": [0.0, 0.59, 0.0]},
            {"point": [0.15, 0.44, 0.215]},
        ],
    )
    assert board["part"].startswith("board_")
    first, second = board["script"].split(" -> ")
    assert first.startswith("notes_bench.py:") and "lib.part" in _line(BENCH, first)
    assert second.startswith("library/planked_top/asset.py:")
    links = leg["script"].split(" -> ")
    assert len(links) == 2 and "leg(" in _line(BENCH, links[0]) and "mw.box" in _line(BENCH, links[1])
    assert rail["part"] == strut["part"] == "brace"
    assert rail["source_part"] == "rail" and strut["source_part"] == "strut"
    assert "rail" in _line(BENCH, rail["script"]) and "strut" in _line(BENCH, strut["script"])
    assert lid["part"] == "box_lid" and lid["group"] == "lid_hinge" and lid["side"] == "top"
    assert stud["part"].startswith("stud_") and stud["side"] == "front"


def test_imported_model_is_located_on_its_part() -> None:
    asset = _notes.run_script(WHEELS)
    wheels, plinth = _notes.locate_asset(asset, [{"point": [0, 0.0235, 0]}, {"point": [0.07, 0.01, 0.04]}])
    assert wheels["part"] == "wheels" and wheels["stale"] is False
    assert "mw.mesh" in _line(WHEELS, wheels["script"])
    assert plinth["part"] == "plinth" and plinth["side"] == "top"


def test_stale_notes_still_name_the_nearest_part(strongbox) -> None:
    a = _notes.locate_asset(strongbox, [{"point": [0.0, 0.15, 0.4]}])[0]
    assert a["stale"] is True and a["part"] == "keyhole_plate"  # the nearest part, in front
    assert a["distance"] > a["tolerance"]
    near = _notes.locate_asset(strongbox, [{"point": [0.0, 0.15, 0.197]}])[0]
    assert near["stale"] is False


def test_web_service_names_are_accepted() -> None:
    pts = _notes.normalize_points(
        [{"note_id": "x", "point": [0, 1, 0], "clip": "fight", "clip_time": 0.74, "engine": "2026.12.07.2", "text": "t"}]
    )
    assert pts == [{"id": "x", "point": [0.0, 1.0, 0.0], "clip": "fight", "time": 0.74, "build_engine": "2026.12.07.2", "text": "t"}]
    with pytest.raises(ValueError):
        _notes.normalize_points([{"id": 1}])


def test_unknown_clip_is_said_and_located_at_rest(strongbox) -> None:
    a = _notes.locate_asset(strongbox, [{"point": [0, 0.41, 0], "clip": "dance", "time": 0.5}])[0]
    assert "dance" in a["warning"] and a["part"] == "lid"


# --- rest points round-trip through clips ---


def test_note_made_with_the_lid_open_round_trips(strongbox) -> None:
    rest = _notes.locate_asset(strongbox, [{"point": [0.1, 0.41, 0.05]}])[0]
    for t in (0.35, 0.7, 1.0):
        clicked = _notes.pose_anchor(strongbox, rest["anchor"], "lid_assembly_open", t)
        assert _dist(clicked, rest["rest_point"]) > 0.05  # the lid really moved
        a = _notes.locate_asset(strongbox, [{"point": clicked, "clip": "lid_assembly_open", "time": t}])[0]
        assert a["part"] == "lid" and a["side"] == "top" and a["stale"] is False
        assert _dist(a["rest_point"], rest["rest_point"]) < 1e-4
        again = _notes.pose_anchor(strongbox, a["anchor"], "lid_assembly_open", t)
        assert _dist(again, clicked) < 1e-4


def test_hinge_pose_matches_the_moved_view(strongbox) -> None:
    """The joint's `_open` animation at t=1 is the moved pose the sheet draws."""
    from meshwright import _core

    moved_scene_lid = json.loads(
        _core._prepare_marks(strongbox, json.dumps([{"point": [0, 0.41, 0]}]))
    )[0]
    assert moved_scene_lid["part"] == "lid"
    rest = _notes.locate_asset(strongbox, [{"point": [0, 0.41, 0]}])[0]
    p = _notes.pose_anchor(strongbox, rest["anchor"], "lid_assembly_open", 1.0)
    # Turned 105 degrees about the hinge pin (axis -X) at (0, 0.33, -0.212): the top's centre goes
    # back and down behind the box.
    assert p[2] < -0.212 and p[1] > 0.33


def test_skinned_duel_notes_mid_clip_round_trip(duel) -> None:
    clicks = []
    rest_pts = _notes.locate_asset(
        duel,
        [{"point": [x, y, 0.3]} for x in (-0.6, -0.3, 0.3, 0.6) for y in (0.5, 1.0, 1.5)],
    )
    skinned = [r for r in rest_pts if r["node"].endswith("_rig_mesh")]
    assert {r["node"] for r in skinned} == {"tall_rig_mesh", "broad_rig_mesh"}  # both fighters
    for r in skinned:
        for t in (0.74, 2.3):
            clicks.append((r, t, _notes.pose_anchor(duel, r["anchor"], "fight", t)))
    found = _notes.locate_asset(duel, [{"point": c, "clip": "fight", "time": t} for _, t, c in clicks])
    for (r, t, c), a in zip(clicks, found):
        assert a["node"] == r["node"] and a["part"] == r["part"]  # the source part, not <rig>_mesh
        assert a["bone"] and a["bone"] == r["bone"]
        assert a["clip"] == "fight" and a["time"] == t
        assert a["distance"] < 1e-5
        assert _dist(a["rest_point"], r["rest_point"]) < 1e-4
        assert _dist(_notes.pose_anchor(duel, a["anchor"], "fight", t), c) < 1e-4
        assert a["script"] and a["script"].startswith("skeleton_duel.py:")


def test_locating_ten_points_on_the_duel_is_fast(duel) -> None:
    pts = [{"point": [x, y, 0.2], "clip": "fight", "time": 0.74} for x in (-0.5, 0.5) for y in (0.3, 0.6, 0.9, 1.2, 1.5)]
    best = 9.0
    for _ in range(3):
        t0 = time.perf_counter()
        _notes.locate_asset(duel, pts)
        best = min(best, time.perf_counter() - t0)
    assert best < 0.5, best


# --- anchors follow their part ---


def _box_asset(x: float, height: float) -> mw.Asset:
    base = mw.box(1.0, 0.1, 1.0, color="#777777", name="base")
    post = mw.box(0.1, height, 0.1, color="#aa3333", name="post").place("bottom", at=(x, 0.1, 0))
    return mw.asset("posts", base, post)


def test_anchor_follows_a_moved_part() -> None:
    a = mw.locate(_box_asset(0.0, 0.5), [{"point": [0.05, 0.3, 0.0]}])[0]
    assert a["part"] == "post" and a["side"] == "left"
    moved = _box_asset(0.3, 0.5)
    placed = _notes.prepare_marks(moved, [{"anchor": a["anchor"], "point": [0.05, 0.3, 0.0]}])[0]
    assert placed["anchored"] is True and placed["part"] == "post"
    assert _dist(placed["point"], [0.35, 0.3, 0.0]) < 1e-4
    # A taller post (a new mesh): the anchor's local point, snapped onto the part.
    taller = _box_asset(0.3, 0.8)
    placed = _notes.prepare_marks(taller, [{"anchor": a["anchor"]}])[0]
    assert placed["anchored"] is True and placed["part"] == "post"
    assert abs(placed["point"][0] - 0.35) < 1e-4
    # The part is gone: the point is used.
    gone = mw.asset("posts", mw.box(1.0, 0.1, 1.0, color="#777777", name="base"))
    placed = _notes.prepare_marks(gone, [{"anchor": a["anchor"], "point": [0.05, 0.3, 0.0]}])[0]
    assert placed["anchored"] is False and placed["part"] == "base"
    missing = _notes.prepare_marks(gone, [{"anchor": a["anchor"]}])[0]
    assert "not in this build" in missing["error"]


# --- marks in pictures ---


def _png_size(path: str) -> tuple[int, int]:
    data = Path(path).read_bytes()
    return struct.unpack(">II", data[16:24])


def test_marks_are_drawn_seen_and_hidden_and_leave_the_glb_alone(tmp_path: Path) -> None:
    marks = [
        {"id": "a", "point": [0, 0.41, 0], "text": "lid top"},
        {"id": "b", "point": [0.0, 0.15, 0.2]},
        {"id": "c", "point": [0.0, 0.0, 0.0], "normal": [0, -1, 0], "text": "underside"},
    ]
    plain, _ = run_build(STRONGBOX, out_dir=tmp_path / "plain", render="sheet, focus: lid")
    rep, _ = run_build(STRONGBOX, out_dir=tmp_path / "marked", render="sheet, focus: mark 2", marks=marks, locate=marks)
    assert rep["ok"] and plain["ok"]
    assert Path(rep["files"]["glb"]).read_bytes() == Path(plain["files"]["glb"]).read_bytes()
    assert Path(rep["files"]["sheet"]).read_bytes() != Path(plain["files"]["sheet"]).read_bytes()
    assert _png_size(rep["files"]["sheet"]) == _png_size(plain["files"]["sheet"])
    by_id = {m["id"]: m for m in rep["marks"]}
    assert by_id["a"]["part"] == "lid" and by_id["a"]["text"] == "lid top"
    assert "front left" in by_id["a"]["seen_in"] and "top" in by_id["a"]["seen_in"]
    assert "moved: front left" in by_id["a"]["hidden_in"]  # the open lid turns its top away
    assert by_id["b"]["views"]["front"] == "seen" and by_id["b"]["views"]["back right"] == "hidden"
    assert by_id["c"]["seen_in"] == []  # the underside is never seen
    assert by_id["b"]["views"]["focus: mark 2"] == "seen"
    assert by_id["a"]["views"]["view"] == "seen"
    assert Path(rep["files"]["views"]["focus: mark 2"]).is_file()
    assert [x["id"] for x in rep["located"]] == ["a", "b", "c"]
    assert "located" not in plain and "marks" not in plain


def test_focus_on_a_mark_that_was_not_given_is_an_error(tmp_path: Path) -> None:
    rep, _ = run_build(STRONGBOX, out_dir=tmp_path / "x", render="focus: mark 4", marks=[{"point": [0, 0.41, 0]}])
    assert not rep["ok"] and "no mark 4" in rep["errors"][0]["message"]
    rep, _ = run_build(STRONGBOX, out_dir=tmp_path / "y", render="focus: mark 1")
    assert not rep["ok"] and "no marks given" in rep["errors"][0]["message"]


# --- the worker's, the CLI's and MCP's additions ---


def test_worker_locate_only_builds_nothing(tmp_path: Path) -> None:
    pts = tmp_path / "pts.json"
    pts.write_text(json.dumps([{"id": 7, "point": [0, 0.41, 0]}]), encoding="utf-8")
    out = tmp_path / "out"
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(STRONGBOX), "--out", str(out),
         "--render", "none", "--locate", str(pts), "--locate-only"],
        capture_output=True, text=True, timeout=120,
    )
    assert proc.returncode == 0, proc.stderr
    rep = json.loads((out / "report.json").read_text(encoding="utf-8"))
    assert rep["ok"] and rep["located"][0]["id"] == 7 and rep["located"][0]["part"] == "lid"
    assert sorted(p.name for p in out.iterdir()) == ["report.json"]
    assert rep["timings_ms"]["locate"] < 1000


def test_cli_locate_and_build_locate(tmp_path: Path) -> None:
    pts = tmp_path / "pts.json"
    pts.write_text(json.dumps({"notes": [{"id": "n", "point": [0.0, 0.15, 0.2]}]}), encoding="utf-8")
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright.cli", "locate", str(STRONGBOX), "--points", str(pts)],
        capture_output=True, text=True, timeout=120,
    )
    assert proc.returncode == 0, proc.stderr
    assert json.loads(proc.stdout)["located"][0]["part"] == "body"
    rep, _ = run_build(STRONGBOX, out_dir=tmp_path / "b", render="none", locate=str(pts))
    assert rep["ok"] and rep["located"][0]["side"] == "front" and "glb" in rep["files"]


def test_bad_points_give_an_error_report(tmp_path: Path) -> None:
    out = tmp_path / "out"
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(STRONGBOX), "--out", str(out),
         "--render", "none", "--locate", "[{\"point\": [1, 2]}]"],
        capture_output=True, text=True, timeout=120,
    )
    rep = json.loads((out / "report.json").read_text(encoding="utf-8"))
    assert proc.returncode == 1 and rep["errors"][0]["code"] == "invalid_notes"


def test_mcp_build_takes_notes(tmp_path: Path) -> None:
    from meshwright import mcp_server

    out = mcp_server.build(str(STRONGBOX), out_dir=str(tmp_path / "m"), render="none",
                           locate=[{"id": "q", "point": [0, 0.41, 0]}])
    reply = json.loads(out[0].text)
    assert reply["located"][0]["id"] == "q" and reply["located"][0]["part"] == "lid"


# --- the glb facts the viewer relies on, on every example ---


def _glb_json(path: Path) -> dict:
    data = path.read_bytes()
    length = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20 : 20 + length])


def test_glb_facts_hold_on_every_example(tmp_path: Path) -> None:
    scripts = sorted((REPO / "examples").glob("*.py"))
    assert len(scripts) >= 40

    def run(script: Path):
        rep, _ = run_build(script, out_dir=tmp_path / script.stem, render="none", library_dir=LIBRARY)
        return script, rep

    with ThreadPoolExecutor(max_workers=4) as pool:
        results = list(pool.map(run, scripts))
    mesh_nodes = moved_mesh_nodes = moved_groups = 0
    for script, rep in results:
        assert rep["ok"], (script.name, rep.get("errors"))
        doc = _glb_json(Path(rep["files"]["glb"]))
        nodes = doc["nodes"]
        roots = doc["scenes"][doc.get("scene", 0)]["nodes"]
        assert len(roots) == 1, script.name
        root = nodes[roots[0]]
        assert not any(k in root for k in ("matrix", "translation", "rotation", "scale")), script.name
        part_names = {p["name"] for p in rep["parts"]}
        names = [n.get("name") for n in nodes if "mesh" in n]
        assert len(names) == len(set(names)), (script.name, "mesh node names repeat")
        skinned = {n["name"] for n in nodes if "mesh" in n and "skin" in n}
        assert all(s.endswith("_mesh") for s in skinned), script.name
        for n in names:
            # Every static mesh node is a part (or a toon outline hull of one).
            assert n in part_names or n in skinned or n.endswith("_outline"), (script.name, n)
        if not skinned:
            # Without a rig, every part is its own node.
            assert part_names <= set(names), (script.name, sorted(part_names - set(names))[:5])
        for n in nodes:
            moved = any(k in n for k in ("matrix", "translation", "rotation", "scale"))
            if "mesh" in n:
                mesh_nodes += 1
                moved_mesh_nodes += int(moved)
            elif n.get("children") and n is not root:
                moved_groups += int(moved)
                assert n.get("name") not in part_names or n.get("name") in skinned, (script.name, n.get("name"))
    print(f"\nglb facts: {mesh_nodes} mesh nodes, {moved_mesh_nodes} with a transform; {moved_groups} group nodes with one")
    assert moved_mesh_nodes > 0 and moved_groups > 0
