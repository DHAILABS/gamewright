# meshwright guide pack: nature piece

**This pack** is the guide cut to what you are making. Purpose: Rocks, logs, plants or ground cover.
It covers sculpted rocks and stone, displacement, moss, lichen, snow and soil cover, splitting, far forms, scatter, ground to stand them on (terrain patches and splat layers), and blended organic forms. It leaves out moving parts, curves, box modelling, buildings, cliffs, creatures and rigs, soft goods, glass, pictures and the library.
Read it all once, then build; fetch other chapters (`guide(topic="soft")`) or sections (`guide(topic="shapes/dents")`) only when needed.
The script's first lines: `# request: ...`, `# purpose: nature`, `# style: ...`.
To 3D print it, read `guide(pack="print")`: millimetres, print checks, 3MF.
No style was chosen: ask the user, or use the project's house style (`house_style.json`, `guide(topic="looks/house")`), then fetch the style's chapter (styles: `flat`, `toon`, `painted`, `realistic`, `neutral`; `guide(pack="nature", style="toon")` serves the pack with it).

In this pack: the core's loop, the calls the pack uses, the core's conventions, the pack's chapters, the worked example `boulder.py` and a checklist.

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

**stone**

- `mw.rock(width, height, depth, *, kind="boulder", seed, sink=0.0, budget=800, roundness, color, material, …) → Part`
- `shape.displace(amount, *, scale=1.0, seed, along, kind="smooth", detail) → same kind`
- `shape.subdivide(edge) → same kind`
- `shape.cover(color, *, facing="up", within=35.0, amount=1.0, soft=0.0, shell=0.0, grain=0.2, sheltered=True, …) → Part | Group`
- `shape.stain(color, from_ground=0.15, amount=0.6, *, seed) → same kind`
- `shape.facet(count, *, depth=0.15, seed, block) → same kind`
- `shape.split(pieces, *, seed, gap=0.0, block) → same kind`
- `shape.reduce(triangles) → same kind`
- `part.bake_from(high) → Part`
- `group.without(*names) → Group`

**scatter**

- `mw.scatter(items, *, over, along, count, density, spacing=0.0, seed, scale=1.0, pile=False, …) → Group | Part`

**terrain**

- `mw.terrain(width, depth, *, kind="hills", height=1.0, seed, path, path_width=1.0, cliffs, paint, tile=False, …) → Part | Group`
- `mw.splat(*, angle=35.0, noise=0.5, …) → Splat`
- `mw.carve(path, *, width, depth, kind="path") → Carve`
- `mw.cliff(path, height, depth=1.2, *, seed, strata=0.5, ledges=2, rocks=6, overhang=0.2, facing="front", taper=True, …) → Cliff`
- `shape.height_at(x, z) → float`

**organic**

- `mw.sphere(radius, *, blend, bone) → BlobShape`
- `mw.ellipsoid(rx, ry, rz, *, blend, bone) → BlobShape`
- `mw.capsule(start_or_path, end, radius_pos, *, radius, end_radius, blend, bone) → BlobShape`
- `mw.rounded_box(width, height, depth, *, radius=0.0, blend, bone) → BlobShape`
- `mw.torus(major_radius, minor_radius, *, about="up", blend, bone) → BlobShape`
- `mw.cone(radius, height, *, top_radius=0.0, round=0.0, blend, bone) → BlobShape`: a blob shape: put it inside `mw.blob(...)`, which takes `color` and `name`
- `mw.blob(*shapes, blend=0.0, minus, intersect, minus_blend, intersect_blend, detail, budget, …) → Part`: keeps its shapes where they are (not centred)
- `mw.cage(*args, divisions, taper, color, material) → Part`
- `shape.subdivide_smooth(levels=2, *, crease, crease_deg=45.0) → same kind`
- `shape.remesh(target=1200, *, quads=True, feature_deg=38.0) → same kind`
- `blob.blend(radius) → BlobShape`
- `blob.displace(amount, *, scale=0.05, kind="smooth", seed, along) → BlobShape`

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

They follow the core, in this order: `shapes/primitives, shapes/mirroring, shapes/palettes, shapes/seating, shapes/grouping`; `stone`; `scatter`; `terrain/tiles, terrain/splat, terrain/rules`; `organic`. Anything else is one call away, `guide(topic=...)`: `joints`, `curves`, `buildings`, `creatures`, `rigs`, `realistic`, `painted`, `toon`, `glass`, `soft`, `pictures`, `looks`, `export`, `printing`, `models`, `library`, `checks`.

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

