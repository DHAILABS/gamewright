<!--
meshwright guide source: chapter "shapes", served by guide(topic="shapes").
title: Shapes and placement: primitives, anchors, seating and fitting, mirroring, repeating, merging, palettes, seeds, chips, wraps, assertions, dents, lattices and straps
guard: 2791
names: Color Palette Point ORIGIN Part Group Asset box lathe cylinder rod extrude palette group
  merge merge_by_bone asset build_seed Random Expectation Allowance wrap expect_contact expect_gap
  expect_within allow_overlap allow .at .band .bone .bounds .chip .edge .face_point .flush
  .gradient .mirrored .move .name .named .place .repeat .around .seat .size .turn .smooth .scale
  Selection along .faces .edges .inset .extrude .bevel .loop_cut .knife .solidify .shade
  .push .pull .inflate .pinch .deform .wrap_onto Lattice lattice band_around
  .cut .union .intersect .drill .engrave .emboss Shape2D text

Maintainers: new text on basic primitives, placing and fitting parts, shared Part/Group members,
mirroring/repeating/merging, palettes and colours, seeds, wear chips, wraps and script assertions
belongs here. Never edit docs/GUIDE.md: run `uv run python -m meshwright._guides` after editing.
Raise `guard:` by exactly the words you add; add new public names to `names:`. See core.md's header.
-->
# Shapes and Placement

**Use this when** making anything: every asset starts from these primitives, anchors and fitting
calls. Read `joints` for moving parts and `curves`
for curved parts. Examples: the bookshelf and barrel below (library entries `bookshelf`,
`signpost`, `barrel`, `table_square`, parts `planked_top`, `leg_frame`, `banded_lathe`).
Every maker also takes `material=mw.material(...)` in place of `color=` (`realistic`).

<!-- section: primitives -->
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

<!-- section: mirroring -->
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

<!-- section: palettes -->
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

<!-- section: wear -->
## Wear chips and wraps

- `shape.chip(count, *, size=0.02, seed=None, edges="corners" | "edges" | "all") -> Self`: knocks
  `count` seeded, irregular planar chips of size `size` m off any closed part's corners, edges, or
  both (watertight, keeping UVs and materials; e.g. plinths, stone steps, crates). Legacy: a float
  first argument (`chip(0.02)`, not `chip(5)`) makes old pale corner bevels instead.
- `mw.wrap(rod, *, width=0.02, thickness=0.003, pitch=None, overlap=0.3, start=None, end=None, color=None, material=None, name=None) -> Part`
  Winds a closed helical overlapping strap round a `cylinder`, `lathe`, or `rod` between heights
  `start` and `end`, ends tucked cleanly into the rod (leather grips, bandages, rope or wire wraps).

<!-- section: seating -->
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

<!-- section: grouping -->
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

<!-- section: editing -->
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

<!-- section: dents -->
## Dents, Lattices and Straps

**Use this when** an object should look used, soft or bent (a dented churn or bucket, a bulging sack, a bent handle), or a strap, band or label must lie on a curved or dented body. See `examples/milk_churn.py` (library entry `milk_churn`).

```python
body = body.push(body.at("front"), radius=0.07, depth=0.016)        # a dent
body = body.pull(body.at("left"), radius=0.05, depth=0.01, falloff="sphere")
lid = lid.push(lid.faces("top"), radius=0.02, depth=0.005)           # faces, with a band
sack = sack.inflate(0.01)
sack = sack.pinch(sack.at("top").move(down=0.08), 0.06, 0.4, around="up")   # tied neck
lat = mw.lattice(handle, divisions=(2, 3, 2)).move_point((1, 1, None), back=0.06)
handle = handle.deform(lat)
strap = mw.band_around(body, at=0.36, width=0.034, thickness=0.004, material=leather)
label = label.seat(on=body, at="front", axis="front").wrap_onto(body, offset=0.0005)
```

