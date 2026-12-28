"""Slice 36: the guide cut by purpose and style (packs), build replies that steer, MCP instructions and
prompts, the skill built from the packs, and the handoff.

Packs name chapters and `<!-- section: name -->` sections of python/meshwright/guide/*.md; the
markers are never served, so docs/GUIDE.md, _guide.md and guide_text() without a pack are unchanged.
"""

from __future__ import annotations

import ast
import asyncio
import json
import os
import re
from pathlib import Path

import pytest

from meshwright import _guides as g
from meshwright import _handoff, _packs, _skill, _steer, cli
from meshwright._runner import run_build
from meshwright.mcp_server import format_mcp_build_reply, mcp

REPO_ROOT = Path(__file__).resolve().parent.parent
STYLE_CHOICES = (None, *_packs.STYLE_IDS)
ALL_PACKS = [(p, s) for p in _packs.PURPOSE_IDS for s in STYLE_CHOICES]


def _id(ps: tuple[str, str | None]) -> str:
    return f"{ps[0]}-{ps[1] or 'nostyle'}"


# --- the full guide is unchanged ------------------------------------------------------------------


def test_section_markers_are_never_served() -> None:
    docs = (REPO_ROOT / "docs" / "GUIDE.md").read_text(encoding="utf-8")
    assert docs == g.full_text()
    assert "<!-- section:" not in docs
    assert g.guide_text() == g.body(g.CORE)
    assert g.guide_text("all") == docs
    marked = 0
    for t in (g.CORE, *g.CHAPTERS):
        secs = g.sections(t)
        assert "".join(secs.values()) == g.body(t), f"{t}: sections must add up to the chapter"
        marked += len(secs) - 1
        assert "<!-- section:" not in g.body(t)
    assert marked >= 40


def test_a_section_is_served_by_topic() -> None:
    text = g.guide_text("shapes/seating")
    assert text.startswith("## Seating, Fitting")
    assert text.strip() in g.body("shapes")
    assert g.guide_text("SHAPES/Seating") == text
    assert "Unknown guide topic" in g.guide_text("shapes/nope")
    assert "Unknown guide topic" in g.guide_text("shapes/intro")
    assert g.LOCAL_ONLY not in g.guide_text("checks/views", hosted=True)


# --- pack definitions -------------------------------------------------------------------------------


