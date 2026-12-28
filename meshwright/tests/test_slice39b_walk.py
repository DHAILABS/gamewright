"""Slice 39b, item 6: the character pack's walk recipe (the rigs chapter's hero), built as written, is clean."""

from __future__ import annotations

import re
from pathlib import Path

from meshwright import _guides as g
from meshwright import _packs
from meshwright._runner import run_build


def _recipe() -> str:
    blocks = re.findall(r"```python\n(.*?)```", g.body("rigs"), flags=re.S)
    hero = [b for b in blocks if "rig.clips(" in b and "rig.bind(" in b]
    assert len(hero) == 1
    return hero[0]


def test_the_recipe_is_in_the_character_pack() -> None:
    assert _recipe() in _packs.pack_text("character", None)


def test_the_walk_recipe_builds_clean(tmp_path: Path) -> None:
    p = tmp_path / "hero.py"
    p.write_text(_recipe(), encoding="utf-8")
    rep, _ = run_build(p, out_dir=tmp_path / "hero", render="none", timeout=600)
    assert rep["ok"], rep.get("errors")
    codes = [w["code"] for w in rep["warnings"]]
    for code in ("foot_slides", "foot_sinks", "clip_below_ground", "floating_parts"):
        assert code not in codes, [w["message"] for w in rep["warnings"]]
    assert rep["clean"], rep["warnings"]
    assert "walk" in [c["name"] for c in rep.get("clips") or []] or "walk" in str(rep.get("clips"))
