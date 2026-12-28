# meshwright style: toon

Cartoon: cel shading and outlines. Read this beside the purpose's reference. In it: toon; looks (opening); the style's checks.

---

# Toon Style, Outlines, Glow, and Detail Tags

**Use this when** the asset calls for a cartoon or inked look (`style="toon"`), glowing parts in any style (`.glow`), or hardware that toon should drop (`.detail("fine")`).

## Cel Shading and Outlines (`style="toon"`)

```python
toon_cfg = mw.toon(
    bands=3,                  # 2 or 3 cel shading bands
    shadow="#3a4a6a",         # cool shadow tint colour
    shadow_amount=0.35,       # 0..1 shadow tint blend
    rim=0.30,                 # 0..1 silhouette rim light strength
    outline=None,             # thickness in metres; None: 1.4% of the asset's radius (0 disables)
    outline_color="#1d1b22",  # dark ink outline colour
)
mw.asset("mailbox", ..., style="toon", toon=toon_cfg)
```

- **What `style="toon"` does:** flat material colours (material `wear`, `grime` and rust do not
  show; age it with `look=mw.look("toon", age=0.8)`, `looks`), smooth shading on curved parts (boxes
  stay crisp), 2 or 3 cel bands with a cool shadow and a rim light, and ink outlines, thinner on
  small parts. A line of the outline's colour runs where outlined parts meet.
- **Per part:** `shape.outline(width)` sets the outline in metres; `shape.outline(None)` leaves it
  off glowing cores, recessed slots and tiny hardware.
- **Budget:** joint lines past `outline_budget` (below) are left out
  (`report["toon"]["contact_lines_left_out"]`).

## Emissive Glow and Bloom

Make any surface emit light in **every** style:

```python
glow_mat = mw.material("glazed_ceramic", tint="#ffcf54", glow="#ffcf54", glow_strength=2.5)
bulb = mw.lathe(..., name="core").glow("#ffcf54", strength=2.5)  # strength defaults to 2.0
```

- Exports glTF `emissiveFactor` plus `KHR_materials_emissive_strength` (when `glow_strength > 1.0`) in every style.
- In `toon` and `realistic` renders, pixels exceeding white (`strength > 1.0`) bloom softly across nearby pixels using a deterministic halo.

## Detail Tags (`fine`, `mid`, `main`)

Tag small hardware so one script suits both detailed and cartoon styles:

```python
rivet = mw.cylinder(..., name="rivet_1").detail("fine")  # "fine" | "mid" | "main" (default)
```

- `style="toon"` automatically skips `"fine"` parts and lists each in `report["omitted_parts"]`.
- `style="flat"` and `style="realistic"` keep `"fine"` parts intact.

## Toon Checks and Godot 4 Import

- **`outline_gap`** — warns when an outlined part's silhouette leaks directly to the background (the outline too thin at render size); names the part and the least width to pass.
- **`outline_budget`** — outline triangles count against `mw.asset(..., outline_budget=)` (default `budget`), not `budget`; raise it for scatters and fur. `report["triangles"]` counts both (`triangles_note`).
- **Two-tone flame:** a pale glowing core about 60% of the flame's height inside a glowing outer flame builds clean.
- **`toon_banding`** — warns when a visible non-glowing part lands in only one cel band across every view and reads flat; names the part.
- **`glow_unlit`** — warns in any style when a glowing part is completely hidden inside other geometry (0 visible pixels); names the part.
- **Godot 4:** load `tools/godot/meshwright_toon.gd` (`MeshwrightToonExtension`) to map the cel materials and outlines (`extras.meshwright.toon`, contract `v1`; `tools/godot/README.md`).

## Making Something Look Cartoon

- **Exaggerate proportions:** thick rims, oversized knobs, stout silhouettes (`examples/mailbox.py`, `examples/toy_rocket.py`).
- **Round and bevel forms:** flat slabs land in one cel band; domes, lathes and bevels catch two or three.
- **Keep detail off the silhouette:** tag rivets and bolts `.detail("fine")`.
- **Moss, lichen, dust, and snow (use this when):** use `cover(...)` (`stone`), never modelled lumps.
- **Separate colours cleanly:** stripes, trims and windows as their own parts with bold value contrast.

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

- `outline_gap`: The outline is too thin to read on that part: `part.outline(<the width the warning names>)`, or a thicker part. (`toon`)
- `toon_banding`: The part reads as one flat band: bevel, curve or turn it so light falls across it. (`toon`)
- `outline_budget`: Thinner outlines on fine parts, `detail("fine")` on small ones, or a larger budget. (`looks/fine`)
- `glow_unlit`: The glowing part is hidden inside other geometry: move it where it is seen, or open what hides it. (`toon`)
