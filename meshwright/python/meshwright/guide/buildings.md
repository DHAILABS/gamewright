<!--
meshwright guide source: chapter "buildings", served by guide(topic="buildings").
title: Buildings and kit pieces: walls, openings, boards, roofs, block courses, tiling, forms
guard: 1295
names: Opening Course course blocks opening wall boards roof curved_roof .opening_point .ridge_point .texels .copy

Maintainers: new text on walls, openings, boards, roofs, block courses, tiling, forms, large
structures and modular kit pieces belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Buildings and Kit Pieces

**Use this when** making a building or part of one (a shed, a tower, a smokehouse, a dungeon wall
piece, a fence, a garden wall), a modular piece that tiles side by side, or an asset with forms
such as `full`, `empty` and `broken`. Examples: `examples/watchtower.py`, `examples/fence.py`,
`examples/garden_gate.py`, `examples/bookcase_module.py`, `examples/brick_oven.py`,
`examples/snowy_roof.py` (library entries `gate`, part `shrine_roof`).

<!-- section: walls -->
## Walls, boards, and roofs

Every call here takes `color=` or `material=` (`boards` takes `colors=`).

- `mw.opening(at, width, height, sill=...)` (an `mw.Opening`): a hole through a wall or board run, centred `at` m along
  the wall from its start, `height` tall to the apex, `sill` m above the base (`sill=0` is a doorway).
  `top` is `"flat"`, `"round"` (`rise=width/2`), `"pointed"` (Gothic) or `"segment"` (`rise=width/4`).
  Openings stay inside the wall and do not overlap.
- `mw.wall(start, end, height=..., thickness=..., openings=[...])`: a straight wall on the level line
  from `start` to `end` (the same `up` coordinate; its base sits there), centred on the line, with
  solid reveals in every opening.
  - **Which way a wall faces:** looking down from `start` toward `end`, its **front** is on your
    **right**. A wall from `(-2, 0, 2)` to `(+2, 0, 2)` faces **front (`+Z`)**; going round a room
    right-front → left-front → left-back → right-back → right-front makes every wall face outward.
  - `wall.opening_point(name, where="center")`: an anchor on the named opening's box (`"bottom"`,
    `"bottom_left_back"`, ...) for doors and shutters. A door that opens: fit the leaf with
    `.flush(in_=wall)` or place it at the opening, then `.hinge(at=door.at("back_left"), about="up",
    max=100)` (`joints`); a window is an opening with a `sill`, its pane in `glass`.
- `mw.boards(start, end, height=..., thickness=..., board_width=...)`: the same footprint, facing and
  openings as `wall`, from separate boards (`run="up"` upright, `run="along"` stacked), parts
  `<name>_1` to `<name>_n` from `start`; no two neighbours share a colour from `colors`. `jitter` (m)
  varies how far each stands out; `ragged` (m) lowers board tops at random, for fences, not under a roof.
- `mw.roof(on, pitch=..., thickness=...)`: seats on `on`'s bounds, its underside on their top edges;
  `pitch` in degrees, `overhang` past the gable ends, `eaves` (default `overhang`) past the eaves.
  `kind="gable"` (`ridge="left"`: `<name>_front` and `<name>_back`; `ridge="front"`: `_left`, `_right`)
  or `kind="shed"` (`<name>_slope`, rising toward `high`). `courses=n` makes stepped shingle courses
  (12 triangles each) from `colors`; `gables=<color>` fills the gable ends. `roof.ridge_point(where)`
  places ridge caps, vents or sockets.
- `mw.curved_roof(width, height)`: **use this when** a temple, pagoda, lantern or gazebo needs eaves
  that sweep up at the corners: a hip roof on a square, a `depth=` rectangle or a `sides=` polygon,
  with concave slopes (`curve`) and corner tips raised by `upturn` (35% of `height`) and out by
  `flare`. Seat its flat bottom with `.place("bottom", at=box.at("top"))`; `roof.at("top")` takes a
  finial, on a flat seat of radius `top=` if given.

<!-- section: courses -->
## Block courses

- `mw.blocks(start, end, height, courses=..., depth=...)`: a coursed block face (the facing rule and
  `openings` of `wall`); `courses` is a count or a bottom-up list of heights or
  `mw.course(height, stand_out=..., material=...)` (an `mw.Course`: a base course standing forward, a cap course of
  another colour or block length). `bond` is `"running"` (continues across tiled pieces), `"stack"`
  or `"random"`. Blocks sit `joint` m apart before a dark mortar core (`<name>_core`), merged per
  course into `<name>_c1`, `<name>_c2`, ...; `shades=[...]` gives each block one of these colours (no
  two neighbours alike); `texture` takes a kind (`"stone"`) or a dict (`{"kind": "stone", "scale": 0.5}`);
  `chip=0.02` bevels block corners about that many metres; `seed=` varies lengths and chips.

<!-- section: forms -->
## Forms and tiling

