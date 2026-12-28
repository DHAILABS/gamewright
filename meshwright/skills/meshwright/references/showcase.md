# meshwright guide pack: showcase piece

**This pack** is the guide cut to what you are making. Purpose: A hero piece seen close: a render, a portfolio piece, a product shot.
It covers shapes, curved parts, materials and layers, glass and liquids, and pictures and decals. It leaves out box modelling, moving parts, creatures and rigs, buildings, terrain, stone, scatter (a scene of terrain, rocks and trees: the nature pack), soft goods, look dials, game-engine export and the library.
Read it all once, then build; fetch other chapters (`guide(topic="soft")`) or sections (`guide(topic="shapes/dents")`) only when needed.
The script's first lines: `# request: ...`, `# purpose: showcase`, `# style: ...`.
To 3D print it, read `guide(pack="print")`: millimetres, print checks, 3MF.
No style was chosen: ask the user, or use the project's house style (`house_style.json`, `guide(topic="looks/house")`), then fetch the style's chapter (styles: `flat`, `toon`, `painted`, `realistic`, `neutral`; `guide(pack="showcase", style="toon")` serves the pack with it).

In this pack: the core's loop, the calls the pack uses, the core's conventions, the pack's chapters, the worked example `toy_robot.py` and a checklist.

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
- `mw.text(string, height, *, font="latin", weight=0.14, spacing=0.0, align="center") → Shape2D`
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
- `part.faces(*, facing, within) → Selection`
- `part.edges(*, sharper, on, along, loop) → Selection`
- `part.extrude(faces, distance, *, taper=0.0, steps=1, material) → Part`
- `rng.jitter(value, amount) → float`
- `rng.pick(seq, *, not_) → _T`
- `rng.shades(colors, n) → list[_T]`

**joints**

- `mw.socket(name, at, *, facing="up") → Socket`
- `shape.hinge(at, about, *, max, min=0.0) → same kind`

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

**realistic**

- `mw.near(target, coating, *, radius, amount=1.0, above=0.0) → Deposit`
- `mw.materials() → list[str]`
- `mw.base(color, *, roughness=0.5, metal=0.0, ior=1.5, specular=0.5, sheen=0.0, sheen_color, sheen_roughness=0.5, …) → Base`
- `mw.layer(material, *, mask, opacity=1.0) → Layer`
- `mw.layers(base_material, layers) → Material`
- `shape.texture(kind, *, scale=1.0, strength=1.0, accent, seed) → same kind`
- `shape.material(material) → same kind`
- `mask.threshold(at=0.5, soft=0.05) → Mask`
- `mask.blur(radius) → Mask`
- `mask.remap(lo, hi) → Mask`
- `mask.invert() → Mask`
- `mw.mask.edges(width=0.004) → Mask`
- `mw.mask.cavity() → Mask`
- `mw.mask.facing(direction="up") → Mask`
- `mw.mask.noise(scale=0.1, kind="cloud", seed, angle) → Mask`

**glass**

- `mw.cutout_from(outline_points, *, invert=False, tile=False) → Cutout`
- `part.fill(level, *, height, material, color, meniscus=False, gap=0.0003) → Part`

**pictures**

- `mw.image(name, *, size, kind, metal, roughness, relief=0.5, delight=True, tile="auto", …) → Image`
- `part.decal(image, *, on, at, size, rotate=0.0, layer="paint", key) → Part`
- `shape.text(text, *, on="front", at, height=0.02, color="#1d1a17", rotate=0.0, layer="print", weight=1.0, …) → same kind`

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

They follow the core, in this order: `shapes/primitives, shapes/mirroring, shapes/palettes, shapes/seating, shapes/grouping`; `curves`; `realistic/layers, realistic/bases`; `glass/optical, glass/lacquer, glass/checks`; `pictures`. Anything else is one call away, `guide(topic=...)`: `joints`, `buildings`, `stone`, `scatter`, `terrain`, `creatures`, `rigs`, `organic`, `painted`, `toon`, `soft`, `looks`, `export`, `printing`, `models`, `library`, `checks`.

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

# Realistic PBR — Materials, Styles, and Baked Texture Sets

