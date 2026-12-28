"""Slice 31: a printable model from any chat app: the print pack for chats and the copy-back block."""

from __future__ import annotations

import asyncio
import importlib.util
import json
import re
import subprocess
import sys
from pathlib import Path

import pytest

import meshwright as mw
from meshwright import _chat
from meshwright import _guides as g
from meshwright import _packs

REPO = Path(__file__).resolve().parent.parent
EXAMPLE = REPO / "examples" / "print_coat_hook.py"
FIRST_LINE = "Paste this into your chat, then say what you want to make."
GUIDE_CALL = 'guide(topic="'
URL_RE = re.compile(r"https://github\.com/DHAILABS/gamewright/blob/main/meshwright/python/meshwright/guide/([a-z0-9_/]+)\.md")


# --- the core for chats --------------------------------------------------------------------------


@pytest.mark.parametrize("process", [None, *_chat.PROCESSES])
def test_chat_core_is_within_its_limits(process: str | None) -> None:
    text = g.guide_text(pack="print", for_chat=True, process=process)
    n = g.word_count(text)
    assert n <= _chat.CORE_WORD_LIMIT, f"the core for chats is {n} words, over {_chat.CORE_WORD_LIMIT}"
    assert text.splitlines()[0] == FIRST_LINE
    assert g.LOCAL_ONLY not in text and GUIDE_CALL not in text and "<!--" not in text
    assert 'mw.asset("model"' in text and "```python" in text
    proc = process or "fdm"
    _, wall, detail, _ = _chat.PROCESSES[proc]
    assert f'process="{proc}"' in text and f"at least {wall:g} mm thick" in text and f"{detail:g} mm" in text


def test_design_step_comes_first_and_is_short() -> None:
    secs = _chat.chat_sections()
    assert g.word_count(secs["design"]) <= _chat.DESIGN_WORD_LIMIT
    text = g.guide_text(pack="chat")
    assert text.index("say what you want to make") < text.index("agree on the design") < text.index("answer format")
    assert "If you can make images" in text and "If you cannot make images" in text and "SVG" in text


def test_chat_source_guard_and_header() -> None:
    h = _chat.chat_header()
    assert int(h["guard"]) >= g.word_count(_chat.chat_body()), "raise guard: in guide/chat/chat.md by the words added"
    assert set(_chat.chat_sections()) == {"opening", "design", "answer", "shapes", "joining", "reading"}


def test_chat_core_names_only_calls_that_exist() -> None:
    body = _chat.chat_body()
    for name in set(re.findall(r"\bmw\.([A-Za-z_]+)", body)):
        assert hasattr(mw, name), f"chat.md names mw.{name}, which does not exist"
    box = mw.box(0.01, 0.01, 0.01, color="#808080")
    for name in set(re.findall(r"\b(?:part|a|b)\.([a-z_]+)\(", body)):
        assert hasattr(box, name), f"chat.md names part.{name}(), which a Part does not have"


SHAPES_SCRIPT = '''
import meshwright as mw
MM = 0.001

def build(seed: int) -> mw.Asset:
    base = mw.box(60 * MM, 4 * MM, 40 * MM, color="#3070c0", round=1 * MM).named("base").place("bottom", at=mw.ORIGIN)
    post = mw.cylinder(4 * MM, 30 * MM, color="#3070c0").named("post").place("bottom", at=base.at("top")).move(down=1 * MM)
    cup = mw.lathe([(5 * MM, 0), (8 * MM, 10 * MM), (9 * MM, 20 * MM)], color="#e0a030", smooth=True, wall=2 * MM)
    cup = cup.named("cup").place("bottom", at=post.at("top")).move(down=1 * MM)
    sign = mw.extrude([(0, 0), (20 * MM, 0), (10 * MM, 15 * MM)], 3 * MM, color="#ffffff", round=0.5 * MM).named("sign")
    sign = sign.place("bottom", at=base.at("top")).move(left=18 * MM, down=1 * MM)
    rod = mw.rod((-20 * MM, 3 * MM, 0), (-20 * MM, 20 * MM, 0), 2 * MM, color="#ffffff").named("rod")
    arm = mw.tube(mw.path((0, 25 * MM, 0), (0, 28 * MM, 10 * MM), (0, 32 * MM, 15 * MM)), 2 * MM, color="#3070c0").named("arm")
    loop = mw.tube(mw.ring((25 * MM, 8 * MM, 0), 5 * MM, about="front"), 1.5 * MM, color="#3070c0").named("loop")
    rim = mw.sweep(mw.rect(2 * MM, 3 * MM), mw.path((-28 * MM, 5 * MM, -18 * MM), (28 * MM, 5 * MM, -18 * MM),
                   (28 * MM, 5 * MM, 18 * MM), (-28 * MM, 5 * MM, 18 * MM), smooth=False, closed=True), color="#202020").named("rim")
    peg = mw.sweep(mw.circle(1 * MM), mw.path((10 * MM, 4 * MM, 10 * MM), (10 * MM, 9 * MM, 10 * MM)), color="#202020").named("peg")
    stud = mw.box(4 * MM, 3 * MM, 4 * MM, color="#202020").place("bottom", at=base.at("top")).move(front=12 * MM, down=1 * MM)
    studs = stud.named("stud").repeat(3, toward="left", spacing=8 * MM)
    other = stud.named("other").move(left=10 * MM).mirrored(across="left")
    ring = stud.named("ringstud").move(front=-24 * MM).around(6)
    tilted = rod.turn(10, about="front").named("tilted")
    merged = mw.merge("bits", other, tilted)
    return mw.asset("model", base, post, cup, sign, rod, arm, loop, rim, peg, studs, ring, merged,
                    print=mw.print(process="fdm"))
'''