- **Forms:** Declare module-level `FORMS = ("full", "empty", "broken")` and accept `form: str = "full"`
  in `build(seed=0, form="full")` (and `far()` if present). Builds produce every form by default
  (pick subsets with CLI `--forms full,empty` or MCP `forms=[...]`), writing `<name>_<form>.glb`
  (`<name>.glb` stays the first form), per-form report entries, and a labelled **forms lineup**
  (`<name>_lineup.png`). Combines with `--seeds` (`<name>_<form>_s<seed>.glb`).
- **Tiling:** Pass `tile=<metres>` (and optional `overhang=[name, ...]`) to `mw.asset(...)` when
  copies sit side by side every `tile` m along left–right centred at `x = 0`. Adds a `tiled` sheet
  column (3 copies side by side; on tiled `FORMS` lineups, each form sits in the middle between two
  copies of the first form) and runs the `tile_seam` check: (a) non-overhang geometry stays within
  `±tile/2` (1 mm tolerance); (b) left and right end cross-sections match (≥ 0.97 overlap); (c) every
  texture's repeat divides `tile` (auto-fitted when `scale` is omitted; warns if an explicit `scale`
  cannot divide `tile`).

<!-- section: large -->
## Building Something Large, and Kit Pieces

**Large structures:**
1. **Set a triangle budget early** (`budget=8000`): a board or shingle course costs 12 triangles.
2. **Build the shell first** (slab, walls with openings, roof, `cutaway=<height>`), look at the sheet,
   then add cladding, shutters, rafters and fixtures.
3. **Group by storey or by side** (`walls`, `roof`, `interior_lower`), with `repeat()` and `mirrored()`
   for wings, rails, posts and double doors.

For **modular kit pieces** (bookcase bays, garden plinths, brick surrounds, timber modules):
1. **Lock the frame and `tile` length first.** Build the piece centred on `x = 0` spanning `[-tile/2, +tile/2]`,
   declare `tile=...`, and check the `tiled` sheet column and `tile_seam` before adding detail. Leave
   texture `scale` unset unless stretching the pattern—the engine auto-fits the repeat to divide `tile`.
2. **Lay courses next** (block walls meeting flush at a corner overlap: offset one 5 mm). Use `mw.blocks(..., courses=[mw.course(...), ...])` with `bond="running"` so
   base, middle, and cap courses align from the floor and continue seamlessly across tile seams.
3. **Add wear, grime, and forms last.** Apply `.texture(...)` before `.grime(...)` and `.streaks(...)`,
   add `.chip(...)` for worn pale corners, inspect `--render "uv front left"`, then declare `FORMS`
   (keeping each form's outer end cross-sections compatible with the first form) and check the tiled forms lineup.

<!-- section: rooms -->
## Large Sets and Rooms

A room, castle or valley shares one texture sheet (2048 px at `--quality final`), so spend it:
- `part.texels(weight=2)` (groups too) doubles a part's density on each side; give what the camera
  sees close (the microwave) 2 to 4, and plain walls, ground and backs 0.5. `weight=0` is a token.
- Equal pieces share one patch only as copies: make them with `part.copy()` (or `repeat`,
  `around`, `mirrored`); `part.texels(share=False)` opts out. Granite, sandstone, limestone,
  slate, `cover()`, `stain()`, decals and deposits never share; `report["atlas"]["sharing"]` says
  why each set did not. Copies keep only the shadows they all have.
- `mw.asset(..., texel_density=40)` sets the px/m weight-1 parts need at `final`;
  `report["parts"][i]["px_per_m"]` gives each part's.
- Faces inside other parts or pressed against them cost almost nothing, as do faces wholly below
  y = 0 on a part rising above it (8%); bevels fold onto their faces.
- Copies share the first copy's texture: make a striped tile a whole number of `mw.mask.stripes` periods.
- A room: `mw.asset(..., interior=True)` judges `hidden_parts` and `glow_unlit` from inside too;
  a list of points (`interior=[(0, 1.1, -1.7)]`) adds where the camera will stand.
- Ground slabs with a moat dug below y = 0 are the asset's own ground: the picture's floor drops
  under them and `sunk_too_deep` leaves them, and what lies in them, alone.

<!-- section: broken -->
## Broken Stone in Kit Pieces

`split` and `facet` are documented in the `stone` chapter.

To build a worn form of a tiled `mw.blocks(...)` wall without hand-boxing cracks or breaking `tile_seam`, target one interior block (`block=index`, ordered from `start` to `end`) of a course `Part`:

```python
c2 = wall.part("wall_c2").split(2, gap=0.006, seed=13, block=1, name="wall_c2")  # cracked block
c3 = wall.part("wall_c3").facet(2, depth=0.14, seed=21, block=1)                # knocked corner
worn = wall.replace("wall_c2", c2).replace("wall_c3", c3)
```

- Splitting an interior block with a thin `gap` keeps outer faces flush, preserves textures, UVs, and `chip()` bevels, and leaves both tile ends untouched so `tile_seam` stays clean.
- Drop one half with `c2.without("wall_c2_2")` to leave an angled broken stub instead of a missing-block hole. Cracking a tiled cap box with `.split(2, gap=0.006)` likewise cuts through the interior while keeping both tile end profiles intact.