# Natural Objects and Stone

**Use this when** making boulders, slabs, outcrops, cobbles, pebbles, cairns, rock piles, ruins,
broken columns, ice, or anything weathered by moss, lichen, snow, dust or soil; and for far forms
seen at 60 m. Start with `mw.rock(...)` (step 1 below), not a displaced lathe. Examples:
`examples/boulder.py`, `examples/cairn.py`, `examples/broken_column.py`,
`examples/ice_floe.py`, `examples/snowy_roof.py` (library entries `boulder`, `cairn`).

## Natural Objects

For **natural and organic objects** (boulders, slabs, outcrops, cairns, weathered stone, radial sails):
1. **Use `mw.rock(...)` for rocks—not a displaced lathe.** A lathe is rotationally symmetric, so displacing a lathe reads as an egg, drum, or stump. `mw.rock(width, height, depth=None, *, seed=None, kind="boulder"|"slab"|"outcrop"|"cobble"|"pebble", sink=0.0, budget=800, roundness=None, facets=None, crags=None, color=None, material=None, far_budget=None)` builds an asymmetric mass with cleavage facets, two-scale sculpted detail baked via `bake_from`, a non-undercut skirt sunk by `sink`, and an automatic far form (see `examples/boulder.py` and `examples/cairn.py`). For broken columns, ice slabs, or shapes `mw.rock` does not cover, use the **Natural Stone Workflow** below.
2. **Vary by seed and check a lineup** (`seeds=[0, 1, 2, 3]`, `checks`).
3. **Merge many small static parts.** Use `mw.merge(...)` on repeated blades or stones that do not move independently—one glTF node and one primitive per material keeps draw calls and `parts` clean. Merged rocks keep their unwrap, baked detail, covers and stains, each on its own triangles.
4. **Check the `far` tile.** An asset made only of `mw.rock` parts gets an automatic far form at the rock's `far_budget` (100 by default); a rock inside a larger asset adds none. For other assets, add `far="auto"` or `far(seed)` and verify `far_outline` (≥ 0.80) and `far_colour`.
5. **Lichen, moss, snow, dust and ground stains:** `cover` and `stain` (below), never modelled lumps.

## Displacement and Cover

- `shape.displace(amount, *, scale=1.0, seed=None, along=None, kind="smooth", detail=None) -> Self`
  (kinds and `detail` below). Moves vertices up to `amount` m along averaged vertex normals (or direction `along`) via smooth
  deterministic 3D noise of feature size `scale` m. Coincident vertices move identically so closed
  shapes stay closed. Default `seed` derives from `(mw.build_seed(), name)`. Re-seat with `.place("bottom", at=mw.ORIGIN)`.

- `shape.cover(color, *, facing="up", within=35.0, amount=1.0, soft=0.0, shell=0.0, grain=0.2, sheltered=True, kind=None, over_stain=False, seed=None) -> Part | Group`
  **Use this when** adding moss, lichen, dust, or snow to any prop: `kind="moss"` or `"lichen"`
  (`amount=0.45`: colonies and crevice cushions with relief; they take no `soft=`, and on a part under
  about 0.5 m give `grain=` a fifth of its size, `grain=0.04` on a 20 cm rock, or the patches miss it), `kind="dust"` (flour, ash: thickest on
  top), `soft=0.15` for snow (`shell=0.03` for a snow layer with thickness). With `soft=0` and `shell=0`, recolours whole faces within `within`°
  (`amount < 1` picks a seeded patchy share). Set `soft` (`0..1`) to blend irregular patches
  (`grain` m world-space noise) per texel in baked styles or per vertex (`COLOR_0`) in flat/toon:
  `amount` acts as the monotonic, roughly linear share of eligible area covered, and triangle
  refinement caps at 2× per part across any number of covers. `sheltered=False` disables overhead
  shelter. Set `shell` (metres) to build a closed offset copy `<part>_cover` (~1.5× covered faces,
  reported in `cover_shells`). Works after `displace`/`gradient`, on `.on(bone)` parts and skinned
  lofts; `off_palette` checks `color`. Cover stays out of a `stain(...)` zone unless `over_stain=True`.
- `shape.stain(color, from_ground=0.15, amount=0.6)`: noise-broken soil or damp rising from `y = 0`,
  in every style.

## Sculpted Stone, Fracture, Baked Detail, and Automatic Far Forms

