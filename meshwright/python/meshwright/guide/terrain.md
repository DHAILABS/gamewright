<!--
meshwright guide source: chapter "terrain", served by guide(topic="terrain").
title: Terrain: ground tiles, erosion, carved paths, splat layers and cliffs
guard: 917
names: terrain splat carve cliff Splat Carve Cliff .height_at

Maintainers: new text on mw.terrain, splat layers, carving, cliffs and ground queries belongs
here. Never edit docs/GUIDE.md: run `uv run python -m meshwright._guides` after editing. Raise
`guard:` by exactly the words you add; add new public names to `names:`. See core.md's header.
-->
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

<!-- section: tiles -->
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

<!-- section: splat -->
## Splat Layers

- **`mw.splat(**layers, angle=35, noise=0.5)`:** each layer is a rule (`up`, `steep`, `path`,
  `stream`, `low`, `high`, `hollow`, `ridge`, `foot`, `base`) or `(rule, mw.material(...))`. Built-in
  names `grass`, `meadow`, `moss`, `dirt`, `mud`, `rock`, `scree`, `gravel`, `sand`, `snow` bring
  their own materials, never reported `off_palette`; recolour one with `grass=("up",
  mw.material("soil", tint=pal.moss))`. Boundaries are cut through the triangles, so every style shows them.
- **Scatter masks:** `mw.scatter(..., over=ground, mask=["not stream", "not path"])` keeps copies off
  a layer, named or by its rule; `mask="grass"` keeps them on it.

<!-- section: rules -->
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

<!-- section: cliffs -->
## Cliffs

- **`mw.cliff(path, height, depth=1.2, *, seed, strata=0.5, ledges=2, rocks=6, overhang=0.2,
  facing="front", taper=True, sink=0.3, budget=2500, fill=None, material=None)`** is a sculpted rock face along `path` (layered strata, flat-topped ledges,
  baked detail, an outward lean), tapering into the slope at its ends, with fallen rocks kept off
  paths. Its plan wanders from `path` with buttresses and gullies, seeded. The terrain pulls its ground to the cliff's foot in front and to its top behind, so they
  meet with no gap. A cliff is cut flush with the tile's walls; `taper=False` keeps its full
  height to its ends, and `fill=` (metres) stops the raised ground behind it short of the edge. Returns a `Cliff` for `cliffs=` (`Splat` and `Carve` likewise).
- **Game engines:** ground and cliffs collide as meshes under `collision="auto"`; add `lod=[...]`
  for detail levels.
