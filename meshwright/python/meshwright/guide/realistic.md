<!--
meshwright guide source: chapter "realistic", served by guide(topic="realistic").
title: Materials, textures and the realistic style: plastic, chrome, velvet and every base, a parametric base, layers with masks (a painted stripe, worn edges), coatings, wear, deposits, PBR baking, procedural textures and UVs
guard: 1804
names: Material Deposit near material materials textures .material .texture .grime .streaks Base Layer Mask base layer layers mask

Maintainers: new text on materials, coatings, deposits, styles and quality, PBR baking, procedural textures, UVs and weathering bakes belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Realistic PBR — Materials, Styles, and Baked Texture Sets

**Use this when** an asset should look real (a stove, a toolbox, a bench, an anvil), or whenever
surfaces should be described by what they are made of (oak, granite, cast iron, brass, leather)
with coatings, wear, grime, rust or soot; `mw.material(...)` works in every style, but its age shows in
`painted` and `realistic`, not `neutral` (nor in `flat` or `toon`: age those with a look's `age` dial,
`looks`; `neutral` with geometry, `chip` and dents). The procedural
`texture()`, `grime()` and `streaks()` calls and automatic UVs are at the end. Glass, liquids and
cut-outs are in `glass`. Examples: `examples/toolbox.py`, `examples/park_bench.py`,
`examples/brick_oven.py` (library entry `anvil_stump`).

<!-- section: layers -->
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

<!-- section: bases -->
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
- `examples/materials_zoo.py` shows every base; `examples/toy_robot.py` layers worn paint and a stripe. <!-- local-only -->
- Library entries `materials_zoo` and `toy_robot` (`get_entry`) hold the same scripts; a zoo of separate things on the ground passes `apart=True` (`shapes`).

<!-- section: styles -->
## Styles and Quality

Choose a style on the asset or override it per build:

```python
mw.asset("toolbox", ..., style="realistic", texture_size=1024)
```

- `style="flat"` (default) keeps flat-shaded colours; `style="realistic"` bakes one PBR texture set and renders it under a studio light.
- Override per build with `--style` (`flat`, `toon`, `painted`, `realistic`, `neutral`) and `--quality draft|standard|final`, or MCP `build(..., style=..., quality=...)`. `texture_size=N` sets `--quality final` size (standard half, draft a quarter; 2048 max).

<!-- section: baked -->
## What Is Baked and Why

In `realistic` style, every asset exports **one PBR texture set** on a unique atlas UV (`TEXCOORD_0`) with MikkTSpace `TANGENT` attributes so normal maps shade identically in meshwright, Godot, and Blender (including mirrored copies):

1. **Base colour** (sRGB JPEG) — base recipe, coating, wear, and grime composed per texel.
2. **ORM** (linear JPEG, shared by `occlusionTexture` and `metallicRoughnessTexture`) — R = baked ambient occlusion, G = roughness, B = metalness.
3. **Normal map** (lossless PNG) — base micro-normals plus baked **3 mm rounded-edge normals** along convex edges so low-poly boxes catch clean specular rim highlights.

- **Shared charts for copies:** `repeat`, `around`, or `mirrored` parts share one chart by default; pass `unique_uv=True` when copies need unique wear.
- **Tiled materials for large models:** pass `materials="tiled", texel_density=512` on `mw.asset(...)` (or `house_style.json`). Each material exports repeating colour, ORM and normal tiles (`WRAP_REPEAT`, max `2048` px) at world-scale UVs (unforeshortened roofs; seeded offsets on `mw.boards`, `mw.roof` courses, `mw.blocks`), plus a low-res `TEXCOORD_1` overlay (`occlusionTexture`, `extras.meshwright.overlay`) for AO, wear and grime. Imported tiles (`mw.image(..., tile="auto")`) repeat directly with seam repair.
- **Seamless kit pieces:** `tile=` bakes masks with virtual flanks on both sides so pieces meet cleanly at `x = ±tile/2` in both atlas and tiled modes.
- **Godot preview:** load `tools/godot/meshwright_studio.tres` as your `Environment`.

<!-- section: views -->
## PBR Views and Checks