def test_packs_name_chapters_and_sections_that_exist() -> None:
    assert len(_packs.PURPOSES) <= 6
    assert set(_packs.PURPOSE_IDS) == {"prop", "character", "level", "nature", "showcase"}
    assert set(_packs.STYLE_IDS) == {"flat", "toon", "painted", "realistic", "neutral"}
    for item in (*_packs.PURPOSES, *_packs.STYLES):
        for name, secs in item.chapters:
            assert name in g.CHAPTERS, f"{item.id}: no chapter {name!r}"
            if secs is not None:
                have = g.sections(name)
                for k in secs:
                    assert k in have and k != g.INTRO, f"{item.id}: chapter {name!r} has no section {k!r}"
        assert item.label and item.question and len(item.label) <= 24
    for p in _packs.PURPOSES:
        for s in STYLE_CHOICES:
            assert _packs.example_path(p.example_for(s)).is_file()
        for code in p.checks:
            assert _steer.fix_for(code), code
    for s in _packs.STYLES:
        for code in s.checks:
            assert _steer.fix_for(code), code


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_every_pack_is_within_the_word_budget(ps: tuple[str, str | None]) -> None:
    for hosted in (False, True):
        words = _packs.words(*ps, hosted=hosted)
        assert words <= _packs.WORD_LIMIT, (
            f"pack {ps} is {words} words (hosted={hosted}), over {_packs.WORD_LIMIT}: cut a section in "
            "python/meshwright/_packs.py or choose a shorter example"
        )


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_pack_contents(ps: tuple[str, str | None]) -> None:
    pid, sid = ps
    p = _packs.purpose(pid)
    s = _packs.style(sid) if sid else None
    text = g.guide_text(pack=pid, style=sid)
    assert text == _packs.pack_text(pid, sid)
    assert text.startswith(f"# meshwright guide pack: {p.label.lower()}")
    head = text.split(g.SEPARATOR, 1)[0]
    assert "leaves out" in head and 'guide(topic="' in head
    # The core, with the pack's own list in place of the table of chapters.
    assert "## Mental Model" in text and "## The Build-Look-Fix Loop" in text
    assert "## Table of Chapters" not in text and "## Chapters in This Pack" in text
    assert "## Examples and Library Entries Worth Copying" not in text
    chapters = _packs.merged_chapters(p, s)
    for name, secs in chapters:
        if secs is None:
            assert g.body(name).strip() in text, f"{name} must be served whole"
        else:
            for k in secs:
                assert g.sections(name)[k].strip() in text, f"{name}/{k} missing"
    if s is not None:
        for name, _ in s.chapters:
            assert any(n == name for n, _ in chapters)
    # The worked example's script in full, and the checklist.
    script = _packs.example_script(p.example_for(sid)).rstrip("\n")
    assert "```python\n" + script + "\n```" in text
    checklist = text.split("# Checklist", 1)[1]
    for code in _packs.checklist_codes(p, s):
        assert f"`{code}`: {_steer.fix_for(code)}" in checklist


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_hosted_packs_carry_no_local_only_lines(ps: tuple[str, str | None]) -> None:
    local = _packs.pack_text(*ps)
    hosted = _packs.pack_text(*ps, hosted=True)
    assert g.LOCAL_ONLY not in hosted
    assert hosted == g.strip_local(local)
    assert g.guide_text(pack=ps[0], style=ps[1], hosted=True) == hosted


def test_unknown_packs_list_the_choices() -> None:
    for text in (_packs.pack_text("dragon"), _packs.pack_text("prop", "gothic"), _packs.pack_text(None, "toon")):
        for pid in _packs.PURPOSE_IDS:
            assert f"`{pid}`" in text
        for sid in _packs.STYLE_IDS:
            assert f"`{sid}`" in text


# --- every pack's example builds clean, and its names are documented in the pack ------------------

_EXAMPLE_JOBS = sorted({(p.example_for(s), s) for p in _packs.PURPOSES for s in STYLE_CHOICES}, key=str)


@pytest.mark.parametrize("job", _EXAMPLE_JOBS, ids=lambda j: f"{j[0][:-3]}-{j[1] or 'own'}")
def test_every_pack_example_builds_clean(job: tuple[str, str | None], tmp_path: Path) -> None:
    name, sid = job
    rep, _ = run_build(_packs.example_path(name), seed=0, out_dir=tmp_path, render="sheet", style=sid)
    assert rep["ok"] and rep["clean"], (name, sid, rep.get("errors"), rep.get("warnings"))
    assert not rep.get("checks_skipped")


# Names the core's "The Most Used Calls" gives with their signatures, though their chapter's
# `names:` header is not in every pack: an example may use them in any pack.
_CORE_CALLS_ALLOWED = {
    "material": "call 10 (realistic)",
    "path": "call 13 (curves)",
    ".hinge": "call 14 (joints)",
    "socket": "call 14 (joints)",
}


def _part_methods_and_public() -> tuple[set[str], set[str]]:
    tree = ast.parse((REPO_ROOT / "python" / "meshwright" / "__init__.pyi").read_text())
    public: set[str] = set()
    methods: set[str] = set()
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.ClassDef)):
            public.add(node.name)
            if isinstance(node, ast.ClassDef) and node.name in ("Part", "Group"):
                methods |= {b.name for b in node.body if isinstance(b, ast.FunctionDef) and not b.name.startswith("_")}
        elif isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
            public.add(node.target.id)
        elif isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name):
            public.add(node.targets[0].id)
    return public, methods


