<!--
meshwright guide source: chapter "pictures", served by guide(topic="pictures").
title: Pictures: image textures and decals
guard: 589
names: Image ImageMissingError image .decal .text

Maintainers: new text on image textures, decals, importing pictures and their checks belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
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
On the command line: `uv run meshwright image import path/to/oak.png --name oak_planks --use tile --size 0.85 --source "..."` <!-- local-only -->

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
