"""Slice 39c stage 4: toon fur and painted values from the alpha test (round 1)."""

from __future__ import annotations

from pathlib import Path

import pytest

from meshwright import _guides as g
from meshwright import _packs
from meshwright._runner import run_build
from meshwright.mcp_server import format_mcp_build_reply

ROOT = Path(__file__).resolve().parents[1]


@pytest.mark.parametrize("style", ["toon", "painted"])
def test_toon_fur_notes_where_fur_reads_as_fur(tmp_path: Path, style: str) -> None:
    rep, text = run_build(ROOT / "examples" / "fox.py", seed=0, out_dir=tmp_path / style, render="none", style=style, timeout=180)
    assert rep["ok"], rep["errors"]
    notes = [n for n in rep.get("notes", []) if n["code"] == "toon_fur"]
    if style == "toon":
        assert len(notes) == 1, rep.get("notes")
        assert set(notes[0]["parts"]) == {"coat", "brush"}
        assert 'style="painted"' in notes[0]["message"]
        assert rep["warnings"] == [], "a note, not a warning: toon fur still builds clean"
        assert "toon_fur" in format_mcp_build_reply(rep, text), "the MCP reply carries the note"
    else:
        assert notes == []


def test_the_character_toon_pack_says_how_tufts_look_on_a_furry_body() -> None:
    body = g.body("creatures")
    assert "outlined tufts, which on a furry body read as scales (use painted for fur)" in body
    for hosted in (False, True):
        assert "read as scales (use painted for fur)" in _packs.pack_text("character", "toon", hosted=hosted)


def test_the_painted_chapter_says_values_are_lifted_on_purpose() -> None:
    body = g.body("painted")
    assert "Values and greys, on purpose" in body
    assert "`warmth=0`" in body and "15%" in body
