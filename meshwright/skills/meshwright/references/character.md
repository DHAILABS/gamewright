# meshwright guide pack: animated creature

**This pack** is the guide cut to what you are making. Purpose: A creature or character that moves: an animal, a monster, a person.
It covers standard rigs and ready-made clips, bones, skinned lofts, poses and walk cycles, fur and feathers, blended organic bodies, and sockets for held items. It leaves out box modelling, curves, game-engine export and morph targets, buildings, terrain, stone, scatter, soft goods, glass, pictures and the library.
Read it all once, then build; fetch other chapters (`guide(topic="soft")`) or sections (`guide(topic="shapes/dents")`) only when needed.
The script's first lines: `# request: ...`, `# purpose: character`, `# style: ...`.
To 3D print it, read `guide(pack="print")`: millimetres, print checks, 3MF.
No style was chosen: ask the user, or use the project's house style (`house_style.json`, `guide(topic="looks/house")`), then fetch the style's chapter (styles: `flat`, `toon`, `painted`, `realistic`, `neutral`; `guide(pack="character", style="toon")` serves the pack with it).

In this pack: the core's loop, the calls the pack uses, the core's conventions, the pack's chapters, the worked example `rig_troll.py` and a checklist.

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
- `mw.expect_gap(a, b, *, axis, min_gap=0.0, max_gap) → Expectation`
- `mw.expect_within(inner, outer, *, margin=0.0) → Expectation`
- `mw.allow_overlap(a, b, reason) → Allowance`
- `shape.scale(x, y, z, *, around) → same kind`
- `shape.named(name) → same kind`
- `shape.smooth(crease=40.0) → same kind`
- `part.edge(which) → Path`
- `part.band(lower, upper, *, thickness, color, material) → Part`
- `shape.face_point(face, uv) → Point`
- `part.extrude(faces, distance, *, taper=0.0, steps=1, material) → Part`
- `shape.deform(lattice) → same kind`

**joints**

- `mw.socket(name, at, *, facing="up") → Socket`
- `shape.hinge(at, about, *, max, min=0.0) → same kind`
- `shape.slider(toward, *, max, min=0.0) → same kind`
- `socket.on(bone) → Socket`

**curves**

- `mw.path(*points, smooth=True, closed=False) → Path`

**creatures**

- `mw.groom(flow="down", *, lift=0.3, clump=0.3, curl=0.0, droop=0.0, spread=14.0, away, toward, …) → Groom`
- `mw.fur_patch(at, radius, *, length=1.0, density=1.0, color, tip, flow, away, toward, …) → FurPatch`
- `mw.feather(length, width, curve=0.0, *, color, tip) → Feather`
- `mw.feather_row(feather, along, count, *, toward="back", up, lengths, fan=0.0, color, alpha="mask", seed, …) → Part`
- `mw.whiskers(at, *, toward="left", count=5, length=0.06, spread=24.0, droop=0.25, radius=0.0005, color="#f2efe8", …) → Part`
- `mw.bone(name, head, tail, *, parent) → Bone`
- `mw.skeleton(name, *bones, root) → Skeleton`
- `mw.section(at, width, height, *, round=1.0, w_along) → Section`
- `mw.loft(sections, *, sides, color, material, caps=True) → Part`
- `mw.pose(…) → Pose`
- `mw.clip(name, seconds, keys, *, loop=True, morphs, loose=False) → Clip`
- `mw.leg(upper, lower, foot, *, ground=0.0) → Leg`
- `mw.walk(skeleton, *, legs, seconds, stride, lift, lands, down=0.65, body_bob=0.02, …) → Clip`
- `shape.on(bone) → same kind`
- `part.skin(*bones, blend=0.15) → Part`
- `part.fur(length, density, *, groom, color, tip, width, segments, patches, only, …) → Part`
- `part.hair(length, density, *, groom, color, tip, width, segments, patches, only, …) → Part`
- `part.feathers(feather, density, *, groom, patches, only, alpha="mask", seed) → Part`
- `skeleton.bone(name) → Bone`
- `skeleton.bind(*items) → Any`
- `skeleton.clip(name, *, speed=1.0, weight=0.5, energy=0.5, handed="right", travel=False, …) → Clip`
- `skeleton.clips(names, *, speed=1.0, weight=0.5, energy=0.5, handed="right", travel=False, …) → list[Clip]`
- `bone.at(fraction) → Point`
- `pose.merge(other) → Pose`
- `pose.plant(feet, root, *, rig) → Pose`
- `clip.with_keys(keys) → Clip`

