<!--
meshwright guide source: chapter "looks", served by guide(topic="looks").
title: Looks: house looks, the catalogue, the looks lab and dials
guard: 983
names: Look look looks look_lab HouseStyle house house_palette house_style_check palette_from_image

Maintainers: new text on looks (mw.look, its dials and broad dials, the catalogue of named looks,
look_lab, saved and account looks, --looks-dir) belongs here; text on one style's own options
stays in that style's chapter. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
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

<!-- section: lab -->
## Comparing, Measuring and Saving Looks

`look_lab(looks=["storybook", {"preset": "storybook", "age": 0.6}])` or
`look_lab(base={"preset": "toon"}, sweep={"realism": [0, 0.5, 1]})` returns a labelled sheet of a
still life in each look in seconds; copy a cell's dials into `mw.look(...)`. CLI: `meshwright looks QUERY`. <!-- local-only -->
`--render "dial: age"` shows five steps of one dial;
`--render looks` the four presets beside yours. `report["look"]` lists the dials;
`report["look_measured"]` gives saturation, value contrast, outline px, crevice darkness and gloss,
so "too saturated" maps to `saturation`.
Save one: `mw.look(...).save("looks/house.json", name="house", labels=[...])`. <!-- local-only -->
`--look NAME` (and the worker's, and `build(look=...)`) also finds a look the script names in its own `LOOKS` dict.
`--looks-dir DIR` (or `looks_dir=` on `build`, `looks` and `look_lab`) adds a folder of saved looks to the catalogue, marked `own`, so `look="house"` finds them. <!-- local-only -->

<!-- section: sliders -->
**Sliders:** to drive dials from sliders, build with `mw.look(..., pipeline="dials")`, or
`"pipeline": "dials"` in the look dict of `build(look=...)` and of the worker's `--look` JSON.
Every position, a preset's exact values included, then builds on one pipeline, so the picture
changes smoothly; `report["look"]["pipeline"]` says `"dials"`. Without it, a preset's exact values
(and `age` 0, `realism` 1) build as `style=` does, and the picture jumps there.
The export follows the dials: at `detail` 0 with no strokes, edges or ageing and `light` below
0.85, a plain material per colour as flat writes (from `bands` 2.5 toon's, with outline shells);
`light` from 0.85 exports unlit; anything else bakes an atlas.

<!-- section: fine -->
## Fine dials

Turn a fine dial only when a critique names that exact property. Ranges are 0..1 unless noted;
`saturation`, `contrast` and `value` are neutral at 0.5.

- **Surface:** `detail` (0 one flat colour per material), `gloss` (-1..1), `rounding` (0..0.02 m),
  `weathering`, `wetness` (rain), `snow`, `moss`, `dust`, `variation`.
- **Light:** `light` (light painted in; exported unlit from 0.85), `bands` (0..6 cel steps; glTF
  says 3 bands from 2.5), `band_softness`, `rim`, `shadow_amount` and `shadow` colour, `warmth`,
  `top_light`, `crevices`, `highlights`.
- **Colour:** `saturation`, `contrast`, `value`, `harmony` toward a `key` colour, `posterize`.
- **Line:** `outline` (ink shell above 0; 0.5 is toon's width), `inner_lines`, `line_color` (0 dark
  ink to 1 the darkened surface colour), `outline_color` (a colour), `line_hand`, `strokes`, `edges`.
- **Geometry:** `simplify` (curves thin; `detail("fine")` parts drop from 0.5).

Outline triangles count against `outline_budget` (`toon`); `report["outline_triangles"]` counts them alone.

<!-- section: shape -->
## Shape dials

Five dials change the model, not its paint; 0 (the default) leaves the script as written:

```python
look=mw.look("flat", softness=0.9, chunkiness=0.8, faceting=0.15)  # a toy
look=mw.look("painted", wobble=0.7, age=0.65)                       # an heirloom
```

- `wobble`: nothing straight; posts lean, edges bow, boards stack unevenly. Touching parts still
  touch, hinges and sockets move with their parts, nothing leaves the ground. Hand-made, wonky.
- `chunkiness`: thin parts (straps, rods, legs, rims) thicken; what rests on them moves out
  with them. Toy, sturdy.
- `softness`: real rounded bevels on hard edges. Toy, soft.
- `faceting`: fewer sides on round parts, flat shading. Low-poly.
- `detail_scale`: fewer, bigger repeated pieces (boards, rivets) over the same span.

They keep the budget and the checks: a part a dial would pull off what it touched stays as
made, listed in `report["shape"]["kept_parts"]`; `report["shape"]` says what each dial did.
Assets with a walk clip take no wobble. `mw.look.shape_dials()` lists them; `--render "dial:
wobble"` shows five steps. Broad dials leave them alone.

<!-- section: house -->
## House style

**When assets must match a game**, set its style once with the user, one sheet per step
(`house_style(step=...)`; CLI `meshwright house-style STEP`). Show each sheet and ask:

1. `looks`: the loot chest (or `subject=` a script) in six looks. "Which is closest to your game?"
2. `tune`, `base=` that look: strips of `realism`, `chunkiness`, `softness` (or `dials=`, two or
   three). "Which cell in each row is right?" Merge the picks and tune again; **stop after three
   rounds at most**.
3. `palette`: `image_data=` a game screenshot (k-means, up to 12 colours with shares), `colors=`,
   or `look=` the chest's own colours. "Are these the game's colours? What is each for?" Name each
   by role: wood, metal, stone, foliage, cloth, accent.
4. `save`: `name=`, `look=`, `palette=`, `words="chunky, warm, storybook"`.

`save` writes `house_style.json` beside the scripts; a build finds it there; `mw.HouseStyle.load(path)` reads it. <!-- local-only -->
A library entry of kind `house_style` also holds it: build with `house_style="NAME"` (CLI `--house-style`).

Then set no `look=` or `style=` and take colours by role: `color=mw.house("wood")`, or
`pal = mw.house_palette()` and `pal.wood_dark`. `report["house_style"]` gives each colour's ΔE to
the nearest palette colour, the dials a script overrides and the budget used. Warning
`house_style_drift` names colours more than ΔE 12 from every palette colour, or a script's own
look. A critic reads `house_style_check(build)`: the build beside the house style, with those
numbers. `mw.palette_from_image(picture)` returns a picture's colours.
