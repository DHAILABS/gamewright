"""Slice 36: a skill built from the packs (the backlog's A3).

A skill is a folder with a `SKILL.md` (YAML front matter `name` and `description`, then the method),
read by Claude Code and other agents that follow the Agent Skills format. It sits beside the MCP
tools: they do the work, and the skill says how to go about it.

`meshwright skill --out DIR` writes `DIR/meshwright/SKILL.md`, `references/<purpose>.md` (that
purpose's pack without a style) and `references/styles/<style>.md` (each style's chapters and
checks), all generated from the guide's sources through `meshwright._packs`. `--check` compares
without writing. One generated copy is committed under `skills/meshwright/` (hosted text: no lines
marked local-only), so the website can offer it for download.
"""

from __future__ import annotations

import sys
from pathlib import Path

from meshwright import _guides as g
from meshwright import _packs

NAME = "meshwright"
SKILL_WORD_LIMIT = 1500
MAX_ROUNDS = 8
MAX_CRITIC_ROUNDS = 3

_DESCRIPTION = (
    # A plain YAML scalar: no ": " and no " #" inside (a test).
    "Make real-time 3D assets (glTF) for games and renders with the meshwright engine. Ask what is "
    "being made and in what style, read the matching reference, write a Python asset script, build it "
    "with meshwright's MCP tools, look at the picture sheet, fix, and stop by the exit rules. Use when "
    "the user asks for a 3D model, prop, creature, building, rock, plant or showcase piece, or a "
    "model to 3D print."
)


def skill_md() -> str:
    purposes = "\n".join(
        f"| `{p.id}` | {p.question} | `references/{p.id}.md` |" for p in _packs.PURPOSES
    )
    styles = "\n".join(
        f"| `{s.id}` | {s.question} | `references/styles/{s.id}.md` |" for s in _packs.STYLES
    )
    return f"""---
name: {NAME}
description: {_DESCRIPTION}
---

# meshwright: making a 3D asset

meshwright turns a deterministic Python script into a glTF asset (`.glb`), a check report and a
picture sheet. The MCP tools do the work (`build`, `guide`, `search_library`, `get_entry`,
`handoff`, `looks`); this skill says how to go about it. Make one asset at a time.

## 1. Ask the purpose and the style

Unless the request already says, ask the user what they are making and in what style, with these
choices. If the project has a house style (a `house_style.json` beside the scripts, or a library
entry of kind `house_style` named with `build(house_style=NAME)`), every script that sets no look
takes its look and palette: do not ask the style, use `mw.house("<role>")` for colours and check
builds with `house_style_check`; without one, `house_style(step="looks")` sets one up. If the
project has a house look instead (a `looks/house.json`, or `looks("house")` finds one), build with
`look="house"` and take its style, without asking.

| Purpose | For | Reference |
|---|---|---|
{purposes}

| Style | Looks like | Reference |
|---|---|---|
{styles}

A model to 3D print (a gift, a holder, a part at real size): read `guide(pack="print")` instead,
and build with `print="3mf"` and `render="sheet,print"`. Every call in one line each:
`guide(topic="reference")`.

## 2. Search the library first

Call `search_library("<the thing, in a few words>")`. If an entry is close, `get_entry(name)`
shows its script and sheet: copy its structure, or reuse its parts with `mw.library()`. Never
start from nothing when something close exists.

## 3. Read the purpose's reference

Read `references/<purpose>.md` in full, then `references/styles/<style>.md`. Together they are the
pack `guide(pack="<purpose>", style="<style>")` serves: the core, the chapters for this purpose, a
worked example and a checklist. Fetch anything else only when you need it: `guide(topic="soft")`
for a chapter, `guide(topic="shapes/dents")` for one section.

## 4. Build, look at the sheet, fix the first problem, build again

1. Start the script with three comment lines, `# request: ...`, `# purpose: ...` and
   `# style: ...`, so a handoff can pass the asset on.
2. Block out the big shapes first and build: `build(script, render="sheet")`.
3. Read the reply: `ok`, `clean`, `errors`, `warnings`, then `read` (the guide section that
   explains each code) and `next` (the one thing to do now). Fix the first problem it names;
   read the section it points to when the fix is not obvious.
4. Look at the sheet: sizes against the grid in `front` and `left`, every part where it belongs in
   `parts`, the whole in `front left`. Compare it with the request, word by word.
5. Build again after every change. Change one thing per round while fixing, so you can tell what
   helped. Add detail, materials and the style once the big shapes are right.
6. Never remove detail to silence a warning. Use `mw.allow(check, part, reason=...)` only when the
   warning describes what the request wants.

## 5. Ask a critic

When the report is clean and you think the sheet matches the request, start a fresh subagent and
give it only the request and the sheet (the picture, or its path): not the script, not your
reasoning. Ask it:

> Here is a request for a 3D asset and the sheet of what was built (several views, with a 0.1 m
> grid and a parts view). Does the asset match the request? Answer PASS, or list at most three
> problems you can see on the sheet, most important first, each in one line.

Fix what it lists, build, and ask a new critic, never the same one.

## 6. Stop by the exit rules

Stop when the report is clean and the critic passes. Also stop after {MAX_ROUNDS} builds or
{MAX_CRITIC_ROUNDS} critic rounds, whichever comes first, and say what is left: the warnings still
open, the critic's points not fixed, and why. Do not keep turning things for taste.

## 7. One asset per subagent, started from a handoff

For several assets, give each its own subagent with a clean context. Start it from a handoff:
`handoff(asset)` returns one short block with the request, the purpose, the style and the pack, the
script, the last report's summary, open notes and the next step. For a new asset, write the request,
purpose and style yourself. Give the subagent the block and this skill; it returns the script's
path, the last report's summary and what is left.

Do the same for yourself when your context runs long, or the user comes back to an asset another
day: call `handoff(asset)` and start a new conversation from its block.

## Notes from the user

A user can click a spot on a model and leave a note; open notes come with the handoff and with
`build` (as `located`). Act on a note at its `script` line, keep the part's name, build with the
notes as `marks=` to check the change, and close the note.
"""


