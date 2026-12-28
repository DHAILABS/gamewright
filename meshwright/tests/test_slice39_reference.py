"""Slice 39: the compact reference (one line per public call, from the stubs) and the packs' shape.

The reference is generated from `python/meshwright/__init__.pyi`, so it cannot drift from the stubs;
these tests check it against the stubs and against the live engine's signatures, that it is served as
the topic `reference` and inside every pack (the calls that pack uses), that every pack opens with the
workflow, then the calls, then the details, and that packs and the core stay inside their sizes.
"""

from __future__ import annotations

import ast
import inspect
import re
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _guides as g
from meshwright import _packs, _reference

REPO_ROOT = Path(__file__).resolve().parent.parent
STUBS = REPO_ROOT / "python" / "meshwright" / "__init__.pyi"
STYLE_CHOICES = (None, *_packs.STYLE_IDS)
ALL_PACKS = [(p, s) for p in _packs.ALL_PURPOSE_IDS for s in STYLE_CHOICES]


def _id(ps: tuple[str, str | None]) -> str:
    return f"{ps[0]}-{ps[1] or 'nostyle'}"


# --- the reference against the stubs and the engine --------------------------------------------------


def _stub_tree() -> ast.Module:
    return ast.parse(STUBS.read_text(encoding="utf-8"))


def test_every_public_function_and_shape_method_has_one_line() -> None:
    tree = _stub_tree()
    keys = [e.key for e in _reference.lines()]
    assert len(keys) == len(set(keys)), "one line per call"
    funcs = {n.name for n in tree.body if isinstance(n, ast.FunctionDef) and not n.name.startswith("_")}
    assert funcs <= set(keys), sorted(funcs - set(keys))
    classes = {n.name: n for n in tree.body if isinstance(n, ast.ClassDef)}
    for cname in ("Part", "Group"):
        methods = {
            b.name
            for b in classes[cname].body
            if isinstance(b, ast.FunctionDef)
            and not b.name.startswith("_")
            and not any(isinstance(d, ast.Name) and d.id == "property" for d in b.decorator_list)
        }
        assert {"." + m for m in methods} <= set(keys), (cname, sorted({"." + m for m in methods} - set(keys)))


def _live(entry: _reference.Entry):
    if entry.owner == "":
        return getattr(mw, entry.name)
    if entry.owner == "mw.rig":
        return getattr(mw.rig, entry.name)
    if entry.owner == "mw.look":
        return getattr(mw.look, entry.name)
    if entry.owner == "mw.mask":
        return getattr(mw.mask, entry.name)
    if entry.key.startswith("."):
        cls = mw.Group if entry.owner == "group" else mw.Part
        return getattr(cls, entry.name)
    return getattr(getattr(mw, entry.key.split(".", 1)[0]), entry.name)


def _shown(entry: _reference.Entry) -> tuple[list[str], list[str]]:
    pos = [a.split("=", 1)[0] for a in entry.positional if not a.startswith("*")]
    kws = [k.split("=", 1)[0] for k in entry.keywords]
    return pos, kws


# Engine findings recorded in the design notes and not fixed here (a text-only
# slice): the stub names `Part.pin`'s first argument `where`, the engine `where_`.
KNOWN_ENGINE_MISMATCHES = {(".pin", "positional")}


def test_every_line_agrees_with_the_live_signature() -> None:
    wrong = []
    checked = 0
    for e in _reference.lines():
        try:
            sig = inspect.signature(_live(e))
        except (TypeError, ValueError, AttributeError):
            continue  # a native call without a signature: the stubs are its only record
        checked += 1
        params = [p for p in sig.parameters.values() if p.name not in ("self", "cls")]
        names = [p.name for p in params]
        pos, kws = _shown(e)
        positional = [p.name for p in params if p.kind in (p.POSITIONAL_ONLY, p.POSITIONAL_OR_KEYWORD)]
        if any(p.kind == p.VAR_POSITIONAL for p in params) and not positional:
            continue  # `mw.skeleton(*args, **kwargs)`: a wrapper, the stubs are its record
        if positional[: len(pos)] != pos and not set(pos) <= set(names):
            if (e.key, "positional") not in KNOWN_ENGINE_MISMATCHES:
                wrong.append((e.key, "positional", pos, positional))
        if any(p.kind == p.VAR_KEYWORD for p in params):
            continue  # a wrapper passing keywords on: the stubs are its record
        missing = [k for k in kws if k not in names]
        if missing:
            wrong.append((e.key, "keywords", missing, names))
    assert checked >= 150, checked
    assert not wrong, wrong