def _names_used(script: str, methods: set[str]) -> set[str]:
    out: set[str] = set()
    for n in ast.walk(ast.parse(script)):
        if isinstance(n, ast.Attribute):
            if isinstance(n.value, ast.Name) and n.value.id == "mw":
                out.add(n.attr)
            elif n.attr in methods:
                out.add("." + n.attr)
    return out


@pytest.mark.parametrize("ps", ALL_PACKS, ids=_id)
def test_every_name_a_pack_example_uses_is_documented_in_the_pack(ps: tuple[str, str | None]) -> None:
    pid, sid = ps
    p = _packs.purpose(pid)
    s = _packs.style(sid) if sid else None
    public, methods = _part_methods_and_public()
    documented = set(g.names(g.CORE))
    for name, _ in _packs.merged_chapters(p, s):
        documented |= set(g.names(name))
    text = _packs.pack_text(pid, sid).split("# Worked Example", 1)[0]
    used = _names_used(_packs.example_script(p.example_for(sid)), methods)
    missing = []
    for name in sorted(used):
        if name in _CORE_CALLS_ALLOWED:
            continue
        bare = name.lstrip(".")
        if bare not in public and name not in documented and not name.startswith("."):
            continue  # constants such as mw.ORIGIN are not documented names
        in_header = name in documented
        in_text = re.search(r"(?<![\w])" + re.escape(bare) + r"(?![\w])", text)
        if not (in_header and in_text):
            missing.append(name)
    assert not missing, f"pack {ps}: its example uses {missing}, which the pack does not document"


# --- every code maps to a chapter that explains it --------------------------------------------------


def _checks_chapter_codes() -> set[str]:
    text = g.sections("checks")["pitfalls"]
    block = text.split("`errors`:", 1)[1].split("`expectations`", 1)[0]
    return set(re.findall(r"`([a-z]+(?:_[a-z]+)+|image_\*)`", block))


def _rust_codes() -> set[str]:
    pat = re.compile(r'(?:ReportIssue::new|\bdefect)\(\s*"([a-z][a-z0-9_]*)"|code: "([a-z][a-z0-9_]*)"\.to_string\(\)')
    out: set[str] = set()
    for f in (REPO_ROOT / "crates").rglob("*.rs"):
        for m in pat.finditer(f.read_text(encoding="utf-8")):
            out.add(m.group(1) or m.group(2))
    return out


def _runner_codes() -> set[str]:
    out: set[str] = set()
    for name in ("_runner.py", "_worker.py"):
        text = (REPO_ROOT / "python" / "meshwright" / name).read_text(encoding="utf-8")
        out |= set(re.findall(r'"code":\s*"([a-z_]+)"', text))
    return out


def _home_exists(home: str) -> bool:
    return home == g.CORE or home in g.CHAPTERS or g.is_section(home)


def test_every_code_maps_to_a_chapter_that_exists() -> None:
    from_checks = _checks_chapter_codes()
    from_rust = _rust_codes()
    assert {"floating_parts", "tile_seam", "image_*", "over_budget"} <= from_checks
    assert {"skin_stretches", "scatter_overlap", "mesh_scale", "foot_sinks"} <= from_rust
    assert len(from_rust) >= 60
    unmapped = sorted(c for c in from_checks | from_rust | _runner_codes() if _steer.home_for(c) is None)
    assert not unmapped, f"codes with no chapter in meshwright/_steer.py CODES: {unmapped}"
    for code, (home, fix) in _steer.CODES.items():
        assert _home_exists(home), f"{code}: home {home!r} is not a chapter or a marked section"
        assert fix and "\n" not in fix and len(fix) <= 160, code
    for home in _steer.WILDCARDS.values():
        assert _home_exists(home)


