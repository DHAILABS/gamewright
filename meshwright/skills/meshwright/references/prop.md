# meshwright guide pack: game prop

**This pack** is the guide cut to what you are making. Purpose: A prop for my game: furniture, a container, a tool, a weapon, a sign.
It covers shapes and placement, box modelling, moving parts and sockets, curved parts, glass and liquids (bottles, lamps, potions), and a game engine's collision, LOD and instancing. It leaves out dents and lattices, cuts and lettering, creatures and rigs, buildings and terrain, stone and scatter, soft goods, pictures, imported models and the library.
Read it all once, then build; fetch other chapters (`guide(topic="soft")`) or sections (`guide(topic="shapes/dents")`) only when needed.
The script's first lines: `# request: ...`, `# purpose: prop`, `# style: ...`.
To 3D print it, read `guide(pack="print")`: millimetres, print checks, 3MF.
No style was chosen: ask the user, or use the project's house style (`house_style.json`, `guide(topic="looks/house")`), then fetch the style's chapter (styles: `flat`, `toon`, `painted`, `realistic`, `neutral`; `guide(pack="prop", style="toon")` serves the pack with it).

In this pack: the core's loop, the calls the pack uses, the core's conventions, the pack's chapters, the worked example `library/table_square/asset.py` and a checklist.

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
- `mw.along(edges, item, spacing, …) → Group`
- `mw.wrap(rod, width=0.02, thickness=0.003, pitch, overlap=0.3, start, end, color, material) → Part`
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
- `part.faces(*, facing, within) → Selection`
- `part.edges(*, sharper, on, along, loop) → Selection`
- `part.inset(faces, amount, *, depth=0.0, material) → Part`
- `part.extrude(faces, distance, *, taper=0.0, steps=1, material) → Part`
- `part.bevel(edges, width, *, segments=2, profile=0.5, material) → Part`
- `part.knife(shape, *, on, at, depth=0.002, width=0.003, material) → Part`
- `shape.shade(mode="weighted", *, crease) → same kind`
- `rng.jitter(value, amount) → float`
- `rng.pick(seq, *, not_) → _T`
- `rng.shades(colors, n) → list[_T]`

**joints**

- `mw.socket(name, at, *, facing="up") → Socket`
- `shape.hinge(at, about, *, max, min=0.0) → same kind`
- `shape.slider(toward, *, max, min=0.0) → same kind`
- `shape.spin(at, about) → same kind`

**curves**

- `mw.path(*points, smooth=True, closed=False) → Path`
- `mw.arc(start, through, end) → Path`
- `mw.ring(center, radius, *, about="up") → Path`
- `mw.helix(center, radius, height, turns, *, about="up") → Path`: `center` is the bottom of the coil
- `mw.hang(start, end, *, sag) → Path`
- `mw.tube(path, radius, *, end_radius, radii, sides, color, material, caps=True, slack, settle=False, …) → Part`
- `mw.sweep(outline, path, *, twist=0.0, color, material, caps=True) → Part`
- `mw.circle(radius, *, sides) → list[tuple[float, float]]`
- `mw.rect(width, height, *, round=0.0) → list[tuple[float, float]]`
- `shape.bend(degrees, *, along="front", toward="up", at) → same kind`
- `shape.twist(degrees, *, along="up") → same kind`
- `shape.along(path, *, count, spacing, align=True, start=0.0, end=1.0, inset, on) → same kind`
- `part.surface_at(t, angle=0.0) → Point`
- `path.at(fraction) → Point`
- `path.direction(fraction) → Point`
- `path.then(other) → Path`

**glass**

- `part.fill(level, *, height, material, color, meniscus=False, gap=0.0003) → Part`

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

They follow the core, in this order: `shapes/primitives, shapes/mirroring, shapes/palettes, shapes/wear, shapes/seating, shapes/grouping, shapes/editing`; `joints/joints, joints/sockets, joints/pitfalls`; `curves`; `glass/optical`; `export/game`. Anything else is one call away, `guide(topic=...)`: `buildings`, `stone`, `scatter`, `terrain`, `creatures`, `rigs`, `organic`, `realistic`, `painted`, `toon`, `soft`, `pictures`, `looks`, `printing`, `models`, `library`, `checks`.