- **`maps` tile:** added to `realistic` sheets (or run `--render maps`) showing base colour, occlusion (R), roughness (G), metalness (B), normal map, and atlas metrics side by side.
- **`pbr` split view:** `--render "pbr front left"` (or any of the five geometry angles) splits one view into four quarters—shaded, base colour, roughness, metalness—with the normal view and normal map below, for judging materials in isolation.
- **New checks:**
  - `uv_stretch` — warns when a chart stretches over `1.5×` on a fifth of the part or `4×` anywhere.
  - `texel_density` — warns when texture density falls below `texel_density=` (px/m) or collapses (`checks`); in tiled mode this measures the repeating tiles, not the overlay.
  - `tile_repeats` — warns in tiled mode when the same tile visibly lines up across a large unbroken face (`tile="auto"`, larger `size=`/`scale=`, or `mw.boards`/`mw.blocks`).
  - `texture_budget` — warns when `--quality` exceeds `textures=N` (`texture_size=` sets the `final` size).
  - `cutout_too_fine` — `cutout=` pattern too fine for the texels; raise `scale=`.
  - `metal_tint` — dark tints on metals auto-promote to a `blacking` film (`metal_tint_blacking`); warns only when a conflicting tint looks dielectric.

<!-- section: real -->
## Making Something Look Real

- **Build at true physical sizes.** Grain, brick courses, micro-normals and 3 mm rounded edges are in real metres: a 2 m crate scaled to 20 cm looks like a toy.
- **Give each material its own part** (iron straps and wooden slats, brass latch and painted steel): real contact shadows, clean seams, crisp contrast (`examples/toolbox.py`, `examples/park_bench.py`).
- **Use a little wear and grime** (`wear=0.25–0.50`, `grime=0.15–0.50`): real surfaces are rarely spotless.
- **Never use pure black or pure white.** Keep dark surfaces above `#282828` (metals lighter: `cast_iron` starts near `#5c6066`) and light paints below `#dcdad4`.

<!-- section: textures -->
## Textures, UVs, and weathering

- **Automatic UVs (`TEXCOORD_0`):** Every shape receives world-scale UVs automatically (1.0 UV unit =
  1.0 m; textured shapes map `2.0 * scale` m to one `[0, 1]` texture tile). Box-like shapes (`box`,
  bevels, `wall` including arched reveals, `extrude`, `roof`, `boards`, `blocks`) box-project from
  the asset frame so neighbouring faces and tiled copies meet seamlessly; round and curved shapes
  (`lathe` including `wall=` inner walls, `cylinder`, `band`, `rod`, `loft`, `tube`, `sweep`) unwrap
  around perimeter `u` and along axis/path `v` in metres. Displaced, bent, twisted, stamped,
  skinned, and joint-moved (`hinge`, `slider`, `spin`) shapes keep rest-position UVs so textures
  never swim. Smooth shading interpolates vertex normals while keeping UV seams split cleanly.
- `mw.textures() -> list[str]` lists all 8 curated procedural texture kinds with one-line descriptions:
  `stone` (mottled, fine pits), `rough_stone` (coarse blotches, cracks), `plaster` (soft blotches,
  fine speckle), `wood` (grain along the shape's longest axis, concentric rings at end faces), `metal`
  (fine brushed streaks, subtle dents), `cloth` (woven threads), `leather` (pebbled hide), and `dirt`
  (granular soil).
- `shape.texture(kind, *, scale=1.0, strength=1.0, accent=None, seed=None) -> Self`
  Modulates the shape's own colour while keeping its palette colour as the average. Textures bake at
  256 px/m (unchanged across `detail` levels) as compact embedded JPEGs (PNG only when alpha is
  needed) with repeat sampling and mipmaps; shades sharing `(kind, accent, strength, seed)` reuse
  one texture via `baseColorFactor`. On `tile=` assets, omitting `scale` auto-fits the repeat to
  divide `tile` at 256 px/m. `strength` scales contrast; `accent` blends seeded patches (lichen,
  rust, stains) checked by `off_palette`. Vertex colours (`gradient`) multiply on top; `chip()` and
  `texture()` work in either order.
- `shape.grime(color, *, below=1.0, fade=0.4, amount=0.6, seed=None) -> Self`
  Bakes noisy damp, moss, or dirt patches near the ground up to `below` m, fading over `fade` m.
  Requires a texture first (raises `ValueError` if untextured); `off_palette` checks `color`.
- `shape.streaks(color, *, amount=0.3, seed=None) -> Self`
  Bakes faint vertical weathering streaks running down from horizontal ledges and course joints.
  Requires a texture first; `off_palette` checks `color`.