def test_every_shape_in_the_chat_core_builds(tmp_path: Path) -> None:
    from meshwright._runner import run_build

    script = tmp_path / "shapes.py"
    script.write_text(SHAPES_SCRIPT, encoding="utf-8")
    report, _ = run_build(script, out_dir=tmp_path / "out", render="none")
    assert report["ok"], report["errors"]
    assert "print" in report


def test_process_numbers_match_the_printing_chapter() -> None:
    body = g.body("printing")
    found = {
        m.group(1): (float(m.group(2)), float(m.group(3)))
        for m in re.finditer(r"`([a-z_]+)` \((?:wall )?([\d.]+)(?: mm)?, (?:detail )?([\d.]+)", body)
    }
    for name, (_, wall, detail, _) in _chat.PROCESSES.items():
        assert found.get(name) == (wall, detail), (name, found.get(name))


def test_links_name_chapters_that_exist() -> None:
    for pid in _packs.ALL_PURPOSE_IDS:
        text = g.guide_text(pack=pid, for_chat=True)
        topics = URL_RE.findall(text)
        assert topics, pid
        for t in topics:
            t = t.rstrip("/.")
            assert t in g.CHAPTERS or g.is_section(t), f"{pid}: link to {t!r}, which is not a chapter"
    core = g.guide_text(pack="print", for_chat=True)
    assert set(URL_RE.findall(core)) >= set(g.CHAPTERS), "every chapter is one link away"


def test_base_url_in_either_form() -> None:
    a = g.guide_text(pack="print", for_chat=True, base_url="https://example.org/docs")
    assert "https://example.org/docs/printing" in a and "meshwright.app" not in a
    b = g.guide_text(pack="print", for_chat=True, base_url="https://example.org/guide?topic={topic}")
    assert "https://example.org/guide?topic=printing" in b
    assert _chat.link("printing/checks", "https://x.org/g/") == "https://x.org/g/printing/checks"


def test_inline_printing_for_chats_without_links() -> None:
    plain = g.guide_text(pack="print", for_chat=True)
    full = g.guide_text(pack="print", for_chat=True, inline="printing")
    assert "Processes and Print Checks" not in plain and "Processes and Print Checks" in full
    assert "(included below)" in full and GUIDE_CALL not in full
    assert g.LOCAL_ONLY not in full
    with pytest.raises(ValueError):
        g.guide_text(pack="print", for_chat=True, inline="nonsense")


def test_chapter_pages_for_chats() -> None:
    for t in g.CHAPTERS:
        page = g.guide_text(t, hosted=True, for_chat=True)
        assert GUIDE_CALL not in page and g.LOCAL_ONLY not in page
        assert page.strip(), t