---

# Shapes and Placement

**Use this when** making anything: every asset starts from these primitives, anchors and fitting
calls. Read `joints` for moving parts and `curves`
for curved parts. Examples: the bookshelf and barrel below (library entries `bookshelf`,
`signpost`, `barrel`, `table_square`, parts `planked_top`, `leg_frame`, `banded_lathe`).
Every maker also takes `material=mw.material(...)` in place of `color=` (`realistic`).

*This pack takes the sections `primitives`, `mirroring`, `palettes`, `wear`, `seating`, `grouping`, `editing` of this chapter; the rest (`dents`, `cuts`, `examples`): `guide(topic="shapes/<section>")` or `guide(topic="shapes")`.*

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

## Wear chips and wraps

- `shape.chip(count, *, size=0.02, seed=None, edges="corners" | "edges" | "all") -> Self`: knocks
  `count` seeded, irregular planar chips of size `size` m off any closed part's corners, edges, or
  both (watertight, keeping UVs and materials; e.g. plinths, stone steps, crates). Legacy: a float
  first argument (`chip(0.02)`, not `chip(5)`) makes old pale corner bevels instead.
- `mw.wrap(rod, *, width=0.02, thickness=0.003, pitch=None, overlap=0.3, start=None, end=None, color=None, material=None, name=None) -> Part`
  Winds a closed helical overlapping strap round a `cylinder`, `lathe`, or `rod` between heights
  `start` and `end`, ends tucked cleanly into the rod (leather grips, bandages, rope or wire wraps).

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

## Box Modelling: Editing Parts of a Part

**Use this when** a hard-surface object needs panels, bevelled edges, slots, bosses or rivets on one solid part: chests, safes, machines, armour, crates. See `examples/strongbox.py` (library entry `strongbox`).

```python
body = mw.box(0.6, 0.3, 0.4, material=iron, name="body")
edges, sides = body.edges(sharper=30), body.faces("sides")   # select first, edit after
ends = body.faces("left") | body.faces("right")
body = body.bevel(edges - body.edges(on="top"), 0.012, segments=3)
body = body.inset(sides, 0.055, depth=0.006)  # recessed panels
body = body.knife(mw.rect(0.16, 0.012, round=0.005), on=ends, at=[(0, 0.04), (0, -0.04)], depth=0)
body = body.extrude(body.faces("new"), -0.012, material=dark)   # vents pushed in
rivets = rivet.along(edges, spacing=0.065, inset=0.028, on=sides)
```

### Selections

- `part.faces("top" | "bottom" | "front" | "back" | "left" | "right")` picks the outermost faces that way; `"sides"` the four upright ones, `"all"`, and `"new"` the faces the last edit made. `faces(facing="up", within=30)` picks by direction.
- `part.edges(sharper=30, on=faces_or_name, along="left", loop=2)`: edges sharper than 30°, round faces, running left–right, or ring 2 of a lathe, tube or loft counted from the bottom from 0 (negative counts from the end).
- Combine with `|` (either), `-` (but not) and `&` (both); the result is an `mw.Selection`. A selection keeps working after later edits of the same part (split faces give all their pieces), so select on the plain part, then edit. An error names a selection whose faces no longer exist.

### Edits

Each returns a new closed part with valid UVs; faces keep their material, and `material=mw.material(...)` (not a colour) paints the faces the edit makes.

- `inset(faces, amount, depth=0)`: a frame round each face; `depth` sinks the middle on straight walls (negative raises it).
- `extrude(faces, distance, taper=0, steps=1)`: push faces out (negative pushes in: vents, sockets).
- `bevel(edges, width, segments=2, profile=0.5)`: round or chamfer (`segments=1`); `"sharp"` bevels every sharp edge. Bevel last on edges you selected before other edits.
- `loop_cut(edges, count=1)`: rings of new edges across the quads crossing `edges`.
- `knife(outline, on=faces, at=(x, y) or [...], depth=0.002, width=0.003)`: cut the 2D outline (x across, y up as seen from outside) into each face group; `depth=0` only imprints a face for `extrude`.
- `solidify(thickness)`: give an open shell (a polygon cage with a hole) real thickness.
- `item.along(edges, spacing= or count=, inset=, on=)` (or `mw.along(edges, item, spacing)`; the same `.along` copies along a path, `curves`): rivets and bolts along runs of edges, standing on the faces; `inset` moves the rows onto the faces beside each edge, and copies crowding a corner are dropped.