### Shaping, Splitting, and Simplifying

```python
shape.facet(count, *, depth=0.15, seed=None, block=None) -> Self
shape.subdivide(edge) -> Self
shape.split(pieces, *, seed=None, gap=0.0, name=None, block=None) -> Group
shape.reduce(triangles) -> Self
shape.detail("main" | "mid" | "fine") -> Self
part.bake_from(high) -> Part
mw.asset(..., far="auto", far_budget=150)
```

- **`facet(count, depth=0.15, seed=None)`:** clips a closed shape by `count` seeded planes (each cutting up to `depth` of half-span, `< 0.5`) and caps every cut watertight. Breaks up a rounded mass with planar cleavage faces instead of replacing it with a die. *Use this when* a rounded stone, ice slab, or masonry block needs a few flat cleavage planes or knocked corners (`count=4–8`, `depth=0.12–0.16`).
- **`subdivide(edge)`:** splits every edge longer than `edge` metres via watertight midpoint subdivision, keeping UVs and colours intact. *Use this when* flat or coarse faces need interior vertices before sculpting or displacement.
- **`displace` kinds & `detail`:** pass `kind="smooth"` (broad rolling mass), `"ridged"` (sharp crags and crests), `"cellular"` (recessed Voronoi border cracks), or `"layered"` (horizontal strata along `along`, default `"up"`). Pass `detail=metres` to refine edges down to that length first so flat faces receive real 3D relief. *Use this when* breaking straight edges at two scales—coarse `"smooth"` (`detail=0.12`) for shape, fine `"ridged"`/`"layered"`/`"cellular"` (`detail=0.05`) for surface detail.
- **`split(pieces, seed=None, gap=0.0, name=None)`:** fractures a closed shape into `pieces` seeded Voronoi chunks (convex if input is convex) in a `Group`, with optional inward `gap`. Inspect or drop chunks with `parts`, `part(name)`, `replace()`, `without()`. *Use this when* breaking a column, slab, or wall block into distinct pieces or cracked fragments.
- **`reduce(triangles)`:** quadric edge-collapse simplification preserving watertightness, colour/material seams, and silhouette (minimum `4` triangles). *Use this when* bringing a refined high-detail sculpt back within the asset triangle budget.
- **General unwrapper:** `facet`, `split`, and `reduce` replace primitive UVs with an automatic normal-region unwrapper (sharp-edge seams, planar flattening, LSCM for curved patches) fed to the atlas packer; `report["parts"]` records `uv_charts` and `uv_stretch`.
- **`part.bake_from(high)`:** in realistic style, bakes `part`'s normal map and crevice occlusion via per-part exploded cage rays onto `high` so neighbours never bleed. *Use this when* a reduced `low` mesh needs the crisp ridges and fine relief of a subdivided `high` sculpt.
- **Automatic far forms (`far="auto", far_budget=150`):** drops `"fine"`/`"mid"` parts, merges `"main"` parts, reduces to `far_budget`, exports `<name>_far.glb`, and runs the `far` sheet tile and `far_outline` / `far_colour` checks.

## Natural Stone Workflow

For custom fractured stone (columns, arches, ice slabs):

1. **Start with a broad, squat mass:** block a multi-ring shape and add moderate cleavage planes with `.facet(6, depth=0.14)` (see `examples/ice_floe.py`).
2. **Sculpt relief at two scales:** refine and bend the silhouette with `.displace(0.08, scale=0.75, kind="smooth", detail=0.12)`, then carve surface crags with `.displace(0.022, scale=0.24, kind="ridged", detail=0.055)` (or `"layered"` / `"cellular"` for strata or cracks), and call `.smooth(55)`.
3. **Reduce, bake, and ground:** build `low = high.reduce(800).smooth(55).bake_from(high)`, apply `mw.material("granite", wear=0.25, grime=0.25)` (or `"sandstone"`), sink the base (`place("bottom", at=mw.Point(0, -0.14, 0))`, up to one-third of height), tag loose rubble `.detail("fine")`, and enable `far="auto"` (see `examples/broken_column.py`).

## Stone Checks

- `sunk_too_deep`: warns when any part extends below `y = 0` by more than one-third of its height.
- `split_tiny`: warns when any `split()` fragment is under 2% of the original volume.
- `bake_miss`: warns when `bake_from(high)` ray casts miss `high`; names the part.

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

*This pack takes the sections `tiles`, `splat`, `rules` of this chapter; the rest (`cliffs`): `guide(topic="terrain/<section>")` or `guide(topic="terrain")`.*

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