def test_pack_chat_is_the_print_pack_for_chats() -> None:
    assert g.guide_text(pack="chat") == g.guide_text(pack="print", for_chat=True)
    assert g.guide_text(for_chat=True) == g.guide_text(pack="chat")
    for pid in _packs.ALL_PURPOSE_IDS:
        for sid in (None, *_packs.STYLE_IDS):
            text = g.guide_text(pack=pid, style=sid, for_chat=True)
            assert text.splitlines()[0] == FIRST_LINE
            assert g.word_count(text) <= _packs.WORD_LIMIT
            assert g.LOCAL_ONLY not in text and GUIDE_CALL not in text
    assert "Unknown guide pack" in g.guide_text(pack="nope", for_chat=True)


# --- the print pack (slice 36's form) ------------------------------------------------------------


@pytest.mark.parametrize("sid", [None, *_packs.STYLE_IDS])
def test_print_pack_is_within_the_budget(sid: str | None) -> None:
    assert _packs.is_known("print", sid)
    text = _packs.pack_text("print", sid)
    assert g.word_count(text) <= _packs.WORD_LIMIT
    assert "print_coat_hook.py" in text and "# Printing Through a Print Service" in text
    assert g.LOCAL_ONLY not in _packs.pack_text("print", sid, hosted=True)


def test_guide_packs_index_lists_print_beside_the_game_purposes() -> None:
    idx = _packs.guide_packs()
    assert [p["id"] for p in idx["purposes"]] == list(_packs.PURPOSE_IDS)
    more = {p["id"]: p for p in idx["more_purposes"]}
    assert set(more) == {"print"} and "chat" in more["print"] and "prompt" not in more["print"]


def test_print_example_builds_clean_and_prints_for_fdm(tmp_path: Path) -> None:
    from meshwright._runner import run_build

    report, _ = run_build(EXAMPLE, out_dir=tmp_path, render="none")
    assert report["ok"] and report["clean"], (report["errors"], report["warnings"])
    pr = report["print"]
    assert pr["process"] == "fdm"
    assert not [w for w in pr["warnings"] if not w.get("advice")]
    assert len(pr["objects"]) == 1


# --- the copy-back block -------------------------------------------------------------------------


SCRIPT = """import meshwright as mw
MM = 0.001

def build(seed: int) -> mw.Asset:
    plate = mw.box(50 * MM, 3 * MM, 20 * MM, color="#3070c0").named("plate")
    letters = mw.box(30 * MM, 0.2 * MM, 8 * MM, color="#ffffff").named("letters")
    peg = mw.cylinder(1 * MM, 6 * MM, color="#ffffff").named("peg")
    return mw.asset("model", plate, letters, peg)
"""


def _report(**kw):
    rep = {
        "ok": True,
        "clean": False,
        "errors": [],
        "warnings": [],
        "size_m": {"width": 0.05, "height": 0.023, "depth": 0.02},
        "print": {
            "process": "resin",
            "process_what": "the print shop's resin",
            "size_mm": [50.0, 20.0, 23.0],
            "limits_mm": {"min_wall": 0.8, "min_detail": 0.3},
            "parts": [{"name": "letters", "thinnest_mm": 0.3, "relief_mm": 0.2}],
            "warnings": [
                {"code": "print_overhang", "class": "print", "advice": True, "parts": ["plate"], "area_mm2": 12.0},
                {"code": "print_thin_wall", "class": "print", "advice": False, "parts": ["letters"]},
                {"code": "print_floating", "class": "print", "advice": False, "parts": ["peg"]},
            ],
        },
    }
    rep.update(kw)
    return rep


def test_block_says_built_size_checks_and_restates_the_format() -> None:
    rep = _report()
    rep["warnings"] = [
        {"code": "floating_parts", "class": "defect", "clusters": [{"parts": ["peg"]}, {"parts": ["plate", "letters"]}]},
        rep["print"]["warnings"][1],
        {"code": "coplanar_overlap", "class": "defect", "parts": ["plate", "letters"]},
    ]
    text = _chat.for_chat(rep, script_text=SCRIPT)
    lines = text.rstrip("\n").splitlines()
    assert lines[1] == "It built."
    assert "50 mm wide, 20 mm deep and 23 mm tall" in text
    assert "letters (script line 6) is 0.3 mm thin; the print shop's resin needs walls of at least 0.8 mm" in text
    assert "peg (script line 7)" in text
    assert text.count("peg") == 1, "the loose peg is said once (print check), not twice"
    assert "Two faces of plate (script line 5), letters (script line 6)" in text
    # Order: real print checks, then other warnings, then advice-free tail; advice after real checks.
    assert text.index("Too thin") < text.index("Advice:") < text.index("Two faces")
    assert lines[-1] == _chat.FORMAT_LINE and 'mw.asset("model", ...)' in lines[-1]
    assert "Compare the model's picture" in text
    for jargon in ("glb", "STL", "mesh", "guide(topic"):
        assert not re.search(rf"\b{re.escape(jargon)}\b", text), jargon


