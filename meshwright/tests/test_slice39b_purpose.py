"""Slice 39b, item 1: the server's instructions and the main tools say what meshwright is for."""

from __future__ import annotations

import asyncio
import re

from meshwright import _packs
from meshwright.mcp_server import mcp


def _sentences(text: str) -> list[str]:
    return [s for s in re.split(r"(?<=[.!?])\s+", text.strip()) if s]


def test_instructions_begin_with_what_meshwright_makes() -> None:
    for hosted in (True, False):
        text = _packs.mcp_instructions(hosted=hosted)
        first = _sentences(text)[0]
        assert first.startswith("meshwright makes 3D models")
        for w in ("game assets", "printable parts", "renders", "animated characters", "glTF", "print files"):
            assert w in first, w
        for w in ("make, model or print", "an object", "a creature", "a plant", "a building", "a scene"):
            assert w in first, w
        # Still five sentences or fewer, still naming what the older tests guard.
        assert len(re.findall(r"[.!?](?:\s|$)", text)) <= 5
        assert "handoff(asset)" in text and "guide(pack=" in text and "house_style_check" in text


def test_guide_and_build_descriptions_say_what_they_are_for_first() -> None:
    async def _run() -> None:
        tools = {t.name: t for t in await mcp.list_tools()}
        for name in ("guide", "build"):
            desc = (tools[name].description or "").strip()
            first = desc.splitlines()[0]
            assert "3D models" in first or "3D model" in first, (name, first)
            assert "printable part" in first, (name, first)
            assert "make, model or print" in " ".join(desc.split()[:60]), name

    asyncio.run(_run())
