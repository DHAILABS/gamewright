# meshwright guide pack: level piece

**This pack** is the guide cut to what you are making. Purpose: A building, a kit piece, a terrain tile or a large set for a level.
It covers walls, openings, roofs, block courses, tiling and forms, kit pieces, large sets and rooms, terrain tiles, scatter, and game-engine export. It leaves out moving parts, curves, box modelling, creatures, organic forms, sculpted rocks, moss and snow cover, soft goods, glass, pictures and the library.
Read it all once, then build; fetch other chapters (`guide(topic="soft")`) or sections (`guide(topic="shapes/dents")`) only when needed.
The script's first lines: `# request: ...`, `# purpose: level`, `# style: ...`.
To 3D print it, read `guide(pack="print")`: millimetres, print checks, 3MF.
No style was chosen: ask the user, or use the project's house style (`house_style.json`, `guide(topic="looks/house")`), then fetch the style's chapter (styles: `flat`, `toon`, `painted`, `realistic`, `neutral`; `guide(pack="level", style="toon")` serves the pack with it).

In this pack: the core's loop, the calls the pack uses, the core's conventions, the pack's chapters, the worked example `cliff_path.py` and a checklist.

---

# meshwright Scripting Guide

**meshwright** turns deterministic Python scripts into real-time glTF 2.0 (`.glb`) 3D assets, a
check report (`report.json`), a preview render (`<name>.png`), and a multi-view diagnostic sheet
(`<name>_sheet.png`).

**This is the core of the guide.** Read it all, then read the chapter for what you are making:
call `guide(topic="stone")`, from the pack's list of chapters below.
`guide(topic="all")` returns every chapter at once (long), `guide(topic="reference")` one line per
call; an unknown topic lists the topics.

## The Build-Look-Fix Loop

1. **Start from what exists:** call `search_library` first. Place an entry inside your asset
   with `mw.library().asset("barrel").build(seed).group("barrel_left")`, or copy the closest entry's
   or example's structure (`library`).
2. **Write the script**, starting with the lines `# request: ...`, `# purpose: ...`
   and `# style: ...` (`handoff(script)` reads them). Block out the big shapes first.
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

## Compact Reference: the Calls in This Pack

One line per call: positional arguments, then the main keywords after `*` (`=` gives a short default, `…` means more keywords exist), then what it returns. `shape.` is a method of a `Part` and a `Group`; Sockets, Colliders and blob shapes also take `.at`, `.place`, `.move`, `.turn` and `.mirrored`. Every call that makes a part also takes `name=`. Sizes are metres and angles degrees; a name ending in `_mm` is millimetres.

**Most used**

- `mw.box(width, height, depth, *, color, material, taper, bevel, round=False, wall, open) → Part`: `bevel` or `wall`, not both
- `mw.cylinder(radius, height, *, sides, color, material, cap_color) → Part`: 8 to 48 sides by radius unless `detail=` or `sides=` sets them
- `mw.lathe(profile, *, sides, smooth=False, wall, color, material, cap_color) → Part`
- `mw.asset(name, *parts, budget, palette, style="flat", look, clips, collision, lod, far, tile, apart, interior, print, …) → Asset`
- `mw.group(name, *parts, loose=False) → Group`
- `shape.place(anchor, at) → same kind`
- `shape.at(anchor="center") → Point`
- `shape.move(*, up=0.0, down=0.0, left=0.0, right=0.0, front=0.0, back=0.0) → same kind`
- `shape.turn(degrees, about="up", around) → same kind`
- `shape.seat(on, at="top", uv, *, along, axis="up", clearance=0.0, spin=0.0) → same kind`
- `shape.flush(in_, *, inset=0.0, gap=0.0, at) → same kind`
- `mw.palette(source) → Palette`
- `mw.material(base, *, tint, coating, wear=0.0, grime=0.0, glow, clarity, cutout, scale=1.0, …) → Material`: `base` is a material name (`"oak"`, `"steel"`), not a colour (that is `tint=`); `glow=` with `glow_strength=` emits
- `shape.mirrored(across="left", *, at) → same kind`
- `shape.repeat(count, *, toward, spacing) → same kind`
- `shape.around(count, *, about="up", at, start=0.0) → same kind`
- `mw.merge(name, *shapes) → Part`
- `mw.library(path) → Library`
- `lib.part(name) → Callable[..., Part | Group]`
- `lib.asset(name) → ModuleType`
- `asset.group() → Group`
- `mw.expect_contact(a, b, *, max_gap=0.001) → Expectation`
- `mw.allow(check, part, *, reason) → Allowance`

