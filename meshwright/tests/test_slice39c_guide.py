"""Slice 39c, stage 1: the guide as a hosted (wheel) install serves it.

Findings from the alpha test run (the design notes): packs printed
"not in this install" for their worked example, an empty list of sections for the looks chapter,
left out glass (prop) and terrain (nature), and told hosted agents to write a `.py` file.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

from meshwright import _guides as g
from meshwright import _packs

REPO_ROOT = Path(__file__).resolve().parent.parent
PKG = REPO_ROOT / "python" / "meshwright"
STYLES: tuple[str | None, ...] = (None, *_packs.STYLE_IDS)
ALL_PACKS = [(p.id, s) for p in _packs.ALL_PURPOSES for s in STYLES]


def _id(ps: tuple[str, str | None]) -> str:
    return f"{ps[0]}-{ps[1] or 'nostyle'}"


def _named_examples() -> set[str]:
    """Every example script the guide's sources or a pack names, as a path from the repository root."""
    out: set[str] = set()
    for t in (g.CORE, *g.CHAPTERS):
        out.update(re.findall(r"examples/[a-z0-9_]+\.py", g.source(t)))
        # The core's "More, each named in its chapter" list gives bare names.
        out.update(f"examples/{m}" for m in re.findall(r"`([a-z0-9_]+\.py)`", g.source(t)))
    for p in _packs.ALL_PURPOSES:
        for s in STYLES:
            name = p.example_for(s)
            out.add(name if name.startswith("library/") else f"examples/{name}")
    return {n for n in out if (REPO_ROOT / n).is_file()} | {
        n for n in out if n.startswith("library/")
    }


def test_the_package_carries_every_example_a_pack_or_chapter_names() -> None:
    shipped = PKG / g.EXAMPLES_PKG
    named = _named_examples()
    assert "library/table_square/asset.py" in named and "examples/toy_rocket.py" in named
    missing = sorted(n for n in named if not (shipped / n).is_file())
    assert not missing, f"not shipped in python/meshwright/_examples: {missing}; run `uv run python -m meshwright._guides`"
    for rel, src in g.example_sources().items():
        copy = shipped / rel
        assert copy.read_text(encoding="utf-8") == src.read_text(encoding="utf-8"), (
            f"{copy} differs from {rel}: run `uv run python -m meshwright._guides`"
        )
    assert g.main(["--check"]) == 0


@pytest.fixture
def wheel_like(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    """As a wheel install: no repository examples/ or library/ beside the package."""
    monkeypatch.setattr(g, "_repo_root", lambda: tmp_path)


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_a_wheel_install_serves_every_pack_with_its_worked_example(wheel_like: None, ps: tuple[str, str | None]) -> None:
    pid, sid = ps
    p = _packs.purpose(pid)
    for hosted in (False, True):
        text = _packs.pack_text(pid, sid, hosted=hosted)
        assert "not in this install" not in text
        script = (PKG / g.EXAMPLES_PKG / _rel(p.example_for(sid))).read_text(encoding="utf-8").rstrip("\n")
        assert "```python\n" + script + "\n```" in text
    if pid == "print":
        from meshwright._chat import chat_text

        assert "## A worked example" in chat_text("print", None)


def _rel(name: str) -> str:
    return name if name.startswith("library/") else f"examples/{name}"


def test_example_topics_serve_the_script(wheel_like: None) -> None:
    for topic in ("examples/gate.py", "gate.py", "examples/gate", "library/table_square/asset.py"):
        text = g.guide_text(topic, hosted=True)
        assert text.startswith("# Example `"), topic
        assert "```python\n" in text
    assert "Unknown guide topic" in g.guide_text("examples/no_such_thing.py")
    assert "Unknown guide topic" in g.guide_text("../pyproject.toml")
    assert 'guide(topic="gate.py")' in g.guide_text("nope")
    hosted_core = g.guide_text(hosted=True)
    assert 'Read any example with `guide(topic="gate.py")`' in hosted_core


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_no_pack_holds_an_empty_section_list_or_name(ps: tuple[str, str | None]) -> None:
    for hosted in (False, True):
        text = _packs.pack_text(*ps, hosted=hosted)
        assert "sections  of" not in text and "the sections of" not in text
        assert "; ``;" not in text and "``" not in text.replace("```", "")
        listing = text.split("## Chapters in This Pack", 1)[1].split("\n\n", 2)[1]
        assert "``" not in listing
    p = _packs.purpose(ps[0])
    s = _packs.style(ps[1]) if ps[1] else None
    for name, secs in _packs.merged_chapters(p, s):
        assert _packs.chapter_label(name, secs).strip()


def test_the_looks_opening_is_named_in_a_style_pack() -> None:
    text = _packs.pack_text("level", "toon", hosted=True)
    assert "`looks (opening)`" in text
    assert "This pack takes only this chapter's opening" in text


def test_hosted_loop_says_to_paste_the_script() -> None:
    for text in (_packs.pack_text("prop", "painted", hosted=True), g.guide_text(hosted=True)):
        loop = text.split("## The Build-Look-Fix Loop", 1)[1].split("\n\n", 2)[1]
        assert "to a `.py` file" not in loop and "save it as a `.py` file" not in loop
        assert "takes the script's text" in loop and "paste the\n   whole script into every build" in loop
    local = g.guide_text().split("## The Build-Look-Fix Loop", 1)[1]
    assert "save it as a `.py` file and pass its path" in local


def test_prop_takes_glass_and_nature_takes_terrain() -> None:
    for sid in STYLES:
        prop = _packs.pack_text("prop", sid)
        assert "`glass/optical`" in prop and ".fill(level=" in prop and 'mw.material("glass")' in prop
        nature = _packs.pack_text("nature", sid)
        assert "`terrain/tiles, terrain/splat, terrain/rules`" in nature
        assert "mw.splat(" in nature and "| `high` |" in nature
        assert "terrain" in _packs.reference_keys(_packs.purpose("nature"), _packs.style(sid) if sid else None)


def test_an_unknown_section_lists_the_chapters_sections() -> None:
    text = g.guide_text("terrain/nope")
    assert "`terrain/splat`" in text and "`terrain/rules`" in text and 'guide(topic="terrain")' in text
    assert "| `high` |" in g.guide_text("terrain/rules")
    assert g.is_section("terrain/splat")