**rigs**

- `mw.person(sex="female", *, age=25.0, height, weight=0.5, muscle=0.5, frame=0.0, hips=0.0, legs=0.0, …) → Person`
- `mw.rig.humanoid(*, hips, neck, head, shoulder, elbow, wrist, knee, …) → Skeleton`
- `mw.rig.quadruped(*, hips, withers, head, nose, tail_root, tail_tip, hip, …) → Skeleton`
- `mw.rig.clips(rig, names, …) → list[Clip]`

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

They follow the core, in this order: `shapes/primitives, shapes/seating, shapes/grouping`; `joints/sockets`; `creatures`; `rigs/fit, rigs/bind, rigs/clips, rigs/checks`; `organic`. Anything else is one call away, `guide(topic=...)`: `curves`, `buildings`, `stone`, `scatter`, `terrain`, `realistic`, `painted`, `toon`, `glass`, `soft`, `pictures`, `looks`, `export`, `printing`, `models`, `library`, `checks`.

---

# Shapes and Placement

**Use this when** making anything: every asset starts from these primitives, anchors and fitting
calls. Read `joints` for moving parts and `curves`
for curved parts. Examples: the bookshelf and barrel below (library entries `bookshelf`,
`signpost`, `barrel`, `table_square`, parts `planked_top`, `leg_frame`, `banded_lathe`).
Every maker also takes `material=mw.material(...)` in place of `color=` (`realistic`).

*This pack takes the sections `primitives`, `seating`, `grouping` of this chapter; the rest (`mirroring`, `palettes`, `wear`, `editing`, `dents`, `cuts`, `examples`): `guide(topic="shapes/<section>")` or `guide(topic="shapes")`.*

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

# Moving Parts and Attachments: Joints and Sockets

**Use this when** a part opens, slides or turns (doors, lids, flaps, drawers, gates, wheels, sails)
or the asset carries attachment points for a game (lanterns, loot, handles, riders). Example: the
cabinet below (library entries `cabinet`, `loot_chest`, `gate`, part `hinged_lid`).

*This pack takes the sections `sockets` of this chapter; the rest (`joints`, `pitfalls`, `example`): `guide(topic="joints/<section>")` or `guide(topic="joints")`.*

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

---

# Creatures and Animation

**Use this when** making a character, creature, or asset with a skeleton or keyframed clips
(a rocking beam, a waving flag on bones, a walk cycle). For smooth blended
bodies read `organic` too; for blend shapes (morph targets) read `export`. Examples:
`examples/strider.py`, `examples/pump_jack.py`, `examples/toad.py` (library entry `toad`),
`examples/skeleton_duel.py` (two skeletons). For a person or a four-legged animal, `rigs` fits a
standard rig, binds the body and gives ready-made clips.

## Bones, lofts, skinning, and clips

- `mw.bone(name, head, tail, parent=...)` (a `Bone`) and `mw.skeleton(name, *bones)` (a `Skeleton`): a rest-pose hierarchy,
  each bone from pivot `head` to `tail` (`bone.at(f)`: `0` head to `1` tail). Parts and bones share
  one namespace: call them `head_mesh` and `head_bone`. Exports glTF bone nodes and a `skin`.
- `shape.on(bone)` binds a `Part`, `Group` or `Socket` rigidly to `bone` (feet, armour, heads, jaws).
- `mw.loft(sections)` through `mw.section(at, width, height, round=...)`s (a `Section`; `round` `0` a
  chamfered rectangle to `1` an ellipse): a closed tube in place through non-crossing sections.
  **w runs along the asset's left-right, unless the path runs left-right (then it lies flat across
  the path).** `section(..., w_along="front")` names another direction.