## What Each Splat Rule Paints

Every point scores each layer by its rule, `noise` adds up to ±0.42 × `noise`, and the highest
score paints the point. Heights are fractions of `height=` above the tile's floor (plus `rise`),
not of the tallest point.

| rule | scores | where |
|---|---|---|
| `base` | 0.25 | everywhere: the fallback |
| `up` | 1.2 | ground flatter than `angle` - 10°, fading out by `angle` + 2° |
| `steep` | 1.25 | slopes steeper than `angle` (± 5°) |
| `path`, `stream` | 1.9, 2.0 | carved paths and streams |
| `low` | 1.1 | below 15 % of `height`, fading out by 40 % |
| `high` | 1.1 | above 85 % of `height`, fading in from 60 % |
| `hollow`, `ridge` | 1.1 | concave dips, convex crests |
| `foot` | 1.35 | flat ground below steep slopes and cliffs |

`up` beats `high` on a flat summit, so `up` with `high` paints a ring round the top: for a cap,
leave `up` out (`grass="base", snow="high"`) or lower `height=` to the hill's real relief.

---

# Smooth Organic Form — Blended Shapes, Subdivision Surfaces, and Quad Remeshing

**Use this when** building creatures, limbs, fruit, bread, mushrooms, or smooth organic forms where lathes and lofts would look faceted or leave hard seams between limbs and torso. See `examples/toad.py` (library entry `toad`) and `examples/bread_loaf.py` (library entry `bread_loaf`).

```python
body = mw.blob(
    mw.ellipsoid(0.06, 0.04, 0.07).move(up=0.05).on(torso_bone),
    mw.capsule((0.04, 0.03, -0.04), (0.07, 0.03, 0.01), radius=0.022).on(torso_bone),
    mw.sphere(0.03).move(up=0.04, front=0.06).on(throat_bone),
    blend=0.015, minus=[mw.capsule((-0.03, 0.05, 0.08), (0.03, 0.05, 0.08), radius=0.004)],
    detail=0.007, budget=1350, material=mat_skin, crease=65.0, name="toad_body",
)
cap = mw.cage(0.28, 0.10, 0.28, divisions=(2, 1, 2), taper=0.6, material=mat_cap).subdivide_smooth(
    levels=2, crease={"bottom": 1.0}
)
even_body = body.remesh(target=900, quads=True)
```

## Blended Shapes (`mw.blob`)

**Use this when** joining a creature's torso, head, legs, throat, eyes, or warts into one seamless closed mesh, or cutting crisp grooves and flat bases into an organic solid.

- **SDF primitives:** `mw.sphere(r)`, `mw.ellipsoid(rx, ry, rz)` (radii along left, up, front), `mw.capsule(start, end, radius=, end_radius=)` or `mw.capsule(path, radius=, end_radius=)`, `mw.rounded_box(w, h, d, radius=0.0)`, `mw.torus(major_r, minor_r, about="up")`, and `mw.cone(r, h, top_radius=0.0, round=0.0)`. Every `BlobShape` supports `.move()`, `.place()`, `.turn()`, `.scale()`, `.mirrored()`, `.blend(r)`, `.on(bone)`, and `.displace(amount, scale=, kind=)`.
- **Blending, CSG, and detail:** `blend=` sets smooth union radius (`0` keeps sharp edges); per-shape `.blend(r)` overrides it. Pass `minus=[...]` and `intersect=[...]` (with `minus_blend=`, `intersect_blend=`) and `noise=` / `noise_kind="smooth"|"ridged"|"cellular"|"layered"`. Dual Contouring extracts a watertight mesh at `detail=` (metres), reduces to `budget=` with `bake_from(high)` attached, and unwraps automatically.
- **Skinning:** tag shapes `.on(bone)` inside `mw.blob(...)` for automatic smooth per-shape bone weights, or bind a blob, cage or remeshed part to a rig with `rig.bind(part)` (`part.skin(*bones)` takes lofts only).

