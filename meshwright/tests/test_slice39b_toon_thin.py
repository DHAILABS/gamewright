"""Slice 39b, item 3: toon_banding judges broad parts only; a thin post or branch cannot span bands."""

from __future__ import annotations

from pathlib import Path

from meshwright._runner import run_build

CHEST = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    body = mw.box(0.8, 0.45, 0.5, color="#8a5a30", round=0.06, name="body").place("bottom", at=mw.ORIGIN)
    lid = mw.box(0.82, 0.12, 0.52, color="#9a6a3a", round=0.05, name="lid").place("bottom", at=body.at("top"))
    posts = []
    for i, (x, z) in enumerate([(-0.4, -0.25), (0.4, -0.25), (-0.4, 0.25), (0.4, 0.25)]):
        posts.append(mw.box(0.05, 0.47, 0.05, color="#4a3a2a", name=f"post_{i + 1}").place("bottom", at=(x, 0, z)))
    return mw.asset("toon_chest", body, lid, *posts, style="toon", budget=3000)
'''

# On the wall's shaded back, every pixel of a flat part lands in one band: the broad door plank
# reads flat and warns; the thin strips (upright and diagonal) beside it are too narrow to judge.
WALL = '''
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    wall = mw.box(1.3, 2.3, 0.4, color="#777068", name="wall").place("bottom", at=mw.ORIGIN)
    plank = mw.box(0.9, 2.0, 0.004, color="#8a5a30", name="door_plank").outline(None).place(
        "front", at=wall.at("back"))
    strip = mw.box(0.06, 2.0, 0.004, color="#8a5a30", name="strip").outline(None).place(
        "front", at=wall.at("back").move(left=0.55))
    slant = mw.box(0.05, 1.2, 0.004, color="#8a5a30", name="slant").outline(None).turn(35, about="front").place(
        "front", at=wall.at("back").move(right=0.55))
    return mw.asset("door_wall", wall, plank, strip, slant, style="toon", budget=500)
'''


def _build(tmp_path: Path, name: str, text: str) -> dict:
    p = tmp_path / f"{name}.py"
    p.write_text(text, encoding="utf-8")
    rep, _ = run_build(p, out_dir=tmp_path / name, render="sheet")
    assert rep.get("ok"), rep.get("errors")
    return rep


def test_toon_chest_with_thin_corner_posts_builds_clean(tmp_path: Path) -> None:
    rep = _build(tmp_path, "chest", CHEST)
    assert rep["clean"], rep["warnings"]


def test_broad_flat_plank_still_warns_and_thin_strips_do_not(tmp_path: Path) -> None:
    rep = _build(tmp_path, "wall", WALL)
    banding = {w.get("part") for w in rep["warnings"] if w["code"] == "toon_banding"}
    assert "door_plank" in banding, rep["warnings"]
    assert "strip" not in banding and "slant" not in banding
