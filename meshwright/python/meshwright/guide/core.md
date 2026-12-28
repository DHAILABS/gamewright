<!--
meshwright guide source: the core, served by guide() and guide(topic="core").
title: The core: mental model, conventions, most used calls, the loop and the table of chapters
guard: 2148
names: PointLike ColorLike ColorOrList PartLike

Maintainers (slices that add guide text):
- This file is the core. It must stay at most 2,200 words whatever its guard says (a test). New API
  text goes into the chapter that covers it (see CHAPTERS in python/meshwright/_guides.py and the
  table below), never here; the core only gets a row in the table for a new chapter, a line in
  "The most used calls" if a call becomes one of the most used, or an example or library
  entry in the lists at the end. Packs serve the core's opening (the loop) and its `model` section,
  with the compact reference (python/meshwright/_reference.py) in place of `calls`.
- docs/GUIDE.md and python/meshwright/_guide.md are generated: never edit them. After editing any
  file in python/meshwright/guide/, run `uv run python -m meshwright._guides` and commit the
  regenerated files with the source.
- Guards: `guard:` in each file's header is that file's word count when slice G split the guide
  plus 10%. A slice that adds text raises the guard of the file it changes by exactly the words it
  adds (`uv run python -m meshwright._guides` prints each file's count) and says so in its NOTES.
- `names:` lists the public names of `__init__.pyi` this file documents; every public name is
  listed in exactly one file (tests/test_guide_split.py). A slice adding a public name adds it to
  the `names:` of the chapter that documents it.
- A line true only for the local tools (a file path, `out_dir`, `beside`, the command line) ends
  with `<!-- local-only -->`, so the hosted service can drop it.
- A line `<!-- section: name -->` (never served) starts a named section: the guide packs take
  sections by name (python/meshwright/_packs.py) and build replies point to them
  (`guide(topic="shapes/seating")`, python/meshwright/_steer.py). Keep each marker on its own line
  before the heading it names; text added under a heading joins that section.
-->
# meshwright Scripting Guide

**meshwright** turns deterministic Python scripts into real-time glTF 2.0 (`.glb`) 3D assets, a
check report (`report.json`), a preview render (`<name>.png`), and a multi-view diagnostic sheet
(`<name>_sheet.png`).

**This is the core of the guide.** Read it all, then read the chapter for what you are making:
call `guide(topic="stone")`, using the table of chapters below.
On the command line: `--topic stone`. <!-- local-only -->
`guide(topic="all")` returns every chapter at once (long), `guide(topic="reference")` one line per
call; an unknown topic lists the topics.

## The Build-Look-Fix Loop

1. **Start from what exists:** call `search_library` first. Place an entry inside your asset
   with `mw.library().asset("barrel").build(seed).group("barrel_left")`, or copy the closest entry's
   or example's structure (`library`).
2. **Write the script**, starting with the lines `# request: ...`, `# purpose: ...`
   and `# style: ...` (`handoff(script)` reads them). Block out the big shapes first.
   Locally, save it as a `.py` file and pass its path to `build`. <!-- local-only -->
   On the hosted service there is no file: `build(script=...)` takes the script's text, so paste the
   whole script into every build, even after a small edit.
3. **Build** with `build(script, render="sheet")`. The reply puts `ok`, `clean`, `errors` and
   `warnings` first; `next` says what to fix first, `read` which chapter explains it.
   `render="focus: <part>"` frames one part close.
4. **Read `errors` and `warnings` first, then the sheet.** Fix the cause each one names; never
   remove detail to silence a warning, and use `mw.allow(..., reason=...)` only when the warning is
   what you want.
5. **Add detail, materials and style**, building after each step; compare `seeds=[0, 1, 2, 3]` lineups,
   the `far` tile and other styles where they matter.
6. **Stop when the report is clean and the sheet matches the request**, then add it to the
   library if it is reusable.

- **From a photo:** meshwright does not turn a photo into a model. Build from shapes with the
  photo's proportions; set it beside the sheet to compare (`checks`), or use it as a texture or
  decal (`pictures`).
- **To 3D print it:** `guide(pack="print")`: real size in millimetres, print checks, 3MF and STL.

<!-- section: calls -->
## The Most Used Calls

Each line names the chapter that documents the call in full; `guide(topic="reference")` gives every signature.

1. `mw.box(width, height, depth, *, color, bevel=..., round=...)`: a box centred at the origin (`shapes`).
2. `mw.cylinder(radius, height, *, color)` and `mw.lathe(profile, *, color, smooth=False, wall=...)`: turned solids (`shapes`).
3. `mw.asset(name, *parts, budget=..., palette=..., style="flat")`: what `build()` returns (`shapes`); a build's `style=` wins over the script's.
4. `mw.group(name, *items)`: names a set of parts and moves them together (`shapes`).
5. `shape.place(anchor, at=other.at(anchor))` and `shape.at(anchor)`: snap by named bounding-box anchors (`shapes`).
6. `shape.move(up=..., left=..., front=...)` and `shape.turn(degrees, about="up", around=None)` (`shapes`).
7. `shape.seat(on, at="top", uv=...)`: rest a part on any surface, turned to its normal (`shapes`).
8. `shape.flush(in_, inset=..., gap=...)`: size and fit a door, drawer or pane into an opening (`shapes`).
9. `mw.palette({...})` and `palette=` on the asset: named colours, `off_palette` check (`shapes`).
10. `mw.material("oak", tint=..., coating=..., wear=..., grime=...)`: what a surface is made of (`realistic`).
11. `shape.mirrored(across="left")`, `shape.repeat(count, toward=..., spacing=...)`, `shape.around(count)` (`shapes`).
12. `mw.merge(name, *shapes)`: many static pieces as one part (`shapes`).
13. `mw.path(...)` with `mw.tube(path, radius, ...)` or `mw.sweep(outline, path)`: curved parts (`curves`).
14. `shape.hinge(at, about, max=...)`, `shape.slider(toward, max=...)`, `mw.socket(name, at, facing=...)` (`joints`).
15. `mw.wall(start, end, height=..., thickness=..., openings=[mw.opening(...)])` and `mw.roof(on, pitch=..., thickness=...)` (`buildings`).
16. `mw.rock(width, height, depth, kind="boulder")`: a sculpted rock in one call (`stone`).
17. `shape.cover(color, kind="moss", ...)` and `shape.stain(color, from_ground=...)`: moss, lichen, snow, dust, soil (`stone`).
18. `mw.library()` with `lib.part(name)` / `lib.asset(name)`, after `search_library(...)` (`library`).
19. `mw.expect_contact(a, b)` and `mw.allow(check, part, reason=...)`: state what must hold, or why a warning is wanted (`shapes`).

**Styles and looks:** `style=` is one of `flat`, `toon`, `painted`, `realistic`, `neutral`; `look=` takes a named look or `mw.look(...)` with dials (`realism`, `age`, `stylise`, and fine dials such as `outline`, `saturation`, `warmth`) for anything between or beyond them (`looks`).

On the command line these tools are `meshwright build SCRIPT`, `meshwright guide --topic TOPIC` and `meshwright library search|show|add`. <!-- local-only -->

<!-- section: model -->
## Mental Model

1. **A script returns an `mw.Asset`.** Write a script defining `def build(seed: int) -> mw.Asset:`
   (or `def build() -> mw.Asset:`). Use `random.Random(seed)` for seeded variation: the same script
   and seed always give byte-identical output.
2. **Shapes are immutable values.** `Part`, `Group`, `Socket`, `Point`, `Color` and `Palette` are
   frozen: `.place(...)`, `.move(...)`, `.turn(...)`, `.hinge(...)` and the rest return a **new** object.
   Assign or chain the returned value.
3. **The centring rule.** Every primitive except `rod` (made in place from `start` to `end`) is made
   with the centre of its bounding box at `(0, 0, 0)`.
4. **Seat and fit before doing arithmetic.** `.seat(on=..., at=...)` rests a part on any surface,
   `.flush(in_=...)` fits a door, drawer or pane into an opening, and
   `.place(my_anchor, at=other.at(other_anchor))` snaps a part onto another's bounding-box anchor
   (ground the first at `mw.ORIGIN`).

## Coordinate Conventions

```python
import meshwright as mw
```

- **Units:** metres (`1.0` = 1 m); **angles:** degrees.
- **Frame:** glTF 2.0, right-handed: `up` is `+Y` (`y = 0` is the ground), `front` is `+Z`, and
  `left` is `+X`, the asset's **own** left, seen from inside it looking out of its front. Read
  "left" and "right" in a request that way unless it says otherwise.
- **What the camera shows:** the preview camera (`front left`: 35° from front toward the asset's left,
  30° up) looks *at* the asset's front, so **the asset's own `left` (`+X`) is on the right of the
  picture**, in `front left`, `front` and `top` alike.
- **Direction words vs anchor words.** `.move(...)`, `.turn(..., about=...)`, `.hinge(..., about=...)`,
  `.slider(toward=...)`, and `socket(..., facing=...)` use `up`/`down`; anchors use `top`/`bottom`.
- **Which way `turn` goes.** A positive turn is anticlockwise seen from the `about` side:
  `about="front"` leans the top toward the asset's right, `"left"` tips it forward, `"right"`
  back, and `"up"` swings the front toward the asset's left (+X goes to -Z); `"back"` and `"down"`
  turn the other way. It pivots on the bounding-box centre unless `around=` is given.
- **Argument types:** a `PointLike` is an `mw.Point` or an `(x, y, z)` tuple; a `ColorLike` is a
  `"#rrggbb"` string or an `mw.Color` (`ColorOrList`: one, or a list per side); a `PartLike` is a
  `Part`, `Group`, `Socket`, `Skeleton`, `Collider`, or a nested list or tuple of them.

## Reading the Report and the Sheet

- **`report.json`:** `ok` is `true` when `errors` is empty; `clean` is `true` when `errors` and
  `warnings` are both empty. Every warning has a `code`, usually a `part`, and a `class`: a
  `defect` blocks the library unless allowed, `advice` never does. Aim for `clean: true`. Every
  code is explained in the `checks` chapter.
- **The sheet** (`<name>_sheet.png`): row 1 shows `front left` (3/4 view), `front` and `left`
  (orthographic with a 0.1 m grid and the ground line); row 2 shows `back right`, `top` and
  `parts` (each part in a flat colour with a legend). Extra columns appear for joints (`moved`),
  `cutaway`, a `far` form and more. Read sizes and grounding off `front` and `left`, placement off
  `parts`. Every tile and single view is in the `checks` chapter.

<!-- section: table -->
## Table of Chapters

| If you are making ... | read chapter |
|---|---|
| anything: boxes, turned parts, placing, seating and fitting parts, mirroring, repeating, merging, palettes, wear chips and wraps, script assertions (a table, a stool, a barrel, a shelf); box modelling: panels, insets, bevelled edges, knife cuts, vents, rivets along edges (a safe, a strongbox, a machine, a panelled prop); dents, bulges, lattice bends, straps wrapped round a body (a dented churn) | `shapes` |
| anything that opens, slides, spins or carries attachments: doors, lids, drawers, wheels, sockets (a chest, a cabinet) | `joints` |
| curved parts: paths, tubes, sweeps, bends, chains, pipes, handles, spouts, railings (a teapot, a lamp post) | `curves` |
| buildings and kit pieces: walls with openings, boards, roofs, block courses, tiling, forms (`full`, `empty`, `broken`) | `buildings` |
| natural objects and stone: boulders, slabs, cairns, ruins, ice, broken columns, moss, lichen, snow, dust, soil stains, far forms | `stone` |
| many copies over a surface, the ground or a path: mushrooms on a log, pebbles and ferns, books on shelves | `scatter` |
| ground and terrain tiles: hills, dunes, erosion, paths, stream beds, splat layers, cliffs (a cliff path) | `terrain` |
| creatures and anything animated: bones, skinned lofts, poses, clips, walk cycles, filmstrips; fur, hair, feathers, whiskers | `creatures` |
| a person, a monster or a four-legged animal that moves: standard rigs, automatic skinning, ready-made walk, run, attack and die clips (a troll, a wolf) | `rigs` |
| smooth organic forms: blended bodies, limbs, fruit, bread, mushrooms, a tree, subdivision caps and hulls, remeshing | `organic` |
| a realistic look: materials (oak, granite, plastic, chrome, velvet), a parametric base, layers (a painted stripe, worn edges), coatings, wear, rust, PBR baking, UVs (a stove, a toolbox) | `realistic` |
| a hand-painted look: painted textures, baked light and brushwork, chunky proportions (a bucket, an axe) | `painted` |
| a cartoon look, or anything that glows: toon cel shading, outlines, glow and bloom, detail tags (a lantern, a toy) | `toon` |
| glass, liquids, lacquer and perforated metal: windows, bottles, potions, lamps, grilles | `glass` |
| soft goods: cloth, curtains, tablecloths, hammocks, banners, pillows, sacks, ropes, hoses | `soft` |
| pictures on an asset: image textures, decals, labels, emblems, signs | `pictures` |
| a look between or beyond the four styles, sliders, a house style (`storybook`, `gritty`, a look of your own) | `looks` |
| assets for a game engine: neutral style with plain material slots, collision, LOD, morph targets, lightmap UVs, instancing | `export` |
| print it, through a print service: a miniature, a terrain piece, a part at real size | `printing` |
| something from an existing model: importing a glb or OBJ, kitbashing, matching a reference | `models` |
| reusing and saving work: searching the library, importing parts, adding entries | `library` |
| any build: the sheet and every view, render modes, the command line and MCP options, every check in `report.json` and pitfalls | `checks` |

**Packs:** if you know what you are making and in what style, `guide(pack="prop", style="toon")`
serves this core with only the chapters for it, a worked example and a checklist. Purposes: `prop`,
`character`, `level`, `nature`, `showcase`; styles: `flat`, `toon`, `painted`, `realistic`, `neutral`.
A model to 3D print: `guide(pack="print")`. One line per call: `guide(topic="reference")`.
On the command line: `meshwright guide --pack prop --style toon`. <!-- local-only -->
Making a model for someone who uses a chat app: `meshwright guide --pack chat` (the text to paste into the chat). <!-- local-only -->

<!-- section: examples -->
## Examples and Library Entries Worth Copying

**Library entries** (`search_library`, `get_entry`): assets `table_square`, `bookshelf`,
`signpost`, `barrel`, `cabinet`, `gate`, `anvil_stump`, `loot_chest`, `boulder`, `cairn`,
`market_stall`, `toad`, `fox`, `bread_loaf`, `milk_churn`, `mossy_log`, `cliff_path`, `strongbox`,
`toy_robot`, `materials_zoo`, `rig_elf`, `rig_troll`, `rig_wolf`, `skeleton_duel`; parts `planked_top`, `leg_frame`, `banded_lathe`,
`hinged_lid`, `shrine_roof`.

**Examples** (in the engine's `examples/` folder):

- `examples/gate.py`: concave extruded arch (`mw.extrude`), tapered plinths, hinged gate leaf, lantern socket. <!-- local-only -->
- `examples/watchtower.py`: walls with openings (`mw.wall`, `mw.opening`), repeated crenellations, a cutaway interior and a shed roof (`mw.roof`). <!-- local-only -->
- `examples/fence.py`: seeded board runs with jitter (`mw.boards`), repeated posts (`repeat`), and a mirrored pair of hinged gate leaves (`mirrored`). <!-- local-only -->
- `examples/teapot.py`: smooth hollow lathe body & lid (`wall=`, `smooth=True`), tapered S-curve `tube` spout, swept `rect(..., round=)` handle, and `.smooth()`. <!-- local-only -->
- `examples/street_lamp.py`: rivets `along` a collar, a `bend` bracket arm and a `hang` chain with stamped links. <!-- local-only -->
- `examples/garden_gate.py`: arched stone wall (`opening(..., top="round"|"pointed")`) and hinged wrought-iron gate with an `arc`-swept top rail. <!-- local-only -->
- `examples/windmill.py`: sails via `around()` merged into one part (`mw.merge`), a `far()` form, and seeds varying the sails. <!-- local-only -->
- `examples/rock_pile.py`: displaced lathe boulders with moss `cover()` and a `far()` form (for one rock, `mw.rock`: `examples/boulder.py`). <!-- local-only -->
- `examples/strider.py`: two-legged walker with lofted skinned body (`mw.loft`, `.skin`), rigid parts on bones (`.on`), `mw.walk`, and a `stand` clip. <!-- local-only -->
- `examples/pump_jack.py`: oil pump with fixed A-frame and rocking beam on a looping keyframed clip. <!-- local-only -->
- `examples/snowy_roof.py`: pitched shelter with a soft snow `shell` cover, dusted stone footings, and icicles. <!-- local-only -->
- `examples/bookcase_module.py`: a 1 m tiled module (`tile=1.0`) with forms `full`, `empty` and `broken`. <!-- local-only -->
- `examples/brick_oven.py`: stone `blocks`, brick courses, `grime`, `streaks` and a rusted chimney. <!-- local-only -->
- More, each named in its chapter: `boulder.py`, `cairn.py`, `broken_column.py`, `ice_floe.py` (`stone`); `cliff_path.py` (`terrain`); `toolbox.py`, `park_bench.py` (`realistic`); `water_bucket.py`, `potion_shelf.py` (`painted`); `mailbox.py`, `toy_rocket.py` (`toon`); `potion_bottles.py`, `display_case.py` (`glass`); `tablecloth.py`, `hammock.py`, `garden_hose.py` (`soft`); `sea_chest.py`, `tea_tin.py` (`pictures`); `village_well.py`, `market_stall.py` (`export`); `toad.py`, `bread_loaf.py` (`organic`); `mossy_log.py`, `bookshelf_filled.py` (`scatter`); `shrine.py`, `saint_fit.py` (`models`). <!-- local-only -->
- Read any example with `guide(topic="gate.py")`: `gate.py`, `watchtower.py`, `fence.py`, `teapot.py`, `street_lamp.py`, `garden_gate.py`, `windmill.py`, `rock_pile.py`, `strider.py`, `pump_jack.py`, `snowy_roof.py`, `bookcase_module.py`, `brick_oven.py`, and those each chapter names.