def test_build_replies_name_the_chapter_and_the_next_step() -> None:
    clean = {"ok": True, "clean": True, "errors": [], "warnings": [], "triangles": 10}
    r = json.loads(format_mcp_build_reply(clean, json.dumps(clean)))
    assert r["next"] == "look at the sheet and compare it with the request" and "read" not in r
    warn = {
        "ok": True, "clean": False, "errors": [],
        "warnings": [
            {"code": "floating_parts", "part": "lid", "message": "m"},
            {"code": "floating_parts", "part": "knob", "message": "m"},
            {"code": "off_palette", "part": "band", "message": "m"},
        ],
    }
    r = json.loads(format_mcp_build_reply(warn, json.dumps(warn)))
    assert r["read"] == {
        "floating_parts": 'guide(topic="checks/pitfalls")',
        "off_palette": 'guide(topic="shapes/palettes")',
    }
    assert r["next"].startswith("fix the first warning (floating_parts on lid): ")
    assert list(r)[:6] == ["ok", "clean", "errors", "warnings", "read", "next"]
    err = {"ok": False, "clean": False, "errors": [{"code": "over_budget", "message": "m"}], "warnings": []}
    r = json.loads(format_mcp_build_reply(err, json.dumps(err)))
    assert r["next"] == "fix the first error (over_budget): " + _steer.fix_for("over_budget")
    assert r["read"] == {"over_budget": 'guide(topic="checks/pitfalls")'}
    skipped = dict(clean, checks_skipped=["hidden_parts"])
    r = json.loads(format_mcp_build_reply(skipped, json.dumps(skipped)))
    assert r["next"].startswith('build with render="sheet"')
    for code in _steer.CODES:
        assert g.guide_text(_steer.home_for(code)).strip(), code


# --- index, command line ------------------------------------------------------------------------------


def test_guide_packs_index() -> None:
    idx = _packs.guide_packs()
    assert [p["id"] for p in idx["purposes"]] == list(_packs.PURPOSE_IDS)
    assert [s["id"] for s in idx["styles"]] == list(_packs.STYLE_IDS)
    for p in idx["purposes"]:
        assert p["label"] and p["question"] and p["chapters"] and p["example"].endswith(".py")
        assert set(p["styles"]) == set(_packs.STYLE_IDS)
        for sid, info in p["styles"].items():
            assert info["words"] == _packs.words(p["id"], sid) <= _packs.WORD_LIMIT
            assert info["hosted_words"] <= info["words"]
    json.dumps(idx)


def test_cli_packs(capsys: pytest.CaptureFixture[str]) -> None:
    assert cli.main(["guide", "--packs"]) == 0
    assert json.loads(capsys.readouterr().out) == _packs.guide_packs()
    assert cli.main(["guide", "--pack", "prop", "--style", "toon"]) == 0
    assert capsys.readouterr().out == _packs.pack_text("prop", "toon")
    assert cli.main(["guide", "--pack", "level", "--style", "neutral", "--hosted"]) == 0
    assert capsys.readouterr().out == _packs.pack_text("level", "neutral", hosted=True)
    assert cli.main(["guide", "--pack", "dragon"]) == 2
    assert "Unknown guide pack" in capsys.readouterr().out
    assert cli.main(["guide", "--topic", "stone/cover"]) == 0
    assert capsys.readouterr().out == g.guide_text("stone/cover")


# --- MCP ------------------------------------------------------------------------------------------------


def _text(res) -> str:
    return "".join(b.text for b in res.content if hasattr(b, "text"))


