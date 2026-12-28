"""Slice G: the guide as a core and chapters (python/meshwright/guide/*.md).

docs/GUIDE.md and python/meshwright/_guide.md are generated from the sources by
`uv run python -m meshwright._guides`; these tests keep the two from drifting, hold every file to
its word guard, give every public name one home, and keep every chapter reachable from the core.
"""

from __future__ import annotations

import ast
import asyncio
import re
from pathlib import Path

import pytest

from meshwright import _guides as g
from meshwright import cli
from meshwright.mcp_server import guide as mcp_guide
from meshwright.mcp_server import mcp

REPO_ROOT = Path(__file__).resolve().parent.parent
GUIDE_DIR = REPO_ROOT / "python" / "meshwright" / "guide"
REGEN = "uv run python -m meshwright._guides"
ALL_TOPICS = (g.CORE, *g.CHAPTERS)


def test_docs_guide_is_generated_not_edited_by_hand() -> None:
    docs = (REPO_ROOT / "docs" / "GUIDE.md").read_text(encoding="utf-8")
    assert docs == g.full_text(), (
        "docs/GUIDE.md differs from the guide's sources. It is generated: edit "
        f"python/meshwright/guide/<topic>.md instead and run `{REGEN}` (a hand edit to "
        "docs/GUIDE.md is overwritten)."
    )
    assert docs.startswith(g.GENERATED_MARK)


def test_shipped_full_guide_matches_docs() -> None:
    shipped = (REPO_ROOT / "python" / "meshwright" / "_guide.md").read_text(encoding="utf-8")
    docs = (REPO_ROOT / "docs" / "GUIDE.md").read_text(encoding="utf-8")
    assert shipped == docs, f"python/meshwright/_guide.md is stale: run `{REGEN}`"


def test_guide_sources_are_exactly_core_and_chapters() -> None:
    on_disk = sorted(p.stem for p in GUIDE_DIR.glob("*.md"))
    assert on_disk == sorted(ALL_TOPICS), (
        "python/meshwright/guide/ must hold core.md and one file per name in "
        "meshwright._guides.CHAPTERS"
    )
    assert len(set(g.CHAPTERS)) == len(g.CHAPTERS)
    assert g.ALL not in g.CHAPTERS and g.CORE not in g.CHAPTERS


def test_every_source_has_a_maintainer_header() -> None:
    for t in ALL_TOPICS:
        src = g.source(t)
        assert src.startswith("<!--"), f"{t}.md must start with its header comment"
        h = g.header(t)
        assert h.get("title"), f"{t}.md header has no title"
        assert int(h["guard"]) > 0, f"{t}.md header has no guard"
        assert "names" in h, f"{t}.md header has no names line"
        header_text = src.split("-->", 1)[0]
        assert REGEN in header_text, f"{t}.md header must say how to regenerate docs/GUIDE.md"
        assert "guard" in header_text and "docs/GUIDE.md" in header_text
        assert not g.body(t).startswith("<!--"), f"{t}.md: the header must not be served"


def test_each_part_is_under_its_word_guard() -> None:
    for t in ALL_TOPICS:
        words = g.word_count(g.body(t))
        assert words <= g.guard(t), (
            f"guide '{t}' is {words} words, over its guard of {g.guard(t)}. A slice that adds "
            f"text raises the guard in python/meshwright/guide/{t}.md by exactly the words it adds."
        )
    core = g.word_count(g.body(g.CORE))
    assert core <= 2500, f"the core is {core} words; it must stay at most 2,500 (brief G)"


def test_guide_tool_topics() -> None:
    core = mcp_guide()
    assert core == g.body(g.CORE)
    assert "meshwright Scripting Guide" in core
    assert mcp_guide(topic="core") == core
    assert mcp_guide(topic=None) == core
    assert mcp_guide(topic="all") == (REPO_ROOT / "docs" / "GUIDE.md").read_text(encoding="utf-8")
    for t in g.CHAPTERS:
        text = mcp_guide(topic=t)
        assert text == g.body(t)
        assert text.startswith("# "), f"chapter {t} must open with its title"
        assert text in mcp_guide(topic="all")
    assert mcp_guide(topic="Stone") == mcp_guide(topic="stone")
    unknown = mcp_guide(topic="dragons")
    assert "Unknown guide topic 'dragons'" in unknown
    for t in g.CHAPTERS:
        assert f"`{t}`" in unknown


def test_every_chapter_says_when_to_use_it() -> None:
    for t in g.CHAPTERS:
        assert "**Use this when" in g.body(t), f"chapter {t} has no 'Use this when' line"


def _core_table_topics() -> list[str]:
    core = g.body(g.CORE)
    table = core.split("## Table of Chapters", 1)[1].split("\n## ", 1)[0]
    topics = []
    for line in table.splitlines():
        m = re.match(r"^\|(.+)\|\s*`([a-z_]+)`\s*\|$", line.strip())
        if m:
            topics.append(m.group(2))
    return topics