**shapes**

- `mw.rod(start, end, radius, *, sides=8, color, material) → Part`
- `mw.extrude(outline, depth, *, color, material, bevel, round=False, wall, open) → Part`
- `mw.merge_by_bone(*shapes) → list[Part]`
- `mw.build_seed() → int`
- `mw.expect_gap(a, b, *, axis, min_gap=0.0, max_gap) → Expectation`
- `mw.expect_within(inner, outer, *, margin=0.0) → Expectation`
- `mw.allow_overlap(a, b, reason) → Allowance`
- `shape.scale(x, y, z, *, around) → same kind`
- `shape.named(name) → same kind`
- `shape.smooth(crease=40.0) → same kind`
- `part.edge(which) → Path`
- `part.band(lower, upper, *, thickness, color, material) → Part`
- `shape.gradient(start_color, end_color, *, along="up", start=0.0, end=1.0) → same kind`
- `shape.face_point(face, uv) → Point`
- `shape.chip(amount, *, count, size=0.02, edges="corners", corners=0.5, seed) → same kind`
- `part.union(other) → Part`
- `part.intersect(other, *, cap_color, cap_material) → Part`
- `part.extrude(faces, distance, *, taper=0.0, steps=1, material) → Part`
- `rng.jitter(value, amount) → float`
- `rng.pick(seq, *, not_) → _T`
- `rng.shades(colors, n) → list[_T]`

**joints**

- `mw.socket(name, at, *, facing="up") → Socket`
- `shape.hinge(at, about, *, max, min=0.0) → same kind`

**curves**

- `mw.path(*points, smooth=True, closed=False) → Path`

**buildings**

- `mw.course(height, *, stand_out=0.0, color, material, texture, block_length) → Course`
- `mw.blocks(start, end, height, *, courses, depth, color, material, shades, block_length, joint=0.012, …) → Group`
- `mw.opening(at, width, height, *, sill=0.0, top="flat", rise) → Opening`
- `mw.wall(start, end, *, height, thickness, color, material, openings) → Part`
- `mw.boards(start, end, *, height, thickness, board_width, colors, material, run="up", gap=0.0, …) → Group`
- `mw.roof(on, *, pitch, thickness, color, material, overhang=0.0, kind="gable", ridge="left", courses=0, …) → Group`
- `mw.curved_roof(width, height, *, depth, sides=4, upturn, curve=0.4, flare=0.1, thickness, top, …) → Part`
- `shape.texels(*, weight, share) → same kind`
- `shape.copy() → same kind`
- `part.opening_point(name, where="center") → Point`
- `group.ridge_point(where="center") → Point`

**scatter**

- `mw.scatter(items, *, over, along, count, density, spacing=0.0, seed, scale=1.0, pile=False, …) → Group | Part`

**terrain**

- `mw.terrain(width, depth, *, kind="hills", height=1.0, seed, path, path_width=1.0, cliffs, paint, tile=False, …) → Part | Group`
- `mw.splat(*, angle=35.0, noise=0.5, …) → Splat`
- `mw.carve(path, *, width, depth, kind="path") → Carve`
- `mw.cliff(path, height, depth=1.2, *, seed, strata=0.5, ledges=2, rocks=6, overhang=0.2, facing="front", taper=True, …) → Cliff`
- `shape.height_at(x, z) → float`

**export**

- `mw.collider(shape, *, kind) → Collider`: a Group is merged into one Part first
- `shape.collide(kind) → same kind`
- `part.morph(name, target, *, scale, anchor="bottom", at, radius) → Part`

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

## Chapters in This Pack

They follow the core, in this order: `shapes/primitives, shapes/mirroring, shapes/palettes, shapes/seating, shapes/grouping`; `buildings/walls, buildings/courses, buildings/forms, buildings/large, buildings/rooms`; `scatter`; `terrain/tiles, terrain/splat, terrain/cliffs`; `export/game`. Anything else is one call away, `guide(topic=...)`: `joints`, `curves`, `stone`, `creatures`, `rigs`, `organic`, `realistic`, `painted`, `toon`, `glass`, `soft`, `pictures`, `looks`, `printing`, `models`, `library`, `checks`.

---

# Shapes and Placement

**Use this when** making anything: every asset starts from these primitives, anchors and fitting
calls. Read `joints` for moving parts and `curves`
for curved parts. Examples: the bookshelf and barrel below (library entries `bookshelf`,
`signpost`, `barrel`, `table_square`, parts `planked_top`, `leg_frame`, `banded_lathe`).
Every maker also takes `material=mw.material(...)` in place of `color=` (`realistic`).