def test_mcp_instructions_prompts_and_guide_packs() -> None:
    from meshwright import mcp_server

    instr = _packs.mcp_instructions(hosted=False)
    assert mcp.instructions == instr
    for text in (instr, _packs.mcp_instructions(hosted=True)):
        assert len(re.findall(r"[.!?](?:\s|$)", text)) <= 5
        assert "guide(pack=" in text and "handoff(" in text and "clean" in text
    assert mcp_server.mcp_instructions is _packs.mcp_instructions

    async def _run() -> None:
        prompts = {p.name: p for p in await mcp.list_prompts()}
        assert set(prompts) == {f"make_{p}" for p in _packs.PURPOSE_IDS}
        for name, pr in prompts.items():
            args = {a.name: a for a in pr.arguments or []}
            assert set(args) == {"request", "style"} and args["request"].required and not args["style"].required
        res = await mcp.get_prompt("make_level", {"request": "a ruined watchtower", "style": "painted"})
        msg = res.messages[0].content.text
        assert 'guide(pack="level", style="painted")' in msg and "Request: a ruined watchtower" in msg
        assert msg == _packs.opening_message("level", "a ruined watchtower", "painted")
        res = await mcp.get_prompt("make_prop", {"request": "a stool"})
        assert "ask me which" in res.messages[0].content.text

        tools = {t.name: t for t in await mcp.list_tools()}
        props = tools["guide"].input_schema["properties"]
        assert {"topic", "pack", "style"} <= set(props)
        desc = tools["guide"].description or ""
        assert "ask what the user is making" in desc.lower().replace("\n", " ")
        res = await mcp.call_tool("guide", {"pack": "character", "style": "toon"})
        assert _text(res) == _packs.pack_text("character", "toon")
        res = await mcp.call_tool("guide", {"topic": "rigs"})
        assert _text(res) == g.body("rigs")

    asyncio.run(_run())


# --- the skill --------------------------------------------------------------------------------------------


def test_committed_skill_matches_its_sources() -> None:
    stale = _skill.write(REPO_ROOT / "skills", check=True)
    assert not stale, f"skills/ is stale: run `uv run meshwright skill --out skills` ({stale})"


def test_skill_md_front_matter_and_word_limit() -> None:
    text = _skill.skill_md()
    front = text.split("\n---\n", 1)[0]
    assert front.startswith("---\nname: meshwright\ndescription: ")
    desc = front.split("description: ", 1)[1]
    assert "\n" not in desc and ": " not in desc and " #" not in desc, "a plain YAML scalar"
    assert 0 < len(desc) <= 1024
    assert _skill.skill_words() <= _skill.SKILL_WORD_LIMIT
    for needle in ("search_library", "critic", "handoff(asset)", "subagent", "house look", "exit rules"):
        assert needle in text
    for p in _packs.PURPOSE_IDS:
        assert f"references/{p}.md" in text
    files = _skill.files()
    assert set(files) == {"SKILL.md", *(f"references/{p}.md" for p in _packs.PURPOSE_IDS),
                          *(f"references/styles/{s}.md" for s in _packs.STYLE_IDS)}
    for rel, body in files.items():
        assert g.LOCAL_ONLY not in body, rel