- `loft.skin(*bones, blend=0.15)` weights a loft along a bone chain, blending within `blend` m of the
  joints; skinned and `.on()` parts of a skeleton export as one skinned mesh.
- `mw.clip(name, seconds, keys, loop=True)` (a `Clip`) maps times to `mw.pose(...)`s (a `Pose`):
  `mw.pose(arm=("right", 30), spine=[("up", 5), ("left", 4)], root=mw.Point(0, 0.02, 0))`. Each keyword
  takes a `PoseValue`: one `PoseTurn` (direction and degrees), a list of them, or a `Point`
  move (the root's in asset axes, another bone's in its parent's turned frame: `pelvis=[("right", 10),
  mw.Point(0, -0.04, 0)]` crouches). The word names the axis turned about (right-hand rule), not the
  tip's path: `("front", 95)` raises an A-pose left upper arm, `("up", 95)` swings it back. Turns
  apply at each bone's head; `pose.merge(other)` combines. With `loop=True`, omit the end key or
  match the start (`clip_loop` otherwise); pass via `mw.asset(..., clips=[...])`.
- `pose.plant(feet=["foot_l", "foot_r"], root=mw.Point(0, -0.15, 0)) -> Pose` **Use this when** a
  crouch, lunge or swing must keep the feet on the ground: it bends each foot's two-bone leg so the
  foot stays where it stands at rest (or moves it: `feet={"foot_l": mw.Point(0, 0, 0.3)}`). Clips
  add planted in-between keys.
- `mw.clip(..., loose=True)` or `mw.group(..., loose=True)`: pieces that part a little when moved
  (a skeleton's bones, chain links); allows `floating_when_moved` for that clip or group, with a
  reason if you pass a string.
- `mw.walk(skeleton, legs=[mw.leg(upper, lower, foot)], seconds=..., stride=..., lift=..., lands=...)`
  (each an `mw.Leg`, of bones or bone names): an in-place looping walk (24 keys/s, `.keys`/`.with_keys()`) by two-bone IK in
  each leg's rest plane. It moves only the legs (and `body_bob`, `body_roll`); a
  standard rig's `rig.clip("walk")` swings the arms too:
  - **`lands`**: a dict from each leg's upper bone name to its footfall fraction: `{"thigh_l": 0.0, "thigh_r": 0.5}`; for four legs 0, 0.25, 0.5, 0.75.
  - **`down`**: `0.55`–`0.70` keeps ground support while planted feet track back at `stride / seconds`.
  - **`stride`**: keep `0.5 * down * stride` inside leg reach so IK never clamps or slides.
- **Several characters:** `mw.asset(..., rigs=[rig_a, rig_b])` adds skeletons that no group
  carries; each has its own root and bone names (prefix them), and one clip may key bones of all.
  A skeleton inside a group moves, turns and scales with the group. A second copy of a figure:
  `examples/skeleton_duel.py`.
- Parts on bones or moved by clips cast no baked occlusion onto static parts (a figure walks away
  from its shadow); `mw.asset(..., bake_onto_static=True)` bakes it anyway.
- Viewers frame the rest pose, so a clip that jumps or travels needs a floor under the whole path
  or a wider frame.

## Fur, hair, feathers and whiskers

**Use this when** making fur, hair, a mane, beard or bird: cards (small
alpha-cut strips) grown over a body part. Example: `examples/fox.py` (library entry `fox`).
- `body.fur(length, density, *, groom=None, color, tip=None, width=None, segments=None, patches=None, only=None, alpha="mask", seed, name)`
  A new part of `density` cards per m² (each `length` m, 2 to 4 segments) rooted on `body`, `color`
  at the root and `tip` at the tip; add it to the asset beside `body`. `only=[patches]` grows cards
  in those patches alone (a mane). Cards follow the body's bones. Tint the body darker than
  the fur so gaps read as depth. 10,000 to 15,000 cards per m² with `segments=2` covers a fox.
  Parts under 6 cm need density × length × width ≥ 3 (2 for hair)
  (`cards_sparse` names the density); give smaller parts a fur-coloured material instead.
- `body.hair(...)`: the same with long, narrow, drooping strands (a head of hair, a mane). On a
  small root (a plume's stalk) the strands follow `flow` and `droop` rather than its surface.
- Card parts move with `part.deform(lattice)`, each card kept whole on its root; other deformers
  (bend, twist) break them: reshape the body before growing, or comb with `groom(along=)`.
- `mw.groom(flow="down", *, lift=0.3, clump=0.3, curl=0.0, droop=0.0, spread=14.0) -> Groom`
  Combs cards toward a direction word or vector, or `away=`/`toward=` a point, or `along=` a
  path (a tail). `lift` 0 lies flat, 1 stands up; `clump` draws tips together.
- `mw.fur_patch(at, radius, *, length=1.0, density=1.0, color=None, tip=None, flow=None) -> FurPatch`
  In `patches=[...]`: a round region with factors of length and density (`density=0.0` leaves a
  nose bare), its own colours (a white chest, black stockings) or its own flow.
- `mw.feather(length, width, curve=0.0, *, color, tip) -> Feather`, then `body.feathers(feather, density, groom=...)`
  for overlapping feathers over a body, or `mw.feather_row(feather, along=path, count, toward="back", up=None, lengths=(1.0, 0.6), fan=0.0, on=None, lift=0.0)`
  for a wing edge or tail fan. `toward` is the way every feather points; `up` turns its face about
  that axis (default: away from the centre line); `fan` spreads
  feathers in the plane of their faces, in degrees across the row. `on=body` lays the row along
  the body's surface and binds it to its bones; `lift` (0 to 1) stands it off by up to 90°.
- `mw.whiskers(at, *, toward="left", count=5, length=0.06, spread=24, droop=0.25)`: thin tapered
  tubes, mirrored across x = 0; put them `.on(head)`.
- Styles: realistic and painted draw cards with an alpha-tested strand atlas (`alpha="blend"`
  for soft edges at a sorting cost); toon and flat draw a few large outlined tufts, which on a furry body read as scales (use painted for fur); neutral exports
  the alpha mask only. The budget counts card triangles; `report.json`'s `"cards"` lists each card
  part's count and lengths.

**Filmstrips & making a creature:**
- Each clip writes `<name>_<clip>_film.png` (ortho-left frames over front-left frames, times
  printed). Clips never appear on the sheet; `--render "film <clip>"`
  renders one alone and MCP `build` returns paths in `files["films"]`. `"film strike: keys"` shows
  the clip's key times and `"film strike: 16"` 2 to 32 even frames, in rows of eight.
- **Creature workflow:** for people or quadrupeds start from `rigs`; by hand, build the skeleton and body loft first and check the sheet; add legs (knees
  bent slightly in their rest plane) and rigid `.on(bone)` head/foot parts overlapping joints; then
  add `walk` and `stand` clips and check the filmstrips.

---

# Standard Rigs

**Use this when** a person, monster or quadruped should move: fit a rig, bind, take clips (or `mw.person`). Hand-made bones: `creatures`. Examples: `examples/rig_troll.py`, `examples/rig_elf.py`, `examples/rig_wolf.py` (library `rig_troll`, `rig_elf`, `rig_wolf`).

*This pack takes the sections `fit`, `bind`, `clips`, `checks` of this chapter; the rest (`landmarks`): `guide(topic="rigs/<section>")` or `guide(topic="rigs")`.*

## Fit a rig

- Rigged `Person` (`mw.person`): `mw.asset("smith", p, clips=[p.clip("walk")])` (`p.body`, `p.rig`). Adults only. `age` defaults to 25 and must be at least 18, including in shape keys. Anatomy is off by default. Enable it with `anatomy=True` (`penis=` 0..1; `areola_size=`, `nipple_size=`, `nipple_projection=`, `nipple_ratio=`, `areola_color=`, `nipple_color=`). Women: `pregnancy=`, `bust_shape=` (`"round"`, `"teardrop"`, `"conical"`, `"torpedo"`, `"slender"`, `"shallow"`, `"wide-set"`, `"close-set"`, `"east-west"`) or `bust_*` dials, `bust_asymmetry=`, `seed=`. `regions=` pulls regions (`size`, `width`, `length`, `depth`, `girth`, `move`), e.g. `regions={"head": {"width": 1.6}}`; past-range: `beyond_human`.
- Face dials (`regions=`, 39-point `p.face_landmarks`): `forehead`, `brows`, `cheekbones`, `chin`, `eyes`, `nose_bridge`, `nose_tip`, `nostrils`, `lips`/`lip_upper`/`lip_lower`, `mouth_corners`, `ear_lobes`, `ear_tips`, plus `angle`, `curve`, `square`, `fold`, `point`, `flare`, `fullness`; group `move` mirrors `x`.
- Expressions (`expressions="standard"` default; `"vrm"`, `"none"`, or list): 15 sparse keys (`happy`, `angry`, `sad`, `relaxed`, `surprised`, `afraid`, `disgusted`; `blink`, `blinkLeft`, `blinkRight`; `aa`, `ih`, `ou`, `ee`, `oh`) on bodies and `follow_skin=True` parts (`report["person"]["face"]["expressions"]`). `p.face_rig` gives eye centres and forward axes in `Head` (`±30°` yaw, `20°` up, `25°` down; ~1/3 upper-lid follow). Dialogue: set feeling `0..1`, timer `blink`, drive `aa`–`oh`, turn `LeftEye`/`RightEye` to camera.
- Clothes: `p.bind(part, follow_skin=True)` pushes outside skin and skins it (`over=`, `regions=`, `push=`, `push_limit=`, `bone=`, `seat=`/`anchor=`, `covers=`/`side=`). `p.fit(garment, clips=...)` reports `by_clip`, `by_key`, `worst_simultaneous`, `distortion`, `coverage`, `push`, `seat`, `ground`; warnings `garment_pokes_through`, `rigid_part_bends`, `stiff_part_stretches`, `attachment_slips`. `mw.asset(..., fit=report)` reuses fits.
- Shape keys: `morphs={name: {setting: value}}` takes layout-preserving `person()` settings (refuses `sex`, `anatomy`, `detail`, `fingers`). `morphs="stepped"` creates eight keys for age, weight and muscle. `follow_skin=True` parts inherit keys. Moved bones export `extras.joint_offsets`; `report["person"]["keys"]` logs bytes, symmetry, offsets.
- `p.hand("right", "grip", diameter=0.03)`: fingers-only (`"fist"`, `"open"`, `"point"`, `amount=`). `p.clip("prayer")`; `p.clip("kneel", side="right", rear_foot="toes"|"flat")`.
- `mw.rig.humanoid(*, height=None, build="average", pose="T", name="rig", <landmarks>=None, mirror=True) -> Skeleton`
  Pass `height=` or landmarks (`hips`, `neck`, `head`, `shoulder`, `elbow`, `wrist`, `knee`, `ankle`, `toe`, `hip`, `thumb`, `fingers`). Godot `SkeletonProfileHumanoid` bones under `Root`: `Hips`, `Spine`, `Chest`, `UpperChest`, `Neck`, `Head`, `LeftEye`, `RightEye`, `Jaw`, `Left...`/`Right...` `Shoulder`..`Toes`. Left (+X) mirrors right; `build=` (humanoid: `"average"`, `"slender"`, `"stocky"`, `"heavy"`) fills omitted landmarks; `thumb=`/`fingers=` add fingers; `pose="T"|"A"`.
- `mw.rig.quadruped(*, height=None, build="average", name="rig", <landmarks>=None, mirror=True) -> Skeleton`
  (alias `four_legged`; `height=` at withers, `build=` `"average"`, `"slender"` or `"heavy"`; landmarks in `guide(topic="rigs/landmarks")`): head +Z; `Root`, `Hips`, `Spine1`..`Chest`, `Neck1`..`Head`, `Jaw`, `Tail1`..`Tail4`, `Left...`/`Right...` hind/front legs.
- Bad landmarks raise `mw.rig.Error`; straight joints nudge toward their fold.

## Bind the body

- `rig.bind(*parts) -> Part | list` (or `part.skin(rig)`): automatic bone-heat weights (≤ 4 bones/vertex, normalised); surface-following separates limbs.
- Rigid pieces: `.on(rig.bone(name))`. Fur/hair cards follow skin.

## Ready-made clips

- `rig.clips(names=None, **dials)` / `rig.clip(name, **dials)`.
  Humanoid (`mw.rig.HUMANOID_CLIPS`, `p.clips()`): `idle`, `walk`, `run`, `jump`, `crouch`, `attack`, `hit`, `die`, `sit`, `wave`.
  People (`mw.rig.PEOPLE_CLIPS`, `p.clips("all")`): adds `kneel`, `sit_down`/`sit_idle`/`stand_up`, `sit_drink`/`sit_pour` (`table_height`, `cup_at`/`jug_at`, `cup_path`/`jug_path`), `chop`/`dig`/`hammer`, `talk`, `carry_idle`/`carry_walk`/`carry_one_idle`/`carry_one_walk`, `cast`, `shove`/`pushed`/`pushed_down`/`push_walk`.
  Face (`mw.rig.FACE_CLIPS`, `p.clips("face")`): `blink` (`seed=` jitter), `talk` (`aa`–`oh` + `Jaw`; `face_only=True`), one-shots `smile`, `frown`, `angry`, `sad`, `surprised`, `afraid`, `disgusted`, `look_around`; additive over body clips, writing `extras.meshwright.active_morphs`.
  Quadruped (`mw.rig.QUADRUPED_CLIPS`): `idle`, `walk`, `trot`, `run`, `sit`, `lie`, `attack`, `hit`, `die`.
- Dials: `speed` (0.25..3), `weight` (0..1), `energy` (0..1), `handed`, `travel=True`, `seat_height`/`seat_depth`, `table_height`/`cup_at`/`jug_at`/`steady`, `load_width`, `force`, `direction`, `effort`, `strength`, `seed`.
- `clip.extras` (glTF `animations[i].extras`, `report["clips"]`): `speed_mps`, `grips`, `events`, `seat_point`, `displacement_m`, `cup_path`/`jug_path`, `active_morphs`. Sheets: `--render clips`.
- Ordinary `Clip` (`.with_keys`, `pose.merge`).

```python
import meshwright as mw