*This pack takes the sections `primitives`, `mirroring`, `palettes`, `seating`, `grouping` of this chapter; the rest (`wear`, `editing`, `dents`, `cuts`, `examples`): `guide(topic="shapes/<section>")` or `guide(topic="shapes")`.*

## Primitives

- `mw.box(width, height, depth)`: centred at the origin (`width` left–right, `height` up–down,
  `depth` front–back). `taper` scales the top face in width and depth (`s`, or `(w, d)`). `bevel=b` chamfers every edge;
  `round=r` rounds them (or `round=True` with `bevel=b`; not a numeric `round` with `bevel`). `wall=t`
  (not with `bevel`) hollows it, `open` naming the open side (`"top"`, `"front"`, ...).
  `box.edge("top_front")` returns a straight `Path` along a named edge.
- `mw.lathe(profile)`: turned about `up`, centred at the origin whatever the profile's heights (they shape it, not place it). `profile` is `(radius, height)` pairs
  bottom to top (`radius=0` makes a tip) **or** a `Path` (`x` radius, `y` height). `smooth=True` curves
  through the points; `wall=t` hollows a vessel open at the top, with a floor `t` thick (a profile
  starting at radius 0 makes a round-bottomed flask). Heights may turn back down (a recessed lid, a
  rolled rim) if the line never crosses itself.
  **Radius means apothem** (`sides` a multiple of 4 gives exactly `2 * radius` across, a flat side to
  the front). `sides` comes from `detail` (below). `color` takes one colour or a list per side;
  `cap_color` colours the caps.
- `mw.cylinder(radius, height)` is `mw.lathe([(radius, 0), (radius, height)])`.
- `part.band(lower, upper, thickness=...)` wraps a `lathe` or `cylinder` between two heights from its
  profile's bottom, standing out `thickness` m.
- `mw.rod(start, end, radius)`: a straight rod in place from `start` to `end` (`sides=4` is square).
- `mw.extrude(outline, depth)`: a 2D simple polygon (`(left, up)` points) pushed `depth` m, centred on
  the outline's bounding box (its own coordinates do not place it); self-intersections are refused.
  `bevel`/`round` work on the front and back edges, or `wall` with `open="front"` or `"back"`.

## Mirroring, repetition, merging, and seeds

- `shape.mirrored(across="left")` reflects a part, group or socket across the plane through `at`;
  normals stay outward, and sockets and joints reflect too (a mirrored door still opens outward).
  Names swap `left`/`right` (or `front`/`back`), else take `_mirror`, unless `name=` is given.
- `shape.repeat(count, toward=..., spacing=...)`: copies `spacing` m apart in a group named
  `<shape name>_row`, parts `<part>_1` to `<part>_n`.
- `shape.around(count)`: copies evenly round 360° about `about` through `at`, from `start`°, in a
  group `<base>_ring`. Ring or `.along()` one part twice and the names collide: pass `name=`.
  `ring.without("box_2")` drops a copy.
- `mw.merge(name, *shapes)`: one part (one node, one mesh, a primitive per material), one part to the
  checks. Refuses joints, sockets, skinned chains and mixed bones; `mw.merge_by_bone(*shapes)` gives
  one part per bone, and `part.bone` names a part's bone. Pieces that float are `floating_pieces`;
  glow is kept when every piece glows alike. Faces inside others stay; `a.union(b)` makes one solid.
- **Seeds:** `mw.build_seed()` is the active seed; `rng = mw.Random(mw.build_seed())` adds
  `rng.jitter(value, amount)`, `rng.pick(seq, not_=...)` and `rng.shades(colors, n)`. With `seed=None`,
  `boards()`, `roof()`, `displace()` and `cover()` derive theirs from the build seed and the name.

## Palettes and colours

```python
pal = mw.palette({"wood": "#7a5a3a", "iron": "#2e2e30"})
pal = mw.palette("palette.json")  # path resolved relative to the script's folder
c = pal["wood"]                   # or pal.wood -> mw.Color
```

- `mw.palette(...)` returns an immutable `mw.Palette` (`.name`, `.colors`).
- A palette JSON file is `{name: "#rrggbb", ...}` or `{"name": ..., "colors": {name: "#rrggbb"}}`.
- `mw.Color` has `.name`, `.hex`, and `str(c) == c.hex`. Every colour argument takes a hex `str`
  or an `mw.Color`.