def test_block_quotes_notes_with_part_and_line() -> None:
    rep = _report()
    rep["print"]["warnings"] = []
    rep["clean"] = True
    rep["located"] = [
        {"id": "n1", "text": "make the letters bigger", "part": "letters", "script": "tag.py:6"},
        {"id": "n2", "text": "rounder corners", "part": "plate", "script": None},
        {"id": "n3", "text": "here?", "error": "locate: no point given"},
    ]
    text = _chat.for_chat(rep, script_text=SCRIPT)
    assert 'Note n1: "make the letters bigger", on the part letters; made at script line 6: letters = mw.box(' in text
    assert 'Note n2: "rounder corners", on the part plate; made at script line 5' in text
    assert 'Note n3: "here?" (the point could not be found' in text
    assert "It is ready to print." in text


def test_block_for_a_script_that_fails() -> None:
    rep = {
        "ok": False,
        "errors": [{"code": "script_error", "message": "NameError: name 'cub' is not defined", "line": 6}],
        "warnings": [],
    }
    text = _chat.for_chat(rep, script_text=SCRIPT)
    assert "It did not build" in text
    assert "script line 6: letters = mw.box(" in text and "NameError" in text
    assert "Size:" not in text and "Compare" not in text
    assert text.rstrip("\n").splitlines()[-1] == _chat.FORMAT_LINE


def test_block_is_cut_from_the_least_important_end() -> None:
    rep = _report()
    rep["warnings"] = [{"code": "hidden_parts", "class": "defect", "part": f"part_{i}"} for i in range(300)]
    text = _chat.for_chat(rep, script_text=SCRIPT)
    assert len(text) <= _chat.BLOCK_CHAR_LIMIT
    assert "Too thin" in text and "more notes left out" in text
    assert text.rstrip("\n").splitlines()[-1] == _chat.FORMAT_LINE
    huge = {"ok": False, "errors": [{"code": "script_error", "message": "x" * 20000, "line": 1}], "warnings": []}
    t2 = _chat.for_chat(huge)
    assert len(t2) <= _chat.BLOCK_CHAR_LIMIT and t2.rstrip("\n").splitlines()[-1] == _chat.FORMAT_LINE


def test_block_carries_a_quote_as_one_line() -> None:
    rep = _report()
    rep["print"]["quote"] = {"total": 120, "currency": "NOK", "material": "PLA", "example": True}
    assert "Printed in example PLA: about NOK 120." in _chat.for_chat(rep)
    rep["print"]["quote"] = {"text": "Printed in example resin: about NOK 300"}
    assert "Printed in example resin: about NOK 300." in _chat.for_chat(rep)


def test_block_without_print_asks_for_it() -> None:
    rep = _report()
    del rep["print"]
    text = _chat.for_chat(rep)
    assert "50 mm wide, 20 mm deep and 23 mm tall" in text
    assert 'print=mw.print(process="fdm")' in text


# --- the worker, the command line and MCP --------------------------------------------------------


TAG = """import meshwright as mw

MM = 0.001


def build(seed: int) -> mw.Asset:
    plate = mw.box(50 * MM, 3 * MM, 20 * MM, color="#3070c0", name="plate").place("bottom", at=mw.ORIGIN)
    letters = mw.box(30 * MM, 0.2 * MM, 8 * MM, color="#ffffff", name="letters").place("bottom", at=plate.at("top"))
    peg = mw.cylinder(1 * MM, 6 * MM, color="#ffffff", name="peg").move(up=20 * MM)
    return mw.asset("model", plate, letters, peg, print=mw.print(process="fdm"))
"""