def build(seed=0):
    rig = mw.rig.humanoid(height=1.8)
    shapes = [mw.capsule(b.head, b.tail, radius=0.07) for b in rig.bones if b.name != "Root"]
    body = rig.bind(mw.blob(*shapes, blend=0.05, budget=6000, color="#c8a080", name="body").place("bottom", at=mw.ORIGIN))
    hand = rig.bone("RightHand")  # place before .on()
    sword = mw.box(0.05, 0.9, 0.02, color="#b8b8c0", name="sword").place("top", at=hand.at(0.5).move(up=0.1)).on(hand)
    return mw.asset("hero", rig, body, sword, clips=rig.clips(energy=0.7))
```

## Motion and skin checks

Every skinned clip is checked (warnings with `clip`, `bones`, `time_s`): `foot_slides`, `foot_sinks`, `limb_through_body`, `joint_bends_backward`, `skin_stretches`, `skin_unweighted`, and `skin_crosses_gap` (use `rig.bind` or separate rest limbs). Messages name the key.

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

# Worked Example: `rig_troll.py`

The engine's example `rig_troll.py` builds clean for this pack (build it as it is). Copy its structure: a `build(seed)` that makes the big shapes first, places each part on what holds it, and returns `mw.asset(...)`.

```python
"""A cave troll, 2.4 m, on the standard humanoid rig: heavy build, long arms and a big stone-studded
club. The body is one blob bound to the rig with automatic weights (`rig.bind`), the loincloth and
belt a second bound blob, the club and the eyes rigid on their bones; the ten ready-made clips are
fitted to its proportions with the heavy, unhurried dials. Builds painted; try --style toon or
realistic, and `--render "film walk"` (or any clip) to see it move."""

