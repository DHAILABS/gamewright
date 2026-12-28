"""Tests for the MCP tools and the shipped guide."""

from __future__ import annotations

import asyncio
import base64
import json
import struct
from pathlib import Path

from meshwright.mcp_server import build as mcp_build
from meshwright.mcp_server import guide as mcp_guide
from meshwright.mcp_server import load_guide_text
from meshwright.mcp_server import mcp

REPO_ROOT = Path(__file__).resolve().parent.parent


def _png_size(b64_data: str) -> tuple[int, int]:
    raw = base64.b64decode(b64_data)
    assert raw.startswith(b"\x89PNG\r\n\x1a\n")
    return struct.unpack(">II", raw[16:24])


def test_guide_matches_docs_and_is_under_word_limit() -> None:
    # Slice G: guide() now returns the core; the whole guide is guide(topic="all"). Every part of
    # the guide has its own word guard (tests/test_guide_split.py); the whole is held to their sum.
    from meshwright import _guides

    docs_guide = (REPO_ROOT / "docs" / "GUIDE.md").read_text(encoding="utf-8")
    shipped = mcp_guide(topic="all")
    assert shipped == docs_guide
    assert load_guide_text() == docs_guide
    limit = sum(_guides.guard(t) for t in (_guides.CORE, *_guides.CHAPTERS))
    limit += len(_guides.GENERATED_MARK.split()) + len(_guides.CHAPTERS)  # mark and separators
    word_count = len(docs_guide.split())
    assert word_count <= limit, f"Guide is {word_count} words (limit {limit})"
    core_words = len(mcp_guide().split())
    assert core_words <= 2500, f"guide() (the core) is {core_words} words (limit 2500)"


def test_mcp_build_render_modes(tmp_path: Path) -> None:
    script = str(REPO_ROOT / "examples" / "barrel.py")

    # Default render="sheet" returns report + 1536x1024 sheet PNG
    res_sheet = mcp_build(script=script, seed=0, out_dir=str(tmp_path / "s"))
    assert len(res_sheet) == 2
    assert json.loads(res_sheet[0].text)["ok"] is True
    assert res_sheet[1].type == "image"
    assert res_sheet[1].mime_type == "image/png"
    assert _png_size(res_sheet[1].data) == (1536, 1024)

    # render="view" returns report + 768x768 single view PNG
    res_view = mcp_build(script=script, seed=0, out_dir=str(tmp_path / "v"), render="view")
    assert len(res_view) == 2
    assert json.loads(res_view[0].text)["ok"] is True
    assert _png_size(res_view[1].data) == (768, 768)

    # Single tile render="front_left" returns report + 1024x1024 PNG
    res_tile = mcp_build(script=script, seed=0, out_dir=str(tmp_path / "t"), render="front_left")
    assert len(res_tile) == 2
    assert json.loads(res_tile[0].text)["ok"] is True
    assert _png_size(res_tile[1].data) == (1024, 1024)

    # Jointed asset sheet is 2048x1024
    cab_sheet = mcp_build(
        script=str(REPO_ROOT / "examples" / "cabinet.py"),
        seed=0,
        out_dir=str(tmp_path / "cab"),
        render="sheet",
    )
    assert len(cab_sheet) == 2
    assert _png_size(cab_sheet[1].data) == (2048, 1024)

    # render="none" returns only text report
    res_none = mcp_build(script=script, seed=0, out_dir=str(tmp_path / "n"), render="none")
    assert len(res_none) == 1
    assert json.loads(res_none[0].text)["ok"] is True


def test_mcp_server_registers_and_dispatches_tools(tmp_path: Path) -> None:
    async def _run() -> None:
        tools = await mcp.list_tools()
        names = {t.name for t in tools}
        assert names == {
            "build",
            "guide",
            "search_library",
            "get_entry",
            "add_to_library",
            "import_image",
            "import_model",
            "look_lab",
            "looks",
            "handoff",  # slice 36
            "house_style",  # slice 37
            "house_style_check",  # slice 37
        }

        guide_res = await mcp.call_tool("guide", {})
        assert any(
            "meshwright Scripting Guide" in b.text
            for b in guide_res.content
            if hasattr(b, "text")
        )

        build_res = await mcp.call_tool(
            "build",
            {
                "script": str(REPO_ROOT / "examples" / "bookshelf.py"),
                "seed": 0,
                "out_dir": str(tmp_path / "mcp_bookshelf"),
                "render": "sheet",
            },
        )
        blocks = build_res.content
        assert len(blocks) == 2
        assert blocks[0].type == "text"
        assert json.loads(blocks[0].text)["ok"] is True
        assert blocks[1].type == "image"
        assert blocks[1].mime_type == "image/png"
        assert _png_size(blocks[1].data) == (1536, 1024)

    asyncio.run(_run())
