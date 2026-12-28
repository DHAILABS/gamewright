<!--
meshwright guide source: chapter "painted", served by guide(topic="painted").
title: The hand-painted style: painted textures, atlas view and stylised proportions
guard: 512
names: Painted painted

Maintainers: new text on the painted style, mw.painted() and painted checks belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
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