from __future__ import annotations

import meshwright as mw

CLIPS = ("idle", "walk", "run", "jump", "crouch", "attack", "hit", "die", "sit", "wave")


def build(seed: int = 0) -> mw.Asset:
    pal = mw.palette({"skin": "#7d8a63", "belly": "#9aa37a", "dark": "#4c5638", "cloth": "#6b4a2e",
                      "belt": "#3b2a1c", "wood": "#5e4128", "stone": "#8a8780", "eye": "#e0c040", "nail": "#3a352a"})
    # 1. The rig: the size form (2.4 m, heavy), with the elbows and wrists moved out for long arms.
    rig = mw.rig.humanoid(height=2.4, build="heavy", elbow=(0.95, 1.80, -0.03), wrist=(1.5, 1.80, 0.0), name="troll_rig")
    b = {x.name: x for x in rig.bones}

    def limb(n: str, r0: float, r1: float, a: float = 0.0, z: float = 1.0) -> mw.BlobShape:
        """A capsule along bone n from fraction a to z."""
        return mw.capsule(b[n].at(a), b[n].at(z), radius=r0, end_radius=r1)

    # 2. The body: a pot belly, a hunched back and shoulders, a low heavy head with a jutting jaw,
    # long thick arms ending in big hands, short bowed legs and broad feet.
    head = b["Head"].at(0.35)
    shapes = [
        mw.ellipsoid(0.3, 0.24, 0.24).move(up=1.12, back=0.02),               # pelvis
        mw.ellipsoid(0.34, 0.33, 0.33).move(up=1.36, front=0.09),             # belly
        mw.ellipsoid(0.38, 0.3, 0.28).move(up=1.66, back=0.02),               # ribs
        mw.ellipsoid(0.42, 0.2, 0.26).move(up=1.8, back=0.06),                # shoulders and hump
        limb("Neck", 0.16, 0.14),
        mw.ellipsoid(0.2, 0.22, 0.21).move(up=head.y + 0.04, front=head.z - 0.02),   # cranium
        mw.ellipsoid(0.19, 0.11, 0.17).move(up=head.y - 0.12, front=head.z + 0.08),  # jaw
        mw.ellipsoid(0.17, 0.05, 0.08).move(up=head.y + 0.07, front=head.z + 0.16),  # brow
        mw.capsule((0.0, head.y + 0.02, head.z + 0.2), (0.0, head.y - 0.06, head.z + 0.27), radius=0.05, end_radius=0.06),
    ]
    for s in ("Left", "Right"):
        x = 1.0 if s == "Left" else -1.0
        shapes += [
            limb(f"{s}Shoulder", 0.17, 0.15, 0.4),
            limb(f"{s}UpperArm", 0.15, 0.12),
            limb(f"{s}LowerArm", 0.13, 0.1),
            mw.ellipsoid(0.12, 0.08, 0.11).move(left=x * 1.6, up=1.79),       # hand
            limb(f"{s}UpperLeg", 0.19, 0.14, 0.05),
            limb(f"{s}LowerLeg", 0.14, 0.1),
            mw.ellipsoid(0.12, 0.07, 0.19).move(left=x * 0.22, up=0.087, front=0.09),  # foot
            mw.capsule((x * 0.17, head.y + 0.02, head.z - 0.02), (x * 0.3, head.y + 0.1, head.z - 0.08), radius=0.045, end_radius=0.012),  # ear
        ]
    body = mw.blob(*shapes, blend=0.06, detail=0.025, budget=9000, color=pal.skin, name="body")
    body = rig.bind(body)

    # 3. A belt and stiff leather flaps, rigid on the hips (so they never stretch between the
    # thighs as a bound cloth would).
    belt = mw.blob(mw.capsule((0.0, 1.2, 0.0), (0.0, 1.26, 0.0), radius=0.37),
                   detail=0.02, budget=900, color=pal.belt, name="belt").on(rig.bone("Hips"))
    flaps = mw.blob(
        mw.rounded_box(0.36, 0.3, 0.05, radius=0.02).move(up=1.06, front=0.34),
        mw.rounded_box(0.4, 0.3, 0.05, radius=0.02).move(up=1.06, back=0.27),
        detail=0.02, budget=600, color=pal.cloth, name="flaps",
    ).on(rig.bone("Hips"))

    # 4. The club in the right hand and yellow eyes, each rigid on its bone.
    # The club leaves the fist toward the body and forward, so it points ahead and up when the
    # arm hangs, and the stones stud its thick end.
    grip, d, side = (-1.6, 1.79, 0.0), (0.68, 0.0, 0.73), (-0.73, 0.0, 0.68)

    def along(t: float, u: float = 0.0, v: float = 0.0) -> tuple[float, float, float]:
        return (grip[0] + d[0] * t + side[0] * u, grip[1] + v, grip[2] + d[2] * t + side[2] * u)

    def stone(p: tuple[float, float, float]) -> mw.BlobShape:
        return mw.sphere(0.035).move(left=p[0], up=p[1], front=p[2])

    club = mw.blob(
        mw.capsule(along(-0.15), along(0.85), radius=0.045, end_radius=0.11),
        *[stone(along(0.45 + 0.1 * i, 0.08 * du, 0.08 * dv)) for i, (du, dv) in enumerate(((1, 0), (0, 1), (-1, 0), (0, -1)))],
        blend=0.02, detail=0.012, budget=1400, color=pal.wood, name="club",
    ).on(rig.bone("RightHand"))
    eyes = [mw.blob(mw.sphere(0.03), detail=0.008, budget=80, color=pal.eye, name=f"eye_{t}")
            .place("center", at=(0.08 * x, head.y + 0.03, head.z + 0.18)).on(rig.bone("Head"))
            for x, t in ((1.0, "l"), (-1.0, "r"))]

    # 5. All ten clips, heavy and unhurried.
    clips = rig.clips(CLIPS, weight=0.9, energy=0.35, speed=0.85)
    return mw.asset("rig_troll", rig, body, belt, flaps, club, eyes, clips=clips, budget=20000, palette=pal, style="painted")