**A tree:** a tapered `mw.tube` trunk on a `mw.path` and a crown of blended spheres (builds clean;
branches are more tubes, `curves`; leaf cards are `creatures`' `feather_row` or a `scatter` of small parts):

```python
trunk = mw.tube(mw.path((0, 0, 0), (0.05, 1.2, 0), (0, 2.2, 0)), 0.16, end_radius=0.07, color="#5a4030", name="trunk")
lumps = [mw.sphere(0.8).move(up=2.7)] + [mw.sphere(0.55).move(up=2.5, left=0.55 * math.sin(a), front=0.55 * math.cos(a))
                                         for a in (0, 1.26, 2.51, 3.77, 5.03)]
crown = mw.blob(*lumps, blend=0.25, budget=2500, color="#4f7a3a", name="crown").displace(0.08, scale=0.4)
```

## Subdivision Surfaces (`mw.cage`, `subdivide_smooth`)

**Use this when** shaping smooth domed caps, helmets, hulls, or organic shells from a coarse box or polygon cage while keeping chosen rim edges sharp.

- `mw.cage(w, h, d, divisions=(nx, ny, nz), taper=)` builds a quad box cage; `mw.cage(vertices, faces)` builds any custom quad/polygon cage.
- `part.subdivide_smooth(levels=2, crease={"bottom": 1.0})` runs Catmull-Clark subdivision on any `Part` or `Group` (cages, boxes, lofts, remeshed meshes). `crease` accepts `"bottom"`, `"top"`, `"left"`, `"right"`, `"front"`, `"back"`, `"top_front"`, `"angle"`, `"all"`, `(u, v)` indices, or `(point_a, point_b)` pairs with weights `0..1` (`1.0` stays razor sharp).

## Quad Remeshing (`remesh`)

**Use this when** a sculpted, reduced, or blended part needs even, mostly-quad topology (`part.quad_ratio`, `part.quad_count`, `part.face_count`) before bone bending or further `subdivide_smooth()`.

- `part.remesh(target=1200, quads=True, feature_deg=38.0)` rebuilds the surface with uniform edge lengths, preserves sharp feature creases, pairs faces into mostly quads, and preserves bone skinning. Pass `quads=False` for an even isotropic triangle mesh.

---

# Worked Example: `boulder.py`

The engine's example `boulder.py` builds clean for this pack (build it as it is). Copy its structure: a `build(seed)` that makes the big shapes first, places each part on what holds it, and returns `mw.asset(...)`.

```python
"""Granite field boulder: sunk low-bellied mass, ragged lichen colonies, damp soil stain, and far form."""

from __future__ import annotations

import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "granite": "#62666b",
            "lichen": "#828c5a",
            "soil": "#5b4c3a",
        }
    )

    stone = mw.material("granite", tint=pal.granite, wear=0.25, grime=0.18, seed=seed)
    boulder = (
        mw.rock(
            1.36,
            0.80,
            1.12,
            seed=seed,
            kind="boulder",
            sink=0.16,
            budget=800,
            roundness=0.46,
            facets=6,
            crags=0.58,
            material=stone,
            name="boulder",
        )
        .cover(
            pal.lichen,
            kind="lichen",
            facing="up",
            within=38.0,
            amount=0.45,
            grain=0.16,
            seed=seed,
        )
        .stain(pal.soil, from_ground=0.20, amount=0.72, seed=seed)
    )

    return mw.asset(
        "boulder",
        boulder,
        budget=800,
        palette=pal,
        style="realistic",
        far="auto",
        far_budget=100,
    )
```

---

# Checklist

The checks that most often fire for this pack, each with its fix. Every build reply names the chapter for any other code (`read: guide(topic="...")`); every code is in `guide(topic="checks")`.

- `floating_parts`: Make the part touch what holds it (real triangles, 1 mm): `.seat`, `.place`, a longer rod; `apart=True` for things that stand apart. (`checks/pitfalls`)
- `sunk_too_deep`: Raise the part so it rests on the ground or its support instead of sinking into it. (`shapes/seating`)
- `far_outline`: Use `far="auto"`, or make `far()`'s silhouette follow the near form's. (`stone/natural`)
- `far_colour`: Give the far form the near form's main colours. (`stone/natural`)
- `split_tiny`: Fewer pieces in `split()`: each at least 2% of the volume. (`stone/checks`)
- `scatter_short`: Under 90% placed: fewer or smaller copies, a larger area, or a smaller `spacing`, as the reason says. (`scatter`)
- `scatter_floating`: Scatter over the surface the copies rest on (`over=`), not near it. (`scatter`)
- `uv_stretch`: Split that part into simpler parts, or bend, twist or displace it less. (`realistic/views`)

Then look at the sheet: sizes against the grid in `front` and `left`, every part where it belongs in `parts`, and the whole against the request. Stop when the report is clean and the sheet matches the request.