- Pass `palette=pal` to `mw.asset(...)` to warn (`off_palette`) on colours outside `pal`. glTF
  materials are named after the colour's palette name (`wood`), else `color_rrggbb`.
- `shape.gradient(start_color, end_color, *, along="up", start=0.0, end=1.0) -> Self`
  Blends `start_color` to `end_color` across bounds along `along` (`start`/`end` fractions). Exports
  per-vertex `COLOR_0` (Godot shows it natively).

## Seating, Fitting, and Script Assertions

```python
knob = knob.seat(on=door, at="front", uv=(0.8, 0.5))   # touch surface, turned to normal
lid  = lid.seat(on=box, at="top")                      # centred and resting on top
door = door.flush(in_=frame, inset=0.002, gap=0.003)   # sized and placed to fill opening
p    = box.face_point("front", (0.25, 0.75))           # surface Point with .normal

mw.expect_contact(knob, door)
mw.expect_gap(door, frame, axis="x", min_gap=0.001, max_gap=0.004)
mw.expect_within(oil, font, margin=0.0)
mw.allow_overlap(haft, head, reason="haft passes through the steel eye")
mw.allow("floating_parts", orb, reason="levitating rune stone")
mw.allow("tips_over", reason="hangs from a wall")       # no part: the whole asset
```

- `shape.seat(on, at="top", uv=...)` turns `axis` to the surface normal at face `at` and `uv` (or a
  ray from point `at` along `along`), then moves out by the shape's own extent plus `clearance`
  (negative sinks it), with `spin`° about the normal. Works on boxes, lathes, lofts and displaced
  stone. `uv` runs from the asset's right to its left (u) and bottom to top (v).
- `shape.flush(in_, inset=..., gap=...)` finds the opening in `in_` (a frame, carcass or wall
  opening), sizes the shape to fill it with `gap` per side, and sets its face flush or `inset` m
  back; no opening raises `ValueError`. A `gap` touches nothing: hang it on a `.hinge` within 1 cm.
- `shape.face_point(face, uv)` is the exact surface `Point`, with `.normal`.
- **Assertions (`expect_contact`, `expect_gap`, `expect_within`, each an `mw.Expectation`):** in
  `report["expectations"]` with `passed` and `measured_m`; a failure is a build error. Assert what the
  request needs (door clearance, liquid inside glass), not numbers the script just computed.
- **Allowances (`allow`, `allow_overlap`, each an `mw.Allowance`):** exempt the check a warning
  names in `code` (`"floating"`: all floating checks), with a `reason`, in `report["allowances"]`.
  Name the floating parts themselves; a whole-asset warning takes no part.

## Grouping, detail, shading, points, and shared members