def files(*, hosted: bool = True) -> dict[str, str]:
    """Every file of the skill, by its path inside `meshwright/`."""
    out = {"SKILL.md": skill_md()}
    for p in _packs.PURPOSES:
        out[f"references/{p.id}.md"] = _packs.pack_text(p.id, None, hosted=hosted)
    for s in _packs.STYLES:
        out[f"references/styles/{s.id}.md"] = _packs.style_text(s.id, hosted=hosted)
    return out


def skill_words() -> int:
    """Words of SKILL.md's method (the front matter not counted)."""
    text = skill_md()
    return g.word_count(text.split("\n---\n", 1)[1])


def write(out: str | Path, *, hosted: bool = True, check: bool = False) -> list[Path]:
    """Write (or with `check`, compare) the skill under `out/meshwright/`; return the stale paths."""
    root = Path(out) / NAME
    want = files(hosted=hosted)
    stale: list[Path] = []
    for rel, text in want.items():
        path = root / rel
        current = path.read_text(encoding="utf-8") if path.is_file() else None
        if current != text:
            stale.append(path)
            if not check:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
    if root.is_dir():
        for path in sorted(root.rglob("*.md")):
            if path.relative_to(root).as_posix() not in want:
                stale.append(path)  # a file the sources no longer make
                if not check:
                    path.unlink()
    return stale


def repo_skill_dir() -> Path:
    return Path(__file__).resolve().parent.parent.parent / "skills"


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    check = "--check" in args
    out = repo_skill_dir()
    if "--out" in args:
        out = Path(args[args.index("--out") + 1])
    stale = write(out, hosted="--local" not in args, check=check)
    if check and stale:
        print("stale: " + ", ".join(str(p) for p in stale), file=sys.stderr)
        return 1
    if stale:
        print("wrote: " + ", ".join(str(p) for p in stale))
    return 0


if __name__ == "__main__":
    sys.exit(main())