def test_cli_skill_writes_and_checks(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    assert cli.main(["skill", "--out", str(tmp_path), "--check"]) == 1
    assert cli.main(["skill", "--out", str(tmp_path)]) == 0
    assert cli.main(["skill", "--out", str(tmp_path), "--check"]) == 0
    assert (tmp_path / "meshwright" / "SKILL.md").read_text(encoding="utf-8") == _skill.skill_md()
    (tmp_path / "meshwright" / "references" / "old.md").write_text("x", encoding="utf-8")
    assert cli.main(["skill", "--out", str(tmp_path), "--check"]) == 1
    capsys.readouterr()


# --- the handoff -----------------------------------------------------------------------------------------

_SCRIPT = '''# request: a small stool with three legs
# purpose: prop
# style: toon
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    seat = mw.cylinder(0.18, 0.04, color="#a0703c").place("bottom", at=(0, 0.42, 0))
    legs = [
        mw.rod((0.1 * x, 0.0, 0.1 * z), (0.08 * x, 0.42, 0.08 * z), 0.02, color="#7a5230").named(f"leg{i}")
        for i, (x, z) in enumerate([(1, 0), (-0.5, 0.87), (-0.5, -0.87)])
    ]
    return mw.asset("stool", seat.named("seat"), *legs)
'''


def _stool(tmp_path: Path) -> tuple[Path, Path]:
    script = tmp_path / "stool.py"
    script.write_text(_SCRIPT, encoding="utf-8")
    report = {
        "asset": "stool", "ok": True, "clean": False, "triangles": 400, "budget": 1000, "style": "toon",
        "errors": [],
        "warnings": [{"code": "floating_parts", "part": "leg1"}, {"code": "outline_gap", "part": "seat"}],
        "located": [{"id": "n1", "part": "seat", "script": "stool.py:8"}],
    }
    out = tmp_path / "out"
    out.mkdir()
    (out / "report.json").write_text(json.dumps(report), encoding="utf-8")
    os.utime(script, (1_000_000, 1_000_000))
    return script, out


def test_handoff_block(tmp_path: Path) -> None:
    script, out = _stool(tmp_path)
    notes = [{"id": "n1", "text": "rounder seat"}, {"id": "n2", "text": "done", "closed": True}]
    block = _handoff.handoff(script, out_dir=out, notes=notes)
    assert block == _handoff.handoff(script, out_dir=out, notes=notes), "deterministic"
    lines = block.splitlines()
    assert lines[0] == "meshwright handoff: stool"
    assert "request: a small stool with three legs" in lines
    assert 'purpose: prop | style: toon | pack: guide(pack="prop", style="toon")' in lines
    assert f"script: {script}" in lines
    assert "last build: ok, not clean, 400 triangles of 1000, style toon" in lines
    assert "warnings: floating_parts on leg1; outline_gap on seat" in lines
    assert "open notes (1):" in lines and '- n1: "rounder seat" (seat, stool.py:8)' in lines
    assert "done" not in block
    assert lines[-2].startswith("next: act on note n1")
    assert "def build(" not in block, "the local block gives the path, not the text"
    assert len(block.split()) <= 200

    hosted = _handoff.handoff(script, out_dir=out, notes=notes, hosted=True)
    assert "script: stool.py" in hosted and "```python\n" + _SCRIPT.rstrip("\n") + "\n```" in hosted
    assert str(tmp_path) not in hosted

    # Without notes the first warning is next, with the chapter to read.
    nxt = _handoff.handoff(script, out_dir=out).splitlines()[-2]
    assert nxt.startswith("next: fix the first warning (floating_parts on leg1)")
    assert 'read: guide(topic="checks/pitfalls")' in nxt
    # Notes from a file beside the script (the hook for a local notes store).
    (tmp_path / "stool.notes.json").write_text(json.dumps({"notes": [{"id": "n9", "text": "taller"}]}))
    assert '- n9: "taller"' in _handoff.handoff(script, out_dir=out)


def test_handoff_before_any_build_and_without_intent(tmp_path: Path) -> None:
    bare = tmp_path / "crate.py"
    bare.write_text("import meshwright as mw\n", encoding="utf-8")
    block = _handoff.handoff(bare, out_dir=tmp_path / "nowhere")
    assert "request: (not recorded" in block and "purpose: (not chosen" in block
    assert "last build: none yet" in block
    assert block.splitlines()[-2] == f'next: ask the user the purpose and the style, then build it: build("{bare}")'
    with pytest.raises(FileNotFoundError):
        _handoff.handoff(tmp_path / "missing.py")


def test_handoff_through_mcp_and_cli(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    script, out = _stool(tmp_path)

    async def _run() -> None:
        tools = {t.name: t for t in await mcp.list_tools()}
        assert "handoff" in tools and tools["handoff"].input_schema["required"] == ["asset"]
        res = await mcp.call_tool("handoff", {"asset": str(script), "out_dir": str(out)})
        assert _text(res) == _handoff.handoff(script, out_dir=out)
        res = await mcp.call_tool("handoff", {"asset": str(tmp_path / "nope.py")})
        assert _text(res).startswith("Error: script file not found")

    asyncio.run(_run())
    assert cli.main(["handoff", str(script), "--out", str(out), "--hosted"]) == 0
    assert capsys.readouterr().out == _handoff.handoff(script, out_dir=out, hosted=True)
