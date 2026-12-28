# meshwright style: realistic

Realistic PBR materials. Read this beside the purpose's reference. In it: realistic/layers, realistic/styles, realistic/real; looks (opening); the style's checks.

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

*This pack takes the sections `layers`, `styles`, `real` of this chapter; the rest (`bases`, `baked`, `views`, `textures`): `guide(topic="realistic/<section>")` or `guide(topic="realistic")`.*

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

## Styles and Quality

Choose a style on the asset or override it per build:

```python
mw.asset("toolbox", ..., style="realistic", texture_size=1024)
```

- `style="flat"` (default) keeps flat-shaded colours; `style="realistic"` bakes one PBR texture set and renders it under a studio light.
- Override per build with `--style` (`flat`, `toon`, `painted`, `realistic`, `neutral`) and `--quality draft|standard|final`, or MCP `build(..., style=..., quality=...)`. `texture_size=N` sets `--quality final` size (standard half, draft a quarter; 2048 max).

## Making Something Look Real

- **Build at true physical sizes.** Grain, brick courses, micro-normals and 3 mm rounded edges are in real metres: a 2 m crate scaled to 20 cm looks like a toy.
- **Give each material its own part** (iron straps and wooden slats, brass latch and painted steel): real contact shadows, clean seams, crisp contrast (`examples/toolbox.py`, `examples/park_bench.py`).
- **Use a little wear and grime** (`wear=0.25–0.50`, `grime=0.15–0.50`): real surfaces are rarely spotless.
- **Never use pure black or pure white.** Keep dark surfaces above `#282828` (metals lighter: `cast_iron` starts near `#5c6066`) and light paints below `#dcdad4`.

---

# Looks: House Looks, the Catalogue, and Dials

**Use this when** a request names a look ("storybook", "gritty", "cute toon"), a critique names a
look property ("too saturated", "lines too thick"), or you want a look between or beyond the styles.
**If you were given a house look, use it and choose no look yourself:** `look="house"` or
`look=mw.look.load("looks/house.json")`.

Otherwise call `looks("warm storybook")`, read the labels and pictures, and pick the nearest:
`mw.asset(..., look="storybook")`. Built in: `flat`, `toon`, `painted`, `realistic`, `storybook`, `gritty`,
`clean_toy`, `ink_wash`, `poster`, `pastel_toon`, `weathered_realistic`, `moody_painted`.
In a script `look=` wins over `style=`; a build's `style=` or `look=` wins over both.

**Make it look older:** in `realistic` and `painted`, material `wear=`, `grime=` and coatings
(`realistic`); in `flat` and `toon`, which show no material wear, a look's `age` dial
(`look=mw.look("toon", age=0.8)`); in `neutral`, geometry (`chip`, dents; `export`).

Turn a look only if needed, with a broad dial (0..1; `mw.look(...)` returns a `Look`, `mw.look.mix("toon", "painted", 0.4)`
goes 40% of the way): `realism` (cel bands and ink at 0, full surface detail at 1), `age` (new to
ancient: wear, grime, dust, moss, fading), `stylise` (warm light, edge highlights, brushwork). Leaving
dials alone is always right. A fine dial (`guide(topic="looks/fine")`) set after a broad one overrides that dial alone.

*This pack takes only this chapter's opening; the rest (`lab`, `sliders`, `fine`, `shape`, `house`): `guide(topic="looks/<section>")` or `guide(topic="looks")`.*

---

# Style Checks

- `uv_stretch`: Split that part into simpler parts, or bend, twist or displace it less. (`realistic/views`)
- `metal_tint`: Tint metals lightly; for blackened iron use a `blacking` coating. (`realistic/views`)
- `texel_density`: Raise `texture_size=`, lower the part's `texels(weight=)`, or split the set. (`realistic/views`)
- `texture_budget`: Lower `quality=`, or raise the asset's `textures=` to the size wanted. (`realistic/views`)