**Use this when** an asset should look real (a stove, a toolbox, a bench, an anvil), or whenever
surfaces should be described by what they are made of (oak, granite, cast iron, brass, leather)
with coatings, wear, grime, rust or soot; `mw.material(...)` works in every style, but its age shows in
`painted` and `realistic`, not `neutral` (nor in `flat` or `toon`: age those with a look's `age` dial,
`looks`; `neutral` with geometry, `chip` and dents). The procedural
`texture()`, `grime()` and `streaks()` calls and automatic UVs are at the end. Glass, liquids and
cut-outs are in `glass`. Examples: `examples/toolbox.py`, `examples/park_bench.py`,
`examples/brick_oven.py` (library entry `anvil_stump`).

*This pack takes the sections `layers`, `bases` of this chapter; the rest (`styles`, `baked`, `views`, `real`, `textures`): `guide(topic="realistic/<section>")` or `guide(topic="realistic")`.*

## Layered Materials

Describe surfaces by what they are made of rather than flat colours:

```python
iron = mw.material("cast_iron", coating="blacking", wear=0.3, grime=0.2)
door = door.material(iron)          # an immutable mw.Material; or material=iron wherever color= goes
mat = mw.material("oak", tint=pal.oak, deposits=[mw.near(chimney, "soot", radius=0.08, above=0.12)])
mw.materials()                      # every built-in base and coating, one line each
```

