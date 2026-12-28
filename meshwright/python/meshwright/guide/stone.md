<!--
meshwright guide source: chapter "stone", served by guide(topic="stone").
title: Natural objects and stone: rocks, sculpting, fracture, baked detail, far forms, moss, lichen, snow, dust and soil stains
guard: 1089
names: rock .cover .stain .displace .facet .subdivide .split .reduce .bake_from .part .parts
  .replace .without

Maintainers: new text on mw.rock, natural objects, displace/facet/subdivide/split/reduce/bake_from,
automatic far forms, cover (moss, lichen, snow, dust) and stain belongs here. Never edit
docs/GUIDE.md: run `uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly
the words you add; add new public names to `names:`. See core.md's header.
-->
# Natural Objects and Stone

**Use this when** making boulders, slabs, outcrops, cobbles, pebbles, cairns, rock piles, ruins,
broken columns, ice, or anything weathered by moss, lichen, snow, dust or soil; and for far forms
seen at 60 m. Start with `mw.rock(...)` (step 1 below), not a displaced lathe. Examples:
`examples/boulder.py`, `examples/cairn.py`, `examples/broken_column.py`,
`examples/ice_floe.py`, `examples/snowy_roof.py` (library entries `boulder`, `cairn`).

<!-- section: natural -->
## Natural Objects

For **natural and organic objects** (boulders, slabs, outcrops, cairns, weathered stone, radial sails):
1. **Use `mw.rock(...)` for rocks—not a displaced lathe.** A lathe is rotationally symmetric, so displacing a lathe reads as an egg, drum, or stump. `mw.rock(width, height, depth=None, *, seed=None, kind="boulder"|"slab"|"outcrop"|"cobble"|"pebble", sink=0.0, budget=800, roundness=None, facets=None, crags=None, color=None, material=None, far_budget=None)` builds an asymmetric mass with cleavage facets, two-scale sculpted detail baked via `bake_from`, a non-undercut skirt sunk by `sink`, and an automatic far form (see `examples/boulder.py` and `examples/cairn.py`). For broken columns, ice slabs, or shapes `mw.rock` does not cover, use the **Natural Stone Workflow** below.
2. **Vary by seed and check a lineup** (`seeds=[0, 1, 2, 3]`, `checks`).
3. **Merge many small static parts.** Use `mw.merge(...)` on repeated blades or stones that do not move independently—one glTF node and one primitive per material keeps draw calls and `parts` clean. Merged rocks keep their unwrap, baked detail, covers and stains, each on its own triangles.
4. **Check the `far` tile.** An asset made only of `mw.rock` parts gets an automatic far form at the rock's `far_budget` (100 by default); a rock inside a larger asset adds none. For other assets, add `far="auto"` or `far(seed)` and verify `far_outline` (≥ 0.80) and `far_colour`.
5. **Lichen, moss, snow, dust and ground stains:** `cover` and `stain` (below), never modelled lumps.

<!-- section: cover -->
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

<!-- section: sculpt -->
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

<!-- section: workflow -->
## Natural Stone Workflow

For custom fractured stone (columns, arches, ice slabs):

1. **Start with a broad, squat mass:** block a multi-ring shape and add moderate cleavage planes with `.facet(6, depth=0.14)` (see `examples/ice_floe.py`).
2. **Sculpt relief at two scales:** refine and bend the silhouette with `.displace(0.08, scale=0.75, kind="smooth", detail=0.12)`, then carve surface crags with `.displace(0.022, scale=0.24, kind="ridged", detail=0.055)` (or `"layered"` / `"cellular"` for strata or cracks), and call `.smooth(55)`.
3. **Reduce, bake, and ground:** build `low = high.reduce(800).smooth(55).bake_from(high)`, apply `mw.material("granite", wear=0.25, grime=0.25)` (or `"sandstone"`), sink the base (`place("bottom", at=mw.Point(0, -0.14, 0))`, up to one-third of height), tag loose rubble `.detail("fine")`, and enable `far="auto"` (see `examples/broken_column.py`).

<!-- section: checks -->
## Stone Checks

- `sunk_too_deep`: warns when any part extends below `y = 0` by more than one-third of its height.
- `split_tiny`: warns when any `split()` fragment is under 2% of the original volume.
- `bake_miss`: warns when `bake_from(high)` ray casts miss `high`; names the part.
