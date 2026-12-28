---
name: meshwright
description: Make real-time 3D assets (glTF) for games and renders with the meshwright engine. Ask what is being made and in what style, read the matching reference, write a Python asset script, build it with meshwright's MCP tools, look at the picture sheet, fix, and stop by the exit rules. Use when the user asks for a 3D model, prop, creature, building, rock, plant or showcase piece, or a model to 3D print.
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
| `prop` | A prop for my game: furniture, a container, a tool, a weapon, a sign | `references/prop.md` |
| `character` | A creature or character that moves: an animal, a monster, a person | `references/character.md` |
| `level` | A building, a kit piece, a terrain tile or a large set for a level | `references/level.md` |
| `nature` | Rocks, logs, plants or ground cover | `references/nature.md` |
| `showcase` | A hero piece seen close: a render, a portfolio piece, a product shot | `references/showcase.md` |

| Style | Looks like | Reference |
|---|---|---|
| `flat` | Plain flat colours, low-poly | `references/styles/flat.md` |
| `toon` | Cartoon: cel shading and outlines | `references/styles/toon.md` |
| `painted` | Hand-painted textures, chunky and stylised | `references/styles/painted.md` |
| `realistic` | Realistic PBR materials | `references/styles/realistic.md` |
| `neutral` | Plain material slots: my game engine does the look | `references/styles/neutral.md` |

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

Stop when the report is clean and the critic passes. Also stop after 8 builds or
3 critic rounds, whichever comes first, and say what is left: the warnings still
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