- **Built-in bases** (world-scale recipes: colour, roughness, metalness and micro-normals together; more in `realistic/bases`):
  - *Wood:* `oak`, `pine`, `weathered_wood`, `bark` (grain follows each board's longest axis, end-grain rings on the ends).
  - *Stone, earth & masonry:* `granite`, `sandstone`, `limestone`, `slate`, `soil`, `brick`, `plaster`, `terracotta`, `glazed_ceramic`.
  - *Metal:* `cast_iron`, `steel`, `brass`, `copper`.
  - *Soft:* `leather`, `linen`, `cloth`, `silk`, `wool`, `canvas`, `burlap`.
- **Tints and palettes:** `tint` recolours the base; leave it out to keep the natural colour. Untinted bases are exempt from `off_palette`; `tint`, `coating_tint` and `mw.base`'s colour are checked: pass `pal.name`.
- **7 coatings:** films `paint`, `enamel`, `blacking` (with `coating_tint`) and clear `varnish`, intact at `wear=0` and chipping along convex edges as `wear` rises to `1` (steel under worn red paint); crevice deposits `rust`, `soot` and `verdigris`, spreading as `wear` rises.
  - *Dark metal (use this when):* stove iron, gun metal, blackened hinges: keep `cast_iron` or `steel` with `coating="blacking"` and `wear`, not a dark tint or a non-metal.
- **`grime` (`0` to `1`):** darkens and roughens crevices, the lower part near the floor, and ledges.
- **Localized deposits (`mw.near`):** **use this when** soot gathers round a firebox door, rust under a hinge, verdigris round a tap: `mw.near(part_or_socket, "soot", radius=..., amount=..., above=...)` in `deposits=` (an `mw.Deposit`; `above` rises where smoke climbs). Works in `realistic` and `flat`.
- **Bricks modelled one by one:** `mw.material("brick", mortar=False)`.
- **Light sources:** flames, embers, lit screens: `flame.glow("#ffb347", strength=3)` (`toon`) works in every style.
- Parts given only `color=` or `.texture(...)` still work; in `realistic` each texture kind maps to its base.

## Named Bases, Parametric Bases and Layers

More named bases go wherever a base name goes (`mw.material("chrome", wear=0.2)`):

- *Plastics:* `plastic_glossy`, `plastic_matte`, `soft_touch`, `translucent_plastic`, `rubber`, `rubber_worn`, `vinyl`.
- *Metals:* `aluminium`, `chrome`, `gold`, `silver`, `pewter`, `galvanised`, `brushed_steel`, `oil_film`.
- *Organic:* `skin`, `wax`, `bone`, `horn`, `paper`, `cardboard`, `cork`.
- *Mineral:* `concrete`, `asphalt`, `marble`, `porcelain`, `ice`, `gem`, `jade`.
- *Cloth and leather:* `velvet`, `satin`, `denim`, `knit`, `felt`, `leather_smooth`, `leather_pebbled`, `suede`.

**Which steel:** `steel` is polished new stock. For buckets, roofing, bins and farm tin use `galvanised`; for appliances, sinks and machine panels use `brushed_steel`. **Which leather:** `leather_smooth` for belts, straps and saddles, `leather_pebbled` for bags and upholstery, `suede` for boots and gloves; the old `leather` is a coarse hide.

**Parametric base:** dial a surface yourself and pass it as the base:

```python
b = mw.base("#0d3b66", roughness=0.4, metal=0.0, ior=1.5, specular=0.5,
            sheen=0.0, sheen_color=None, anisotropy=0.0, anisotropy_angle=0.0,
            coat=0.0, coat_roughness=0.03, transmission=0.0, thickness=0.0,
            attenuation=None, subsurface=0.0, subsurface_color=None,
            iridescence=0.0, iridescence_thickness=(100, 400), dispersion=0.0,
            relief=0.0, relief_scale=0.01, name="car_paint")
mat = mw.material(b, wear=0.1)     # b is an mw.Base; or material=b anywhere
```

Each dial becomes its glTF extension (sheen, specular, ior, anisotropy, iridescence, diffuse transmission for `subsurface`, dispersion, clearcoat) in `realistic` and `neutral`; `painted` paints metals by sharp highlights in their own hue, `toon` and `flat` keep the colour. Godot 4.8 shows only the base PBR values and transmission. Also `sheen_roughness`, `iridescence_ior`, `relief_kind` (`brushed`, `hammered`, `marble`, ...); see `help(mw.base)`.

**Layers:** one material over another wherever a mask is high:

```python
rust = mw.mask.edges(0.006) * mw.mask.noise(0.05, kind="spots")
moss = mw.mask.facing("up") * mw.mask.cavity()
mat = mw.layers(mw.material("steel"), [
    mw.layer(mw.material("cast_iron", coating="rust"), mask=rust),
    mw.layer(mw.material("felt", tint="#4a6b2a"), mask=moss, opacity=0.8),
])
```

- Sources: `edges(width=0.004)` (at most 0.011 m), `curvature()`, `cavity()`, `occlusion()`, `height(lo, hi)`, `facing(direction)`, `noise(scale, kind, angle)` (`cloud`, `spots`, `streaks`, `grain`; `angle` turns streaks from down to level, 0 to 90), `stripes(along, width, gap, offset)`, `image(img, size)`, `region(part.faces(...))`, `constant(v)`.
- Each is an `mw.Mask`; `mw.layer` returns an `mw.Layer`. Combine with `*`, `+`, `-`, `~`, numbers, `.threshold(at=0.5, soft=0.05)`, `.blur(radius)`, `.remap(lo, hi)`, `.invert()`.
- `stripes("level", width=0.02, offset=0.17)` paints a band 0.17 to 0.19 m above the ground on every shape; `"upright"` draws bars up the sides. `"u"` and `"v"` follow UVs in metres: on a box's sides `u` runs across and `v` is minus the height; on round shapes `v` runs along the profile from the part's own end.
- `realistic` bakes layers; `painted` breaks their edges into strokes; `toon` cuts flat bands; `flat` blends vertex colours. Edge, curvature, cavity and occlusion masks need the bake and read 0 in `toon` and `flat`.
- `region` masks work with `part.material(...)` only. At most 8 layers; layers do not nest. Layers over a `cutout=` material keep its holes.
- Library entries `materials_zoo` and `toy_robot` (`get_entry`) hold the same scripts; a zoo of separate things on the ground passes `apart=True` (`shapes`).

---

# Glass, Liquids, Lacquer, and Cut-Outs

**Use this when** an asset includes windows, display panes, bottles or jars holding liquids, polished lacquered wood or ceramic, or perforated metal grilles, vents, and fretwork—prefer `cutout=` over modelling dozens of tiny holes in geometry, and always put a visible interior or liquid behind transparent shells.

These are materials (`mw.material(...)`, in `realistic`). Glass and liquids export transparent in
`realistic`, `toon` and `painted`; `flat` draws them see-through but exports them opaque.
Tints are hex values or `pal.<name>`, never a bare word. Examples: `examples/potion_bottles.py`, `examples/display_case.py`.

*This pack takes the sections `optical`, `lacquer`, `checks` of this chapter; the rest (`export`): `guide(topic="glass/<section>")` or `guide(topic="glass")`.*

## Optical Materials

Build transparent vessels from three optical bases:

```python
clear_glass = mw.material("glass")                             # clear by default; pass tint=... to colour
frosted = mw.material("frosted_glass", tint="#c8861e")         # diffused rough glass
elixir = mw.material("liquid", tint="#9b1b30", clarity=0.72)   # clarity 0 (opaque) to 1 (clear)
```

- **Optical bases (`glass`, `frosted_glass`, `liquid`):** `glass` is clear by default and takes an optional palette `tint` and `clarity`; `frosted_glass` blurs transmitted backgrounds with higher surface roughness; `liquid` tints and attenuates by depth according to `clarity`. Model walls at realistic thickness (`>= 2 mm`, e.g. `wall=0.004` on a lathe or `0.005` m panes).
- **Filling a vessel:** **use this when** a bottle, glass, cup, bucket or crate holds a liquid or loose material. `oil = flask.fill(level=0.66, material=mw.material("liquid", tint="#c8861e", clarity=0.85), meniscus=True)` returns a closed part that follows the inner wall 0.3 mm inside it, up to `level` (a fraction of the inside height) or `height=` (metres above the inner floor); `meniscus=True` curls the surface up the wall. The vessel needs a `wall=`; a round-bottomed flask works. A powder or sand is any opaque material (`fill(material=mw.material("soil"))`); a solid glass rod or tube is a plain `cylinder` or `rod` in `glass`. Liquids with `clarity` above about 0.6 show what is behind them, tinted by depth: clear oil reads amber, deeper where thicker.

## Lacquer and Cut-Outs

```python
gloss_oak = mw.material("oak", tint="#5a2e1c", coating="lacquer", wear=0.05)
brass_grille = mw.material("brass", cutout="grille", scale=1.2)
custom_fret = mw.material("steel", cutout=mw.cutout_from(outline_points, tile=True))
```

- **`lacquer` coating:** adds a clear glossy dielectric top coat over any base (wood grain, metal, or ceramic still reads clearly underneath, and high `wear` scuffs the sheen). Lacquer fills the grain to a smooth mirror; `varnish` fills it partly.
- **Cut-outs (`cutout=`):** supports built-in patterns `"holes"`, `"slots"`, `"grille"`, `"lattice"`, or a custom 2D polygon via `mw.cutout_from(outline_points, invert=False, tile=False)` (an immutable `mw.Cutout`). Cut-outs bake into the base colour alpha channel (`alphaMode: MASK`, `doubleSided: true`) with opaque RGB dilated into transparent texels so edges never pick up dark or white fringes.

## Optical Checks and Parts View

- `glass_thin` — warns when a `glass` or `frosted_glass` part is thinner than 2 mm (risking z-fighting or vanishing).
- `transparent_inside` — warns when a prominent transparent part has no opaque interior behind it in any view where it is large (usually a missing liquid or object inside).
- `cutout_fringe` — warns when boundary texels on a masked material average far from its opaque colour.
- **`parts` tile:** labels transparent parts `[T]` with a diagonal hatch overlay and alpha-masked parts `[M]` with a perforated dot pattern. See `examples/potion_bottles.py` and `examples/display_case.py`.

---

# Pictures: Image Textures and Decals

**Use this when** a surface needs a picture: a material no built-in base covers, a label, an
emblem, a sign, a crest or a cloth pattern. Examples: `examples/sea_chest.py`,
`examples/tea_tin.py`.

## When to Use a Picture

- **Use a built-in base when** one fits (oak, brick, iron, leather, glass, ...): no image file needed.
- **Use an image texture when** no base covers the material, or the request names a pattern or finish.
- **Use a decal when** a surface carries a design, label, painted emblem, sign, crest, or cloth pattern.

## Asking an Image Tool for a Usable Picture

- **Tiling surface textures:** ask for a **seamless, tileable** texture **straight from above** in **flat, even light** with **no shadows, highlights, perspective, vignette, borders or text**, **one material filling the square frame**, and pick its **real width in metres** (`1.0` for planks).
- **Decals:** ask for a **straight front view**, **centred**, on a **solid plain background** (e.g. solid white for `key="white"` or transparent PNG). For `painted` and `toon` styles, ask for **flat, bold colours** with clean shapes rather than noisy photographic detail.

## Import, Inspect, and Use

Import every picture into `textures/` beside your script first—never read raw downloads directly—with
MCP `import_image(path, name, use="tile"|"decal", size=1.0, source="")`.

Import copies the file untouched into `textures/`, with `<name>.json` (hash, source, analysis) and `<name>_check.jpg` (a 2×2 tile, de-lit view, derived maps, scores, warnings). **Always inspect the check image** before building; re-generate if heavy baked lighting or harsh seams remain.

```python
mat_oak = mw.material(
    mw.image("oak_planks", size=0.85, kind="wood", relief=0.5, delight=True, tile="auto", rotate=0),
    coating="varnish", wear=0.35, grime=0.25,
)
lid.decal(mw.image("guild_emblem"), on="top", at=(0.0, 0.0), size=0.30, layer="paint", key="white")
body.decal(mw.image("tea_label"), on="around", at=(0.0, 0.0), size=(circ, 0.14), layer="print")  # circ: the body's circumference in metres
```

- **Image materials:** work anywhere a base material name does, under coatings, wear, grime, `mw.near`, and `cutout=`. `kind` (`wood`, `stone`, `metal`, `fabric`, `ground`, `plant`, `painted`) tunes roughness and relief; `kind="wood"` follows each board's longest axis (`rotate=` overrides). **Use `grain="along"` when** a picture's grain (its width) must run along a tube's or loft's path, such as bone or a branch; on other parts it follows the longest side. `tile="auto"` repairs edge seams and breaks repetition across large faces with seeded blending (`"plain"`, `"mirror"`, `"blend"` override). Each style adapts it (`flat` and busy `toon` take its average colour).
- **Decals:** project from a named view (`front`, `back`, `left`, `right`, `top`, `bottom`) or wrap round cylinders/lathes (`on="around"`). Alpha is preserved and `key="white"` (or any colour) removes plain backgrounds. `layer="paint"` chips with `wear` and gathers `grime`; `layer="print"` stays crisp. Decals bake into the atlas in all four styles.
- **Text without a picture:** `jar.text("SAL\nAMMON", on="front", height=0.009, color="#3a2414")` (or `group.text`) prints in the engine's own font as a decal; `on="around"` wraps a jar. `at=(u, v)` (also for `decal`) is metres from the part's centre as `on` is seen (right, up; round from the front for `around`). A decal is only as sharp as the atlas: 9 mm capitals read on a small part, but on a large part (a 1 m sign) letters blur and `text_unreadable` warns. Then use `emboss(mw.text(...))`, `.texels(weight=3)`, or `texture_size=2048` with `quality="final"`.

## Image and Decal Checks

- `image_seam`, `image_lit`, `image_blurry`, `image_repeats`, `image_missing` (error), `decal_off_surface`, `decal_stretched`. `report["images"]` lists every picture used with its SHA-256 hash and source.
- `mw.image(name, ...)` returns an `mw.Image` (`name`, `size`, `kind`, `sha256`, `source`, ...);
  a picture missing from `textures/` raises `mw.ImageMissingError` (a `FileNotFoundError`),
  reported as the error `image_missing`.

---

# Worked Example: `toy_robot.py`

The engine's example `toy_robot.py` builds clean for this pack (build it as it is). Copy its structure: a `build(seed)` that makes the big shapes first, places each part on what holds it, and returns `mw.asset(...)`.

```python
"""Plastic toy robot (slice 32): glossy and matte shells, rubber feet, chrome joints, a translucent
visor lit from inside, a painted chest stripe and paint worn off the edges, all from named bases,
one parametric base and layers. Build it in any style: realistic, painted, toon, flat."""

import math

import meshwright as mw


def ball(radius: float, material: mw.Material, name: str) -> mw.Part:
    """A turned ball (a lathe of a half circle)."""
    pts = [
        (max(radius * math.sin(math.pi * i / 10), 0.0005), radius - radius * math.cos(math.pi * i / 10))
        for i in range(11)
    ]
    return mw.lathe(pts, sides=16, material=material, name=name).smooth()


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette(
        {
            "shell_red": "#c8352c",
            "shell_cream": "#ece4d4",
            "limb_grey": "#7d838c",
            "rubber": "#26282b",
            "visor": "#5ad2ff",
            "stripe": "#f2c230",
        }
    )

    # Paint worn off the edges shows the grey plastic underneath; a yellow stripe painted round the
    # chest runs along u (UVs are metres; on side faces v is minus the height, so the stripe from
    # v = -0.185 to -0.163 sits 0.163 to 0.185 m above the ground).
    bare = mw.material("plastic_matte", tint=pal.limb_grey, seed=seed)
    stripe = mw.material("plastic_glossy", tint=pal.stripe, seed=seed)
    worn_edges = (mw.mask.edges(0.004) * mw.mask.noise(0.02, kind="cloud", seed=seed)).threshold(0.5)
    torso_mat = mw.layers(
        mw.material("plastic_glossy", tint=pal.shell_red, seed=seed),
        [
            mw.layer(stripe, mask=mw.mask.stripes("u", width=0.022, offset=-0.185)),
            mw.layer(bare, mask=worn_edges),
        ],
    )
    head_mat = mw.layers(
        mw.material("plastic_matte", tint=pal.shell_cream, seed=seed),
        [mw.layer(bare, mask=worn_edges * 0.8)],
    )
    limb_mat = mw.material("plastic_matte", tint=pal.limb_grey, seed=seed)
    chrome = mw.material("chrome", seed=seed)
    feet_mat = mw.material("rubber_worn", tint=pal.rubber, seed=seed)
    # The visor: a parametric translucent plastic, tinted, lit from inside by a glow.
    visor_base = mw.base(
        pal.visor, roughness=0.25, transmission=0.6, thickness=0.004, subsurface=0.3, name="visor_plastic"
    )
    visor_mat = mw.material(visor_base, glow=pal.visor, glow_strength=1.6, seed=seed)

    feet = []
    legs = []
    for side, x in (("left", 0.045), ("right", -0.045)):
        feet.append(
            mw.box(0.07, 0.03, 0.10, bevel=0.008, material=feet_mat, name=f"foot_{side}").place(
                "bottom", at=mw.Point(x, 0.0, 0.01)
            )
        )
        legs.append(
            mw.cylinder(0.02, 0.075, sides=16, material=limb_mat, name=f"leg_{side}").place(
                "bottom", at=mw.Point(x, 0.028, 0.0)
            )
        )
    hips = mw.cylinder(0.018, 0.13, sides=16, material=chrome, name="hips").turn(90, about="front").place(
        "center", at=mw.Point(0.0, 0.108, 0.0)
    )
    torso = mw.box(0.15, 0.13, 0.10, bevel=0.012, material=torso_mat, name="torso").place(
        "bottom", at=mw.Point(0.0, 0.112, 0.0)
    )
    neck = ball(0.024, chrome, "neck").place("bottom", at=torso.at("top").move(down=0.010))
    head = mw.box(0.12, 0.09, 0.095, bevel=0.012, material=head_mat, name="head").place(
        "bottom", at=neck.at("top").move(down=0.012)
    )
    visor = mw.box(0.09, 0.03, 0.01, bevel=0.004, material=visor_mat, name="visor").place(
        "back", at=head.at("front").move(down=0.01, back=0.004)
    )
    arms = []
    for side, sgn in (("left", 1.0), ("right", -1.0)):
        sx = sgn * 0.091
        shoulder = ball(0.02, chrome, f"shoulder_{side}").place("center", at=mw.Point(sx, 0.215, 0.0))
        arm = mw.cylinder(0.016, 0.085, sides=16, material=limb_mat, name=f"arm_{side}").place(
            "top", at=mw.Point(sx, 0.212, 0.0)
        )
        hand = ball(0.019, chrome, f"hand_{side}").place("top", at=arm.at("bottom").move(up=0.004))
        arms.append(mw.group(f"arm_unit_{side}", shoulder, arm, hand))

    return mw.asset(
        "toy_robot",
        *feet,
        *legs,
        hips,
        torso,
        neck,
        head,
        visor,
        *arms,
        palette=pal,
        style="realistic",
    )
```

---

# Checklist

The checks that most often fire for this pack, each with its fix. Every build reply names the chapter for any other code (`read: guide(topic="...")`); every code is in `guide(topic="checks")`.

- `glass_thin`: Make the glass part at least 2 mm thick. (`glass`)
- `transparent_inside`: Put something opaque behind or inside the glass (the liquid or the contents the request implies). (`glass`)
- `metal_tint`: Tint metals lightly; for blackened iron use a `blacking` coating. (`realistic/views`)
- `decal_off_surface`: Place the decal on the part's surface (`seat` it), not in the air. (`pictures`)
- `cutout_fringe`: Match the masked material's edge colour to its opaque colour. (`glass`)
- `hidden_parts`: A part no view can see: remove it, or show it with `cutaway`, an opening or `mw.allow`. (`checks/pitfalls`)
- `floating_parts`: Make the part touch what holds it (real triangles, 1 mm): `.seat`, `.place`, a longer rod; `apart=True` for things that stand apart. (`checks/pitfalls`)

Then look at the sheet: sizes against the grid in `front` and `left`, every part where it belongs in `parts`, and the whole against the request. Stop when the report is clean and the sheet matches the request.
