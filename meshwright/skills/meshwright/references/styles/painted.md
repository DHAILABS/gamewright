# meshwright style: hand-painted

Hand-painted textures, chunky and stylised. Read this beside the purpose's reference. In it: painted; looks (opening); the style's checks.

---

# Hand-Painted Style — Painted Textures, Atlas View, and Stylised Proportions

## The Painted Profile and `mw.painted()`

**Use this when:** you want a stylised, hand-painted game look: `style="painted"` bakes materials and geometry with top-down light, cool crevice shadow, worn edge highlights and brushwork; tune it with `mw.painted()`. Material `wear=`, `grime=` and coatings show here as in `realistic`.

```python
mw.asset(
    "water_bucket",
    ...,
    style="painted",
    painted=mw.painted(
        light="up left front",  # baked light direction (direction words)
        warmth=0.5,             # 0..1 warm-light / cool-shadow hue shift
        edges=0.6,              # 0..1 bright convex-edge highlight strokes
        strokes=0.5,            # 0..1 directional brushwork variation
        lit=False,              # False -> KHR_materials_unlit; True -> matte lit
    ),
    materials="atlas",          # or "tiled" for large buildings at texel_density=512
    textures=1024,              # a budget that only warns (texture_budget)
)
```

- **Atlas vs tiled:** default `materials="atlas"` bakes one sheet (`texture_size=N` at `final`, half at `standard`). For large models (`>= 4 m`), pass `materials="tiled", texel_density=512`: each material gets a light-free repeating colour + normal tile (`WRAP_REPEAT`, capped at `2048` px), plus a low-res `TEXCOORD_1` overlay (`occlusionTexture` + `extras.meshwright.overlay`) for model light, crevices, edges, wear and grime (with `lit=True`, occlusion, wear and grime only). `house_style.json` can set `"look": {"lit": true}`, `"materials": "tiled"`, `"texel_density": 512`; a script's own setting wins.
- **Defaults:** `light="up left front"`, `warmth=0.5`, `edges=0.6`, `strokes=0.5`, `lit=False`. Override per build with `--style painted`.
- **What is painted:** each tint is the mid tone; up-facing surfaces go lighter and warmer, undersides darker and cooler; crevices paint dark, convex edges bright; brushwork follows grain or streak axes.
- **Values and greys, on purpose:** lit faces lift and glaze warm, so steps under 15% barely show and warm greys read khaki; darken parts 15%+ or use neutral hex (`#5a5a5a`) with `warmth=0`.
- **Export:** `lit=False` writes `KHR_materials_unlit`; `painted=mw.painted(lit=True)` writes matte lit materials for game-lit worlds and interiors.

## Painted Views and Checks

- **Sheets** add `maps` and `atlas` tiles; `--render atlas` draws the atlas with seams marked.
- **Painted checks:**
  - `painted_flat` — part colour varies too little (reads as a flat sticker).
  - `painted_value` — overall painted values sit in too narrow or dark a range.
  - `atlas_seam` — visible colour jump across a chart seam on one surface.
  - `tile_repeats` — a repeating tile visibly lines up across a large face (use `tile="auto"`, larger `size=`/`scale=`, or `mw.boards`/`mw.blocks`).
  - Shared checks (`uv_stretch`, `texel_density`, `texture_budget`) also run (`texel_density` measures tiles in tiled mode).

## Stylised Proportions

Geometry and painting work together (`examples/water_bucket.py`, `examples/potion_shelf.py`):

- **Chunky silhouettes:** thicken rims, straps, handles and boards; no razor-thin plates.
- **Painting carries fine detail:** 12–16 sides on vessels, bevels `0.003–0.006 m`, clean part boundaries, 1,500–4,500 triangles.
- **Contrasting materials:** warm wood, dark iron, brass, glazed clay, parchment.
- **Moss, lichen, dust, snow:** use `cover(...)` (`stone`), never modelled lumps.
- **Compare:** `--render atlas` for wasted space, `--style realistic` for material separation.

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

- `painted_flat`: Add value contrast: darker crevices, a lighter top, brushwork. (`painted`)
- `painted_value`: Spread the values: make darks darker and lights lighter. (`painted`)
- `atlas_seam`: Fewer, larger UV islands on that part, or a larger `texture_size=`. (`painted`)