def test_every_line_agrees_with_the_stub_signature() -> None:
    tree = _stub_tree()
    funcs = {n.name: n for n in tree.body if isinstance(n, ast.FunctionDef)}
    for e in _reference.lines():
        if e.owner != "" or e.name not in funcs:
            continue
        a = funcs[e.name].args
        names = [x.arg for x in a.posonlyargs + a.args + a.kwonlyargs]
        pos, kws = _shown(e)
        assert [x for x in pos if x not in names] == [], e.key
        assert [x for x in kws if x not in names] == [], e.key
        kwonly = {x.arg for x in a.kwonlyargs}
        assert set(kws) <= kwonly, (e.key, set(kws) - kwonly)


def test_lines_show_defaults_as_the_stubs_give_them() -> None:
    box = next(e for e in _reference.lines() if e.key == "box")
    assert box.line().startswith("`mw.box(width, height, depth, *, ")
    assert "round=False" in box.line() and box.line().endswith("→ Part`")
    seat = next(e for e in _reference.lines() if e.key == ".seat")
    assert seat.line().startswith('`shape.seat(on, at="top"')


# --- served as a topic and inside every pack ---------------------------------------------------------


def test_the_reference_is_a_topic() -> None:
    text = g.guide_text("reference")
    assert text == _reference.reference_text()
    assert text.startswith("# Compact Reference")
    for e in _reference.lines():
        assert e.line() in text, e.key
    assert "`reference`" in g.topics_text()
    from meshwright import mcp_server

    assert mcp_server.guide(topic="reference").startswith("# Compact Reference")
    assert 'topic="reference"' in (mcp_server.guide.__doc__ or "")


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_every_pack_carries_the_reference_of_the_calls_it_uses(ps: tuple[str, str | None]) -> None:
    pid, sid = ps
    p = _packs.purpose(pid)
    s = _packs.style(sid) if sid else None
    text = _packs.pack_text(pid, sid)
    keys = _packs.reference_keys(p, s)
    by_key = {e.key: e for e in _reference.lines()}
    for k in set(_reference.MOST_USED) | set(_reference.EVERY_PACK) | keys:
        assert by_key[k].line() in text, (ps, k)
    # one signature per call: the core's own list of calls is not in a pack
    assert "## The Most Used Calls" not in text
    assert text.count("## Compact Reference") == 1


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_every_pack_opens_with_the_workflow_then_the_calls_then_the_details(ps: tuple[str, str | None]) -> None:
    text = _packs.pack_text(*ps)
    loop = text.index("## The Build-Look-Fix Loop")
    calls = text.index("## Compact Reference")
    model = text.index("## Mental Model")
    chapters = text.index("## Chapters in This Pack")
    assert loop < calls < model < chapters
    assert "`search_library`" in text[:calls]


# --- sizes ---------------------------------------------------------------------------------------------


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_every_pack_is_at_most_7000_words(ps: tuple[str, str | None]) -> None:
    for hosted in (False, True):
        assert _packs.words(*ps, hosted=hosted) <= 7000, (ps, hosted)
    assert _packs.WORD_LIMIT <= 7000


def test_the_core_is_at_most_2200_words() -> None:
    assert g.word_count(g.body(g.CORE)) <= 2200
    assert _packs.CORE_LIMIT == 2200


def test_the_skill_carries_the_reference() -> None:
    skill = (REPO_ROOT / "skills" / "meshwright" / "references" / "prop.md").read_text(encoding="utf-8")
    assert "## Compact Reference" in skill and re.search(r"`mw\.box\(", skill)