- `push(at, radius, depth, falloff="smooth", toward=None)` and `pull(...)`: `at` is a point on the surface (such as `part.at("front")`) or a face selection. The surface moves `depth` m in (out) at `at`, fading to nothing at `radius`; falloff `"smooth"` (a round dent), `"sphere"`, `"sharp"` (a ding) or `"linear"`; `toward="left"` sets the direction (default: the surface normal).
- `inflate(amount, where=None, radius=0)`: along each vertex's own normal; negative shrinks.
- `pinch(at, radius, amount, around=None)`: draws the surface toward `at` by the fraction `amount` (0 to below 1); `around="up"` draws toward the line through `at` (a waist).
- `mw.lattice(shape, divisions=(2, 2, 2))` (2 to 12 points each way): a box of control points round a part or group (an `mw.Lattice`). `move_point(which, up=...)` and `scale_points(which, x, y, z)` return a moved copy; `which` is an index `(i, j, k)` counted from the right, bottom and back (`None`: every point that way) or words such as `"top"`, `"top_left"`, `"all"`. `part.deform(lat)` and `group.deform(lat)` bend smoothly; unmoved points change nothing.
- `part.wrap_onto(target, offset=0.0005)`: the faces that look at the target follow its surface `offset` above (into dents, round a crate's corners); the rest keeps its height above them. `mw.band_around(shape, at, width, thickness, about="up")` is the one-call strap round a body, centred `at` m above its lowest point.

Each returns a new closed part, refined only where it bends; selections still find their faces and the part's UVs carry over, so a dent leaves no texture seam.

**Pitfalls:** dent first, then wrap, so a strap follows the dent. Place a part for `wrap_onto` close to the target, its underside toward it.

<!-- section: cuts -->
## Cuts, Holes and Lettering

**Use this when** a part needs a real hole, slot, window, pip or recess, two solids must become one, or letters must be geometry (a printed name tag, a stamped label). See `examples/print_name_tag.py`.

```python
die = body.cut(pips, cap_color="#1a1a1a")           # a part, a group or a list
nut = hexagon.intersect(double_cone).drill(0.008, on="top")
tag = tag.drill(0.005, on="top", at=(-0.023, 0))
tag = tag.engrave(mw.rect(0.036, 0.0012), 0.0006, on="top", at=(0.005, -0.007))
tag = tag.emboss(mw.text("ASTRID", 0.009, weight=0.16), 0.0008, on="top", color="#f4f1e8")
can = can.engrave(mw.text("OIL", 0.012), 0.001, on="around")
```

- `cut`, `union` and `intersect` take closed parts and give one closed part; faces keep their colour, material and UVs, and new faces take the cutter's (or `cap_color=`, `cap_material=`). A cutter that misses warns `boolean_missed`; an open part is an error. Unlike `merge`, `union` removes the faces inside.
- `drill(diameter, on=, at=, depth=None, countersink=None)`: round holes from a side, in metres like the model (an M3 clearance hole: `drill(0.0034, ...)`), through unless `depth` is given; `at` (right, up as the side is seen) may be a list. Each is listed in `report["holes"]`. For a flat-head screw give `countersink=` (the head's diameter, a 90° cone); a counterbore (a stepped seat for a cap screw) is not there yet. `drill` makes the hole in the model, so it shows in the game model and in the print; printed, it is cut at its size plus the shop's compensation and listed in `report["print"]["holes"]` (`"made_by": "drill"`). For a hole in the print only, use `mw.hole` (millimetres, printing chapter).
- `mw.text(string, height, weight=0.14, spacing=0, align="center")` is a 2D `Shape2D` (small letters are set as small capitals); `engrave(shape, depth)` and `emboss(shape, height)` take it, `mw.circle`, `mw.rect` or a point list, on a flat side or `on="around"` a cylinder or lathe. `at=(u, v)` is metres from the part's centre as the side is seen (right, up); `around` measures u round from the front. A round part you cut takes its sides from its size, not `detail`: give it `sides=`. A shape that does not fit warns `text_overflow` (`shape_overflow`); it is not clipped. `part.text` stays a decal.

**Pitfalls:** a lathe is centred on its height: move it to its profile's middle before cutting.

<!-- section: examples -->
## Complete Examples

### Example 1: Bookshelf (`examples/bookshelf.py`)

```python
"""Bookshelf asset example for meshwright."""

import random
import meshwright as mw


def _shade_hex(base_rgb: tuple[int, int, int], delta: int) -> str:
    r, g, b = (max(0, min(255, c + delta)) for c in base_rgb)
    return f"#{r:02x}{g:02x}{b:02x}"


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    shift = rng.randint(-14, 14)

    frame_color = _shade_hex((122, 82, 48), shift)
    shelf_color = _shade_hex((142, 98, 60), shift)
    back_color = _shade_hex((88, 58, 34), shift)

    width, height, depth = 0.80, 1.60, 0.30
    board, back_t = 0.025, 0.015
    side_h, inner_w, inner_d = height - 2 * board, width - 2 * board, depth - back_t

    base = mw.box(width, board, depth, color=frame_color, name="base").place("bottom", at=mw.ORIGIN)
    side_left = mw.box(board, side_h, depth, color=frame_color, name="side_left").place(
        "bottom_left", at=base.at("top_left")
    )
    side_right = mw.box(board, side_h, depth, color=frame_color, name="side_right").place(
        "bottom_right", at=base.at("top_right")
    )
    top = mw.box(width, board, depth, color=frame_color, name="top").place(
        "bottom_left", at=side_left.at("top_left")
    )
    back = mw.box(inner_w, side_h, back_t, color=back_color, name="back").place(
        "bottom_back", at=base.at("top_back")
    )
    shelves = [
        mw.box(inner_w, board, inner_d, color=shelf_color, name=f"shelf_{i}").place(
            "front", at=base.at("top_front").move(up=(side_h / 4) * i)
        )
        for i in range(1, 4)
    ]
    return mw.asset(
        "bookshelf",
        mw.group("frame", base, top, side_left, side_right, back),
        mw.group("shelves", shelves),
        budget=300,
    )
```

### Example 2: Barrel (`examples/barrel.py`)

```python
"""Oak barrel asset example for meshwright."""

import random
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    pal = mw.palette({
        "oak_light": "#91663c", "oak_mid": "#7b5431",
        "oak_dark": "#654224", "oak_lid": "#855d37", "iron": "#303338",
    })
    shades = [pal.oak_light, pal.oak_mid, pal.oak_dark]
    off = rng.randrange(len(shades))
    staves = shades[off:] + shades[:off]
    bulge = 0.30 + rng.uniform(-0.01, 0.01)

    body = mw.lathe(
        [(0.24, 0.0), (0.275, 0.16), (bulge, 0.42), (0.275, 0.68), (0.24, 0.84)],
        sides=12, color=staves, cap_color=pal.oak_lid, name="body",
    ).place("bottom", at=mw.ORIGIN)
    hoops = mw.group(
        "hoops",
        body.band(0.06, 0.11, thickness=0.012, color=pal.iron, name="hoop_bottom"),
        body.band(0.39, 0.45, thickness=0.012, color=pal.iron, name="hoop_mid"),
        body.band(0.73, 0.78, thickness=0.012, color=pal.iron, name="hoop_top"),
    )
    lid = mw.cylinder(0.225, 0.025, sides=12, color=pal.oak_lid, name="lid").place(
        "bottom", at=body.at("top")
    )
    bung = mw.cylinder(0.028, 0.018, sides=8, color=pal.oak_dark, name="bung").place(
        "bottom", at=lid.at("top").move(front=0.09)
    )
    return mw.asset("barrel", body, hoops, mw.group("top", lid, bung), budget=500, palette=pal)
```