def test_every_chapter_is_reachable_from_the_core_table() -> None:
    topics = _core_table_topics()
    assert topics == list(g.CHAPTERS), (
        "the core's table of chapters must have one row per chapter, in CHAPTERS order; "
        f"table has {topics}"
    )
    core = g.body(g.CORE)
    assert 'guide(topic="stone")' in core and "--topic" in core


def _public_names() -> list[str]:
    """Module-level public names of __init__.pyi, and Part/Group methods as `.name`."""
    tree = ast.parse((REPO_ROOT / "python" / "meshwright" / "__init__.pyi").read_text())
    names: list[str] = []
    methods: set[str] = set()
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.ClassDef)):
            n = node.name
        elif isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
            n = node.target.id
        elif isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name):
            n = node.targets[0].id
        else:
            continue
        if n.startswith("_"):
            continue
        names.append(n)
        if isinstance(node, ast.ClassDef) and n in ("Part", "Group"):
            for b in node.body:
                if isinstance(b, ast.FunctionDef) and not b.name.startswith("_"):
                    methods.add("." + b.name)
    return names + sorted(methods)


def test_every_public_name_is_documented_in_exactly_one_chapter() -> None:
    public = _public_names()
    assert "box" in public and ".seat" in public and "__version__" not in public
    owners: dict[str, list[str]] = {}
    for t in ALL_TOPICS:
        for n in g.names(t):
            owners.setdefault(n, []).append(t)
    unknown = sorted(set(owners) - set(public))
    assert not unknown, f"names: lines list names that are not public in __init__.pyi: {unknown}"
    for n in public:
        homes = owners.get(n, [])
        assert len(homes) == 1, (
            f"public name {n!r} must be listed in the `names:` header of exactly one guide file "
            f"(python/meshwright/guide/*.md); it is in {homes or 'none'}"
        )
        bare = n.lstrip(".")
        assert re.search(r"(?<![\w])" + re.escape(bare) + r"(?![\w])", g.body(homes[0])), (
            f"{homes[0]}.md lists {n!r} in names: but never mentions it"
        )


def test_local_only_lines_are_dropped_for_the_hosted_service() -> None:
    full = g.guide_text("all")
    assert g.LOCAL_ONLY in full
    hosted = g.guide_text("all", hosted=True)
    assert g.LOCAL_ONLY not in hosted
    for needle in ("out_dir", "--out", "--beside", "beside=", "meshwright build SCRIPT",
                   "meshwright image import", "meshwright model import", "examples/gate.py"):
        assert needle in full
        assert needle not in hosted, f"{needle!r} is local-only and must be marked"
    # Only whole lines go: everything else is untouched.
    kept = [ln for ln in full.splitlines() if not ln.rstrip().endswith(g.LOCAL_ONLY)]
    assert hosted.splitlines() == kept
    assert g.guide_text("stone", hosted=True) == g.strip_local(g.body("stone"))


def test_cli_guide_command(capsys: pytest.CaptureFixture[str]) -> None:
    assert cli.main(["guide"]) == 0
    assert capsys.readouterr().out == g.body(g.CORE)
    assert cli.main(["guide", "--topic", "stone"]) == 0
    assert capsys.readouterr().out == g.body("stone")
    assert cli.main(["guide", "--topic", "all"]) == 0
    assert capsys.readouterr().out == (REPO_ROOT / "docs" / "GUIDE.md").read_text(encoding="utf-8")
    assert cli.main(["guide", "--topic", "checks", "--hosted"]) == 0
    assert g.LOCAL_ONLY not in capsys.readouterr().out
    assert cli.main(["guide", "--topic", "nope"]) == 2
    assert "Unknown guide topic" in capsys.readouterr().out


def test_mcp_guide_tool_takes_a_topic() -> None:
    async def _run() -> None:
        tools = {t.name: t for t in await mcp.list_tools()}
        schema = tools["guide"].input_schema
        assert "topic" in schema.get("properties", {})
        assert not schema.get("required")
        desc = tools["guide"].description or ""
        for t in g.CHAPTERS:
            assert t in desc, f"the guide tool's description must name topic {t}"
        res = await mcp.call_tool("guide", {"topic": "stone"})
        text = "".join(b.text for b in res.content if hasattr(b, "text"))
        assert text == g.body("stone")
        res = await mcp.call_tool("guide", {})
        text = "".join(b.text for b in res.content if hasattr(b, "text"))
        assert text == g.body(g.CORE)

    asyncio.run(_run())


def test_regenerate_check_mode_reports_fresh() -> None:
    assert g.main(["--check"]) == 0