def test_worker_for_chat_with_a_note(tmp_path: Path) -> None:
    script = tmp_path / "tag.py"
    script.write_text(TAG, encoding="utf-8")
    pts = tmp_path / "pts.json"
    pts.write_text(json.dumps([{"id": "n1", "point": [0.0, 0.003, 0.0], "text": "thicker please"}]), encoding="utf-8")
    out = tmp_path / "out"
    proc = subprocess.run(
        [sys.executable, "-m", "meshwright._worker", "--script", str(script), "--out", str(out), "--render", "none",
         "--locate", str(pts), "--for-chat"],
        capture_output=True, text=True, timeout=300,
    )
    assert proc.returncode == 0, proc.stderr
    rep = json.loads((out / "report.json").read_text())
    text = rep["for_chat"]
    assert (out / "for_chat.txt").read_text() == text and rep["files"]["for_chat"] == str(out / "for_chat.txt")
    assert 'Note n1: "thicker please"' in text and "script line" in text
    assert "letters (script line 8) stands only 0.2 mm out" in text
    assert "peg (script line 9)" in text and "Not joined to the rest" in text
    assert "50 mm wide" in text and text.rstrip("\n").splitlines()[-1] == _chat.FORMAT_LINE
    # Without the flag nothing changes.
    out2 = tmp_path / "out2"
    subprocess.run([sys.executable, "-m", "meshwright._worker", "--script", str(script), "--out", str(out2),
                    "--render", "none"], capture_output=True, text=True, timeout=300)
    rep2 = json.loads((out2 / "report.json").read_text())
    assert "for_chat" not in rep2 and "for_chat" not in rep2["files"] and not (out2 / "for_chat.txt").exists()


def test_worker_for_chat_on_a_failing_script(tmp_path: Path) -> None:
    script = tmp_path / "bad.py"
    script.write_text(TAG.replace('place("bottom", at=mw.ORIGIN)', 'place("bottom back", at=mw.ORIGIN)'), encoding="utf-8")
    out = tmp_path / "out"
    subprocess.run([sys.executable, "-m", "meshwright._worker", "--script", str(script), "--out", str(out),
                    "--render", "none", "--for-chat"], capture_output=True, text=True, timeout=300)
    text = json.loads((out / "report.json").read_text())["for_chat"]
    assert "It did not build" in text and "script line 7" in text and "bottom_back" in text


def test_cli_guide_pack_chat_and_build_for_chat(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    from meshwright.cli import main

    assert main(["guide", "--pack", "chat"]) == 0
    assert capsys.readouterr().out == g.guide_text(pack="print", for_chat=True)
    assert main(["guide", "--pack", "print", "--for-chat", "--process", "resin", "--inline", "printing",
                 "--base-url", "https://x.org/g/"]) == 0
    out = capsys.readouterr().out
    assert out == g.guide_text(pack="print", for_chat=True, process="resin", inline="printing", base_url="https://x.org/g/")
    assert main(["guide", "--topic", "printing", "--for-chat"]) == 0
    assert GUIDE_CALL not in capsys.readouterr().out
    assert main(["guide", "--pack", "chat", "--process", "plastic"]) == 2
    capsys.readouterr()
    script = tmp_path / "tag.py"
    script.write_text(TAG, encoding="utf-8")
    code = main(["build", str(script), "--out", str(tmp_path / "out"), "--render", "none", "--for-chat"])
    out = capsys.readouterr().out
    assert code == 0 and out.startswith("Notes from meshwright") and out == (tmp_path / "out" / "for_chat.txt").read_text()


def test_mcp_guide_and_build_for_chat(tmp_path: Path) -> None:
    from meshwright.mcp_server import mcp

    script = tmp_path / "tag.py"
    script.write_text(TAG, encoding="utf-8")

    async def _run() -> None:
        tools = {t.name: t for t in await mcp.list_tools()}
        assert {"for_chat", "base_url", "process", "inline"} <= set(tools["guide"].input_schema["properties"])
        assert "for_chat" in tools["build"].input_schema["properties"]
        res = await mcp.call_tool("guide", {"pack": "print", "for_chat": True})
        assert "".join(b.text for b in res.content if hasattr(b, "text")) == g.guide_text(pack="print", for_chat=True)
        res = await mcp.call_tool("build", {"script": str(script), "out_dir": str(tmp_path / "o"), "render": "none",
                                            "for_chat": True})
        texts = [b.text for b in res.content if getattr(b, "type", "") == "text"]
        assert len(texts) == 2 and texts[1].startswith("Notes from meshwright")
        assert texts[1] == (tmp_path / "o" / "for_chat.txt").read_text()

    asyncio.run(_run())


# --- the harness for the coordinating session's loop ---------------------------------------------