### Weighted normals

`part.shade("weighted")` keeps big faces perfectly flat and shades bevels smoothly: hard-surface bevels without a normal map. `realistic` does this for every bevelled part (box or extrusion with `bevel=`, or a part edited with `bevel()`); `.shade("flat")` or `.shade("smooth", crease=40)` says otherwise.

**Pitfalls:** `place()` uses bounds, so after extruding a knuckle or boss move the part by its old centre. Leave edges unbevelled where two parts meet flush (lid on body).

---

# Moving Parts and Attachments: Joints and Sockets

**Use this when** a part opens, slides or turns (doors, lids, flaps, drawers, gates, wheels, sails)
or the asset carries attachment points for a game (lanterns, loot, handles, riders). Example: the
cabinet below (library entries `cabinet`, `loot_chest`, `gate`, part `hinged_lid`).

*This pack takes the sections `joints`, `sockets`, `pitfalls` of this chapter; the rest (`example`): `guide(topic="joints/<section>")` or `guide(topic="joints")`.*

## Joints (moving parts)

Attach at most one joint to any `Part` or `Group`. The shape as built is the pose at `0`. Moving,
placing, or turning a jointed shape afterwards carries its joint pivot and axis along with it.
Joints nest: a hinged part inside a hinged group moves with it (a lamp's shade on its arm).

- `shape.hinge(at, about, *, max, min=0) -> Self`
  Declares that the part or group rotates about the line through Point `at` along direction `about`
  (one of the six direction words), from `min` to `max` degrees (`max > min`), using `turn()`'s
  right-hand sign rule (positive = counter-clockwise looking from `about` back at the part). `at`
  becomes the glTF node's pivot origin.
  - **Choosing `about`:** Use the right-hand thumb rule—point your right thumb along `about` and
    your fingers curl in the positive direction.
    - A vertical side-hinged door on the **left** edge opening outward toward front: `about="up"`.
    - A vertical side-hinged door on the **right** edge opening outward toward front: `about="down"`.
    - A flap hinged along its **top** edge swinging outward toward front: `about="right"`.
    - A flap hinged along its **back** edge swinging up and back: `about="right"` (or `about="left"`
      to swing down). A chest's lid (checked by a build):
      `lid = lid.hinge(at=lid.at("bottom_back"), about="right", max=100)`.
  - **Always check the `moved: front left` and `moved: left` tiles** on the sheet—the hinge sign is
    easy to get backwards, and the moved tiles show the exact open pose immediately.
- `shape.slider(toward, *, max, min=0) -> Self`
  Declares that the part or group slides along direction word `toward`, between `min` and `max`
  metres (`max > min`) from its rest pose (e.g. a drawer: `.slider("front", max=0.20)`). Its glTF
  node pivot is its bounds centre.
- `shape.spin(at, about) -> Self`
  Continuous 360° rotation about the line through `at` along direction `about` (no `min`/`max`).
  Exports a looping 1-second `<node>_spin` animation (`extras.meshwright.joint.loop = true`),
  shows a quarter-turn (90°) on the `moved` tiles, and checks contact at 90°, 180°, 270°, and 360°.
- **glTF export:** pivoted nodes store their translation relative to their parent and local
  vertices relative to that pivot, carry `extras.meshwright.joint`, and get a 1-second linear
  animation, `<node name>_open` for a hinge or slider.

## Sockets

- `mw.socket(name, at, *, facing="up") -> Socket`
  An immutable named attachment point with zero size and a `facing` direction word (for games to
  attach lanterns, loot, handles, riders, etc.). Sockets go into `mw.group(...)` and
  `mw.asset(...)` alongside parts, move with their parent group and its joint, and support `.at()`,
  `.move(...)`, `.place(...)`, `.turn(...)`, and `.named(...)`. Socket names share the asset's
  unique namespace with parts and groups.
- **glTF export:** empty node at `at` rotated so local `+Y` points along `facing`, with
  `extras: {"meshwright": {"socket": true}}`. Marked with a small cross on the `parts` tile and
  listed in the legend as `socket <name>`.

## Pitfalls

- **Verify hinge direction on the moved tiles.** A flipped `about` swings a door *into* the frame
  instead of outward. Keep sliding drawers short enough in `max` that they stay touching the frame
  when open (`floating_when_moved` otherwise).
- **Keep hinge pivots on the shape and sockets inside/on the asset.** A hinge pivot > 1 cm outside
  its shape triggers `hinge_off_part`; a socket > 1 cm outside the asset triggers `socket_outside`.
  A pivot over 5 cm from its part, or a slider travelling far past its own length, gives `joint_far`.
- **A part that should swing free on its own** (a chain link, a hanging sign) and is reported
  `floating_when_moved`: put it in `mw.group(name, ..., loose=True)`.

---

# Curves: Paths, Tubes, Sweeps, and Bends

**Use this when** a part follows a curve: pipes, spouts, handles, railings, chains, cables, bent
brackets, scrolls, rings, coils, or copies set along a curve. Examples: `examples/teapot.py`,
`examples/street_lamp.py`, `examples/garden_gate.py`. Ropes and hoses that settle under gravity
are in `soft`.

## Paths, tubes, sweeps, deformations, and stamps

- **Paths** (`Path`, immutable, metres):
  - `mw.path(*points, smooth=True, closed=False)` — smooth Catmull-Rom curve (`smooth=False` for
    sharp corners) through 3D points (`Point` or `(x, y, z)`).
  - `mw.arc(start, through, end)` — circular arc through three non-collinear points.
  - `mw.ring(center, radius, *, about="up")` — closed circle perpendicular to `about`.
  - `mw.helix(center, radius, height, turns, *, about="up")` — spiral rising `height` along `about`
    from `center` (the bottom of the coil).
  - `mw.hang(start, end, *, sag)` — catenary curve sagging `sag` m below the middle of the
    straight line between its ends.
  - Methods: `p.then(other)` joins paths (start matches previous end within 1 mm), `p.at(t)`
    returns `Point` at fraction `t` in `[0, 1]`, `p.direction(t)` returns the unit tangent as a `Point`,
    `p.length` gives arc length in metres.
- **2D outlines:** `mw.circle(radius)` and `mw.rect(width, height, *, round=0.0)` for `sweep`/`extrude`.
  Swept round a `ring`, `width` runs along its axis and `height` outward (a tyre: `rect(0.07, 0.02)`).
- `mw.tube(path, radius, *, end_radius=None, sides=None, caps=True, color, name=None) -> Part`
  Circular cross-section swept along `path` (tapers linearly to `end_radius` if given; `caps=False`
  leaves ends open). Sampling follows `asset.detail`. `path.at(t)` matches the tube's curve and
  parameter; call `tube.surface_at(t, angle=0.0) -> Point` for a point (with `.normal`) on the outer
  surface at arc fraction `t` and azimuth `angle` degrees.
- `mw.sweep(outline, path, *, twist=0.0, caps=True, color, material=None, name=None) -> Part`
  Sweeps a 2D `outline` along `Path` `path`, twisting `twist` degrees in all. Uses parallel
  transport so vertical paths never flip. For a taper, use `mw.tube(..., end_radius=)` or `mw.loft`.
- **Deformations & stamps** (on `Part` or `Group`, immutable):
  - `shape.bend(degrees, *, along="front", toward="up", at=None)` — bends `along` span by `degrees`
    `toward` a perpendicular axis (subdivides cleanly so straight faces curve without crinkling).
  - `shape.twist(degrees, *, along="up")` — linearly twists by `degrees` along `along`.
  - `shape.along(path, *, count=None, spacing=None, align=True, start=0.0, end=1.0, name=None) -> Group`
    Places copies along `path` (provide `count` or `spacing`; `align=True` turns each copy's front
    along the path tangent).

## Building curved objects

**Curved objects:**
1. **Draw the path first, then sweep or tube it.** Compose clean centre-lines with `path`, `arc`,
   `ring`, `helix`, `hang`, and `.then(...)`; anchor brackets or finials with `path.at(t)`.
2. **Let the engine choose detail.** Omit `sides=` and tune `detail` on the asset (`shapes`); use
   explicit `sides=` only when a specific polygon count is deliberate (e.g. a hex bolt).
3. **Smooth only what is round.** Keep timber, stone, and boxes crisp flat-shaded; apply
   `.smooth(crease=40)` to curved vessels, metalwork, tubes, lofts, and rounded trim.
4. **Watch the curve checks:** `faceted_curve` flags smoothed curved parts that turn over 30° per segment and
   whose radius is over 5% of the asset's height (raise `detail` or `sides`), and `sweep_pinch` reports the 3D `point_m` where a sweep folds on a tight
   turn (broaden the bend or narrow the cross-section). A tight bend whose fold stays inside the
   tube is clean and not reported.

---

# Glass, Liquids, Lacquer, and Cut-Outs

**Use this when** an asset includes windows, display panes, bottles or jars holding liquids, polished lacquered wood or ceramic, or perforated metal grilles, vents, and fretwork—prefer `cutout=` over modelling dozens of tiny holes in geometry, and always put a visible interior or liquid behind transparent shells.

These are materials (`mw.material(...)`, in `realistic`). Glass and liquids export transparent in
`realistic`, `toon` and `painted`; `flat` draws them see-through but exports them opaque.
Tints are hex values or `pal.<name>`, never a bare word. Examples: `examples/potion_bottles.py`, `examples/display_case.py`.

*This pack takes the sections `optical` of this chapter; the rest (`lacquer`, `export`, `checks`): `guide(topic="glass/<section>")` or `guide(topic="glass")`.*

## Optical Materials

Build transparent vessels from three optical bases:

```python
clear_glass = mw.material("glass")                             # clear by default; pass tint=... to colour
frosted = mw.material("frosted_glass", tint="#c8861e")         # diffused rough glass
elixir = mw.material("liquid", tint="#9b1b30", clarity=0.72)   # clarity 0 (opaque) to 1 (clear)
```

- **Optical bases (`glass`, `frosted_glass`, `liquid`):** `glass` is clear by default and takes an optional palette `tint` and `clarity`; `frosted_glass` blurs transmitted backgrounds with higher surface roughness; `liquid` tints and attenuates by depth according to `clarity`. Model walls at realistic thickness (`>= 2 mm`, e.g. `wall=0.004` on a lathe or `0.005` m panes).
- **Filling a vessel:** **use this when** a bottle, glass, cup, bucket or crate holds a liquid or loose material. `oil = flask.fill(level=0.66, material=mw.material("liquid", tint="#c8861e", clarity=0.85), meniscus=True)` returns a closed part that follows the inner wall 0.3 mm inside it, up to `level` (a fraction of the inside height) or `height=` (metres above the inner floor); `meniscus=True` curls the surface up the wall. The vessel needs a `wall=`; a round-bottomed flask works. A powder or sand is any opaque material (`fill(material=mw.material("soil"))`); a solid glass rod or tube is a plain `cylinder` or `rod` in `glass`. Liquids with `clarity` above about 0.6 show what is behind them, tinted by depth: clear oil reads amber, deeper where thicker.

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

# Worked Example: `library/table_square/asset.py`

The library entry `table_square`'s script builds clean for this pack (build it as it is). Copy its structure: a `build(seed)` that makes the big shapes first, places each part on what holds it, and returns `mw.asset(...)`.

```python
"""Square wooden table asset for meshwright."""

import random

import meshwright as mw

BOARD_SHADES = ["#8a6a45", "#7d5f3e", "#94744d"]
LEG_COLOR = "#5b4530"
RAIL_COLOR = "#49382a"


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)

    top_size = 0.86
    height = 0.75
    board_t = 0.055
    board_count = 4
    gap = 0.01
    board_d = (top_size - gap * (board_count - 1)) / board_count

    leg_w = 0.09
    leg_inset = 0.045
    leg_h = height - board_t

    rail_t = 0.045
    rail_h = 0.12
    rail_len = top_size - 2 * (leg_inset + leg_w)

    # Board shades: neighbouring boards never share a shade.
    shades = []
    for _ in range(board_count):
        choices = [c for c in BOARD_SHADES if not shades or c != shades[-1]]
        shades.append(rng.choice(choices))

    # Top: four boards running left-right, laid back to front with gaps.
    boards = []
    prev = None
    for i, shade in enumerate(shades):
        board = mw.box(top_size, board_t, board_d, color=shade, name=f"board_{i + 1}")
        if prev is None:
            board = board.place("bottom_back", at=mw.ORIGIN.move(up=leg_h))
        else:
            board = board.place("back", at=prev.at("front").move(front=gap))
        boards.append(board)
        prev = board
    top = mw.group("top", boards)

    # Legs hang from the underside of the top, inset from each edge.
    def leg(name: str, corner: str, inward: dict) -> mw.Part:
        return mw.box(leg_w, leg_h, leg_w, color=LEG_COLOR, name=name).place(
            f"top_{corner}", at=top.at(f"bottom_{corner}").move(**inward)
        )

    leg_fl = leg("leg_front_left", "front_left", {"back": leg_inset, "right": leg_inset})
    leg_fr = leg("leg_front_right", "front_right", {"back": leg_inset, "left": leg_inset})
    leg_bl = leg("leg_back_left", "back_left", {"front": leg_inset, "right": leg_inset})
    leg_br = leg("leg_back_right", "back_right", {"front": leg_inset, "left": leg_inset})

    # Rails span between legs' inner faces, centred on the legs, tops under the top.
    rail_front = mw.box(rail_len, rail_h, rail_t, color=RAIL_COLOR, name="rail_front").place(
        "top_left", at=leg_fl.at("top_right")
    )
    rail_back = mw.box(rail_len, rail_h, rail_t, color=RAIL_COLOR, name="rail_back").place(
        "top_left", at=leg_bl.at("top_right")
    )
    rail_left = mw.box(rail_t, rail_h, rail_len, color=RAIL_COLOR, name="rail_left").place(
        "top_front", at=leg_fl.at("top_back")
    )
    rail_right = mw.box(rail_t, rail_h, rail_len, color=RAIL_COLOR, name="rail_right").place(
        "top_front", at=leg_fr.at("top_back")
    )

    legs = mw.group("legs", leg_fl, leg_fr, leg_bl, leg_br)
    rails = mw.group("rails", rail_front, rail_back, rail_left, rail_right)
    table = mw.group("table", top, legs, rails).place("bottom", at=mw.ORIGIN)
    return mw.asset("table_square", table, budget=300)
```

---

# Checklist

The checks that most often fire for this pack, each with its fix. Every build reply names the chapter for any other code (`read: guide(topic="...")`); every code is in `guide(topic="checks")`.

- `floating_parts`: Make the part touch what holds it (real triangles, 1 mm): `.seat`, `.place`, a longer rod; `apart=True` for things that stand apart. (`checks/pitfalls`)
- `not_grounded`: Rest the lowest part on y = 0: `.place("bottom", at=mw.ORIGIN)` or `.seat(...)`. (`shapes/seating`)
- `hinge_off_part`: Put the hinge axis on the part's edge (`at=part.at("bottom_back")`), not in empty space. (`joints/pitfalls`)
- `coplanar_overlap`: Two faces share a plane and flicker: inset or raise one by a millimetre or two. (`checks/pitfalls`)
- `sweep_pinch`: The path bends tighter than the outline's size: widen the bend or shrink the outline. (`curves`)
- `faceted_curve`: Raise `detail` or `sides` on that curved part. (`curves`)
- `over_budget`: Fewer triangles: fewer segments, `mw.merge`, a simpler far form, or a larger `budget=` if the request allows. (`checks/pitfalls`)
- `collision_missing`: Add `collision="auto"` on `mw.asset`, or `.collide(...)` / `mw.collider(...)` on the parts a player touches. (`export/game`)

Then look at the sheet: sizes against the grid in `front` and `left`, every part where it belongs in `parts`, and the whole against the request. Stop when the report is clean and the sheet matches the request.