- `mw.group(name, *items)` and `mw.asset(name, *items)` take parts, groups, sockets, skeletons or
  nested lists. Unnamed parts get names (`box_1`). `cutaway=<m>` adds cutaway tiles.
  `apart=True` says the items are separate things on the ground (a still life, a stall's goods), so
  `floating_parts` stays quiet. In the script `look=` wins over `style=`; a build's `style=` or `look=`
  wins over both.
  - **`detail`**: `"low"` = **22.5° / 16 sides**, `"medium"` = **15° / 24 sides**, `"high"` =
    **7.5° / 48 sides**. With `detail=None`, `lathe`/`cylinder`/`rod` take 8 to 48 sides by radius, and curves, tubes,
    sweeps and arches use `"medium"`. `sides=` always wins.
  - **`shading`** is `"flat"`; `shape.smooth(crease=40)` (or `shading="smooth"`) averages normals
    across edges under `crease` degrees and keeps sharper ones.
- `mw.Point(x, y, z)` and `mw.ORIGIN`: `.x/.y/.z`, `.move(...)`, `+`/`-` with points or tuples, `*`/`/`
  by a number, unpacking and `==`.
- Every `Part` and `Group` has `.name`, `.bounds`, `.size`, `.at(anchor)`, `.place(anchor, at)`, `.move(...)`,
  `.turn(...)` and `.named(name)`.
- `.scale(x, y=None, z=None)`: one factor or one per axis, about `around` (the centre); joints,
  sockets, skins and morphs scale too. Factors are positive (`.mirrored` flips).
- Anchors: `"center"`, or 1–3 of `top`/`bottom`, `left`/`right`, `front`/`back` joined by `_` in any
  order (`"bottom_front_left"`).

- **Never compute half-heights by hand.** Use `.place("bottom", at=mw.ORIGIN)` and
  `b.place("bottom", at=a.at("top"))`. Anchors include every move so far; on a turned part, `"bottom"` is its lowest point after the turn.

---

# Buildings and Kit Pieces

**Use this when** making a building or part of one (a shed, a tower, a smokehouse, a dungeon wall
piece, a fence, a garden wall), a modular piece that tiles side by side, or an asset with forms
such as `full`, `empty` and `broken`. Examples: `examples/watchtower.py`, `examples/fence.py`,
`examples/garden_gate.py`, `examples/bookcase_module.py`, `examples/brick_oven.py`,
`examples/snowy_roof.py` (library entries `gate`, part `shrine_roof`).

*This pack takes the sections `walls`, `courses`, `forms`, `large`, `rooms` of this chapter; the rest (`broken`): `guide(topic="buildings/<section>")` or `guide(topic="buildings")`.*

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

## Block courses

- `mw.blocks(start, end, height, courses=..., depth=...)`: a coursed block face (the facing rule and
  `openings` of `wall`); `courses` is a count or a bottom-up list of heights or
  `mw.course(height, stand_out=..., material=...)` (an `mw.Course`: a base course standing forward, a cap course of
  another colour or block length). `bond` is `"running"` (continues across tiled pieces), `"stack"`
  or `"random"`. Blocks sit `joint` m apart before a dark mortar core (`<name>_core`), merged per
  course into `<name>_c1`, `<name>_c2`, ...; `shades=[...]` gives each block one of these colours (no
  two neighbours alike); `texture` takes a kind (`"stone"`) or a dict (`{"kind": "stone", "scale": 0.5}`);
  `chip=0.02` bevels block corners about that many metres; `seed=` varies lengths and chips.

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

---

# Scatter: Many Copies Over a Surface

**Use this when** an asset needs many small copies of a few things: mushrooms on a log, pebbles, ferns or leaves on the ground, books along shelves, studs over a panel. One `mw.scatter(...)` spaces, filters, turns, sinks and shares them; never place dozens of copies in a loop. See `examples/mossy_log.py` (library entry `mossy_log`) and `examples/bookshelf_filled.py`.

```python
fungi = mw.scatter([big, small], over=log, facing="sides", mask="not cover",
                   clusters=(4, 0.12), count=32, scale=(0.75, 1.25), align=0.35, seed=seed)
pebbles = mw.scatter(pebble_kinds, region=1.0, avoid=log, count=30, merge=True, seed=seed)
books = mw.scatter(books, along=[line_1, line_2], over=[shelf_1, shelf_2], turn=0, sink=0)
```

- `mw.scatter(items, *, over=None, region=None, at=None, along=None, density=None, count=None, spacing=0.0, facing=None, within=45, height=None, slope=None, mask=None, avoid=None, scale=1.0, align=1.0, turn=180, tilt=0, sink=0.02, clusters=None, weights=None, merge=False, name=None, seed=None, pile=False) -> Group | Part`
  - Where: `over=part` (or a list) on its surface; `region=(width, depth)` or `region=radius` on the ground round `at`; `along=path` (or a list) one after another, +X along the path, resting on `over`.
  - How many: fills (Poisson disc) unless `count=` or `density=` (per m², per m along a path). `spacing` is the gap between footprints (seen from above: a tree's crown, not its trunk), so copies never meet at `spacing >= 0`; below 0 they overlap and `scatter_overlap` says so. For fruit heaped in a crate use `pile=True` (with `over=`): each copy drops onto those below. `weights` picks among `items`.
  - Filters: `facing` (a direction or `"sides"`) within `within`°, `height=(lo, hi)` (world `y`, m), `slope=(lo, hi)`°, `mask="cover"|"stain"|"not cover"|"not stain"` or an `mw.image` seen from the top (white keeps), `avoid=` parts (no copy inside or under them, judged up a tall copy's height), `clusters=(n, radius)`.
  - Each copy turns to the surface by `align` (0 upright, 1 along the normal), spins up to `turn`°, leans up to `tilt`°, takes one of four sizes in `scale=(lo, hi)`, and sinks `sink` of its height (more where it overhangs a curve).
  - Copies share one mesh per item and size (glTF instances); the budget counts each mesh once (`report["scatter"]`). `merge=True` returns one Part: use it for `mw.rock` pebbles, which never instance. Alike parts of a group item are joined into one mesh. `report["budget_triangles"]` is what the budget judges.
  - Same seed, same copies; the default seed comes from `name` (default `<over>_scatter`). Copies are named `<name>_<item>_<n>`.

Checks: `scatter_floating` (a copy off its surface), `scatter_overlap` (copies through each other), `scatter_empty` (under half placed; says which filter took them), `scatter_short` (under 90% placed), `hidden_parts` (only copies hidden whole, one line per scatter). The parts tile lists one line per scatter. A ground scatter makes the ground hold what rests on it (`floating_parts`). Toon outlines every copy: raise `outline_budget=`.

---

# Terrain: Ground Tiles, Paths and Cliffs

**Use this when** making ground: a hillside, dunes, a rocky slope, terraces, a game terrain tile,
a path or stream bed, a cliff face, or ground for props to stand on. Use `mw.terrain(...)`, not a
displaced box. Example: `examples/cliff_path.py` (library entry `cliff_path`).

```python
face = mw.cliff([(-3.3, 1.3), (-0.4, -0.4), (2.9, -2.6)], height=2.1, seed=seed)
ground = mw.terrain(8.0, 8.0, kind="hills", height=0.6, rise=3.4, seed=seed, erosion=0.5,
                    path=[(-2.9, 4.0), (0.2, 0.75), (4.0, -1.5)], cliffs=[face],
                    paint=mw.splat(grass="up", rock="steep", dirt="path", scree="foot"))
post = post.place("bottom", at=mw.Point(x, ground.height_at(x, z), z))
vale = mw.terrain(8.0, 8.0, height=0.5, seed=seed, base=0.1,   # a path and a stream, builds clean
                  path=[mw.carve([(-4.0, 1.0), (4.0, -1.0)], width=1.0),
                        mw.carve([(-1.0, 4.0), (1.0, -4.0)], width=0.8, depth=0.25, kind="stream")],
                  paint=mw.splat(grass="up", dirt="path", gravel="stream"))
```

*This pack takes the sections `tiles`, `splat`, `cliffs` of this chapter; the rest (`rules`): `guide(topic="terrain/<section>")` or `guide(topic="terrain")`.*

## Tiles, Paths and Heights

- **`mw.terrain(width, depth=None, *, kind="hills", height=1.0, seed=None, erosion=0.0, tile=False, rise=0.0, ...)`**
  returns a Part named `ground`: a heightfield of `kind` `flat`, `hills`, `dunes`, `rocky` or
  `terraces`, `height` metres of relief plus `rise` toward the back, with seeded hydraulic and
  thermal `erosion` (`0..1`). It is closed into a slab down to `y = 0` (`base=False` for an open
  sheet; `base=0.1` keeps 0.1 m of slab under the deepest carve and stands the tile on `y = 0`, so it needs no raising by hand); `cell=` sets grid spacing (default `max(width, depth) / 64`, kept within 0.04 to 0.5 m). With `cliffs=` it returns a Group: `ground`, each cliff, and
  `cliff_rocks`.
- **A patch that is not a square:** `depth=` gives a rectangle. For a round or irregular patch,
  trim the closed tile with a closed outline, painted or not:
  `ground.intersect(mw.cylinder(4.5, 3.0, sides=48).place("bottom", at=mw.ORIGIN), cap_color="#5b4a3a")`
  (`cap_color=` colours the cut sides).
- **Tiling:** `tile=True` makes opposite edges meet, and meet every other seed of the same kind,
  size and height, so seeds mix freely; `tile="left"` repeats left-right only (for a hillside with
  `rise`). The `tile_seam` check reports a step over 1 mm. A terrain tiles by `tile=True` alone: do
  not also pass `mw.asset(tile=)`.
- **Paths:** `path=` takes `(x, z)` pairs (cut `path_width` wide, 1.0 m, and `path_depth` deep,
  0.12 m), `(x, y, z)` points or
  an `mw.path` (the bed follows their height), or `mw.carve(points, width=, depth=,
  kind="stream")` values. Cross a tiled edge square to it, at the same place on both sides. Where a path crosses a stream the stream wins; `kind="ford"` paves a crossing.
- **`flatten=`** levels the ground under Parts, Groups or `(x, z, radius)` circles.
- **`heights=`** replaces the noise with your own ground: a function `(x, z) -> y` or rows of
  heights (back edge first, each from -x to +x). `blend=` sets how far `flatten` blends (0.6 m);
  a circle's fourth value `(x, z, radius, y)` sets its height (with `base=`, raised with the tile). For a peak too steep for a
  heightfield, `mw.cage(vertices, faces)` takes your own triangles.
- **`part.height_at(x, z)`** gives the highest surface of any Part or Group at `(x, z)` (quick
  after the first call on a shape). `place("foot", at=...)` puts the middle of a shape's lowest
  corners there, so a leaning trunk stands on its foot.

## Splat Layers

- **`mw.splat(**layers, angle=35, noise=0.5)`:** each layer is a rule (`up`, `steep`, `path`,
  `stream`, `low`, `high`, `hollow`, `ridge`, `foot`, `base`) or `(rule, mw.material(...))`. Built-in
  names `grass`, `meadow`, `moss`, `dirt`, `mud`, `rock`, `scree`, `gravel`, `sand`, `snow` bring
  their own materials, never reported `off_palette`; recolour one with `grass=("up",
  mw.material("soil", tint=pal.moss))`. Boundaries are cut through the triangles, so every style shows them.
- **Scatter masks:** `mw.scatter(..., over=ground, mask=["not stream", "not path"])` keeps copies off
  a layer, named or by its rule; `mask="grass"` keeps them on it.

## Cliffs

- **`mw.cliff(path, height, depth=1.2, *, seed, strata=0.5, ledges=2, rocks=6, overhang=0.2,
  facing="front", taper=True, sink=0.3, budget=2500, fill=None, material=None)`** is a sculpted rock face along `path` (layered strata, flat-topped ledges,
  baked detail, an outward lean), tapering into the slope at its ends, with fallen rocks kept off
  paths. Its plan wanders from `path` with buttresses and gullies, seeded. The terrain pulls its ground to the cliff's foot in front and to its top behind, so they
  meet with no gap. A cliff is cut flush with the tile's walls; `taper=False` keeps its full
  height to its ends, and `fill=` (metres) stops the raised ground behind it short of the edge. Returns a `Cliff` for `cliffs=` (`Splat` and `Carve` likewise).
- **Game engines:** ground and cliffs collide as meshes under `collision="auto"`; add `lod=[...]`
  for detail levels.

---

# Game-Engine Export: the Neutral Style, Collision, LOD, Morphs, Lightmap UVs, and Instancing

*This pack takes the sections `game` of this chapter; the rest (`neutral`): `guide(topic="export/<section>")` or `guide(topic="export")`.*

## Game-Engine Export — Collision, LOD, Morph Targets, Lightmap UV2, and Instancing

**Use this when** the asset goes into Godot 4 or another engine and needs collision, LODs, blend shapes, lightmap UVs or instancing. See `examples/market_stall.py` (library entry `market_stall`).

```python
awning = awning_calm.morph("wind", awning_gust).collide("convex")
flap = mw.box(1.0, 0.08, 0.6, color="#b04030").morph("open", lambda p: p.bend(35, along="front", toward="up"))
sack = sack.morph("squash", scale=(1.1, 0.8, 1.1))
breeze = mw.clip("breeze", 2.0, morphs={"wind": [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]})
col = mw.collider(mw.box(1.2, 0.8, 0.6, color="#888"), name="counter_col")
return mw.asset(
    "market_stall", ..., col,
    style="neutral", clips=[breeze],
    collision="auto", max_colliders=16,
    lod=[1.0, 0.5, 0.25, 0.1], lightmap_uv=True,
)
```

- **Collision:** `collision="auto"` (solid props, architecture) picks a box, capsule or convex hull per part, merges touching shapes up to `max_colliders` (16) and skips `.detail("fine")` parts (`toon`) and thin trim inside a larger part's box (hoops, bands); a box over 4 m² never wraps open space under a roof. Override with `.collide("box" | "capsule" | "convex" | "mesh" | "none")` or pass a hand-made `mw.collider(part or group, name=...)` (an `mw.Collider`, placed like a part) to `mw.asset`. Godot 4 imports `StaticBody3D` + `CollisionShape3D` (`OMI_physics_body`, `OMI_physics_shape`). `--render collision`; checks `collision_missing`, `collision_loose`.
- **LOD:** `lod=[1.0, 0.5, 0.25, 0.1]` (optional `lod_distances=[...]`) writes one glb per level, keeping UVs and materials: level 0 is `<name>.glb`, the middle levels `<name>_lod1.glb`, `_lod2.glb`, ..., and the last level `<name>_far.glb` (so `lod=[1.0, 0.5, 0.2]` gives `_lod1` and `_far`); `report["lod"]` lists each level's `file`, `--render lod`.
- **Morph targets:** `part.morph(name, fn_or_part)` or `part.morph(name, scale=...)` (`at=(x, y, z), radius=r` swells one region), animated by `mw.clip(name, seconds, morphs={...})`; Godot blend shapes, `--render morphs`. Skinned morphs export on the skeleton's mesh. Sparse accessors are the default; pass `dense_morphs=True` on `mw.asset(...)` for dense keys.
- **Lightmap UVs:** `lightmap_uv=True` exports non-overlapping `TEXCOORD_1` (4 px margin), checked by `lightmap_uv_overlap`.
- **Instancing** is on (`instancing=True`): repeated parts (`repeat`, `around`, `along`, the same library part) share one mesh; `report["instancing"]` gives `meshes_saved`. Each glb stores each distinct corner once, with an index buffer.
- **Small glbs for the web:** `build(..., pack="web")` quantises each glb (`KHR_mesh_quantization`,
  JPEG normal maps); `report["pack"]` gives the bytes before and after, and `report["bytes"]` the
  largest meshes and textures.

---

# Worked Example: `cliff_path.py`

The engine's example `cliff_path.py` builds clean for this pack (build it as it is). Copy its structure: a `build(seed)` that makes the big shapes first, places each part on what holds it, and returns `mw.asset(...)`.

```python
"""Cliff path: an 8 m tile of hillside with a path climbing along a cliff face.

Grass on the flats, rock on the steep, scree at the cliff's foot, a dirt path carved into the
slope, fallen rocks below the face and a waymarker post stood on the ground with `height_at`.
Build it in every style: `--style realistic`, `--style painted`, `--style toon`.
"""

import meshwright as mw

STYLE = "realistic"


def build(seed: int) -> mw.Asset:
    # The cliff runs diagonally up the hillside, facing the front; its foot follows the ground.
    face = mw.cliff([(-3.3, 1.3), (-0.4, -0.4), (2.9, -2.6)], height=2.1, depth=1.3,
                    seed=seed, strata=0.7, ledges=2, rocks=8, overhang=0.25)
    # The path climbs along the cliff's foot, from the front edge to the left edge.
    path = mw.carve([(-2.9, 4.0), (-2.5, 2.5), (0.2, 0.75), (2.6, -0.9), (4.0, -1.5)],
                    width=1.0, depth=0.14)
    marker_at = (-1.55, 3.1)
    terrain = mw.terrain(
        8.0, 8.0, kind="hills", height=0.6, rise=3.4, seed=seed, erosion=0.5,
        path=path, cliffs=[face], flatten=[(*marker_at, 0.35)],
        paint=mw.splat(grass="up", rock="steep", dirt="path", scree="foot"),
    )
    x, z = marker_at
    post = mw.box(0.12, 0.9, 0.12, material=mw.material("weathered_wood"), bevel=0.01, name="marker")
    post = post.place("bottom", at=mw.Point(x, terrain.height_at(x, z) - 0.1, z))
    return mw.asset("cliff_path", terrain, post, style=STYLE, budget=20000)
```

---

# Checklist

The checks that most often fire for this pack, each with its fix. Every build reply names the chapter for any other code (`read: guide(topic="...")`); every code is in `guide(topic="checks")`.

- `tile_seam`: Make the piece's edges match across the tile: same profile at both ends. (`buildings/forms`)
- `not_grounded`: Rest the lowest part on y = 0: `.place("bottom", at=mw.ORIGIN)` or `.seat(...)`. (`shapes/seating`)
- `sunk_too_deep`: Raise the part so it rests on the ground or its support instead of sinking into it. (`shapes/seating`)
- `floating_parts`: Make the part touch what holds it (real triangles, 1 mm): `.seat`, `.place`, a longer rod; `apart=True` for things that stand apart. (`checks/pitfalls`)
- `coplanar_overlap`: Two faces share a plane and flicker: inset or raise one by a millimetre or two. (`checks/pitfalls`)
- `hidden_parts`: A part no view can see: remove it, or show it with `cutaway`, an opening or `mw.allow`. (`checks/pitfalls`)
- `scatter_short`: Under 90% placed: fewer or smaller copies, a larger area, or a smaller `spacing`, as the reason says. (`scatter`)
- `texel_density`: Raise `texture_size=`, lower the part's `texels(weight=)`, or split the set. (`realistic/views`)
- `over_budget`: Fewer triangles: fewer segments, `mw.merge`, a simpler far form, or a larger `budget=` if the request allows. (`checks/pitfalls`)

Then look at the sheet: sizes against the grid in `front` and `left`, every part where it belongs in `parts`, and the whole against the request. Stop when the report is clean and the sheet matches the request.