```

---

# Checklist

The checks that most often fire for this pack, each with its fix. Every build reply names the chapter for any other code (`read: guide(topic="...")`); every code is in `guide(topic="checks")`.

- `skin_unweighted`: Move the rig's landmarks so every part of the body is near a bone, then `rig.bind` again. (`rigs`)
- `skin_stretches`: Move the joint to where the body bends, or add a bone there. (`rigs`)
- `limb_through_body`: Widen the stance or turn the arms out so limbs clear the body during the clip. (`rigs`)
- `foot_slides`: Fit the feet on the ground in the rest pose; match the clip's stride to the body. (`rigs`)
- `clip_below_ground`: Raise the pose or shorten the stride so no bone goes below y = 0 during the clip. (`creatures/bones`)
- `clip_foot_slide`: Plant the feet: match the stride to the body's speed, or use `mw.walk`. (`creatures/bones`)
- `clip_loop`: Make a looping clip's last key match its first, or set `loop=False`. (`creatures/bones`)
- `floating_when_moved`: Hinge or bone the piece with what it moves with; for a loose chain, `loose=True` or `mw.allow(..., reason=...)`. (`joints/pitfalls`)
- `not_grounded`: Rest the lowest part on y = 0: `.place("bottom", at=mw.ORIGIN)` or `.seat(...)`. (`shapes/seating`)

Then look at the sheet: sizes against the grid in `front` and `left`, every part where it belongs in `parts`, and the whole against the request. Stop when the report is clean and the sheet matches the request.
