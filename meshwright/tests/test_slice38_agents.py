"""Slice 38, item 3: packs and the house style named where agents look."""

from __future__ import annotations

import re
from pathlib import Path

from meshwright import _guides as g
from meshwright import _packs

REPO_ROOT = Path(__file__).resolve().parents[1]


def test_the_core_names_packs_in_its_table_section_which_packs_replace() -> None:
    table = g.sections("core")["table"]
    assert 'guide(pack="prop", style="toon")' in table
    for pid in _packs.PURPOSE_IDS:
        assert f"`{pid}`" in table
    for sid in _packs.STYLE_IDS:
        assert f"`{sid}`" in table
    # A pack replaces the table with its own list, so it does not carry the packs line.
    assert "**Packs:**" not in _packs.pack_text("prop", "toon")
    assert "**Packs:**" in g.guide_text("core")


def test_checks_views_names_read_next_and_handoff() -> None:
    views = g.sections("checks")["views"]
    assert "`read`" in views and "`next`" in views and "handoff(asset)" in views


def test_mcp_instructions_name_the_house_style_tools() -> None:
    for hosted in (True, False):
        text = _packs.mcp_instructions(hosted=hosted)
        assert "house_style.json" in text
        assert "house_style(step=" in text and "house_style_check" in text
        assert len(re.findall(r"[.!?](?:\s|$)", text)) <= 5


def test_prompts_and_pack_without_style_name_the_house_style() -> None:
    assert "house_style.json" in _packs.opening_message("prop", "a stool")
    assert "house_style.json" in _packs.pack_text("prop", None)


def test_the_skill_gives_the_house_style_its_home() -> None:
    skill = (REPO_ROOT / "skills" / "meshwright" / "SKILL.md").read_text(encoding="utf-8")
    assert "house_style.json" in skill and "house_style_check" in skill
    assert "looks/house.json" in skill
