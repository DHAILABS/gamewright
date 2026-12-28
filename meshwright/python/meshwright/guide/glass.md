<!--
meshwright guide source: chapter "glass", served by guide(topic="glass").
title: Glass, liquids, lacquer and cut-outs
guard: 691
names: Cutout cutout_from .fill

Maintainers: new text on transparent and optical materials, lacquer, cut-out patterns and their export and checks belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Glass, Liquids, Lacquer, and Cut-Outs

**Use this when** an asset includes windows, display panes, bottles or jars holding liquids, polished lacquered wood or ceramic, or perforated metal grilles, vents, and fretwork—prefer `cutout=` over modelling dozens of tiny holes in geometry, and always put a visible interior or liquid behind transparent shells.

These are materials (`mw.material(...)`, in `realistic`). Glass and liquids export transparent in
`realistic`, `toon` and `painted`; `flat` draws them see-through but exports them opaque.
Tints are hex values or `pal.<name>`, never a bare word. Examples: `examples/potion_bottles.py`, `examples/display_case.py`.

<!-- section: optical -->
## Optical Materials

Build transparent vessels from three optical bases:

```python
clear_glass = mw.material("glass")                             # clear by default; pass tint=... to colour
frosted = mw.material("frosted_glass", tint="#c8861e")         # diffused rough glass
elixir = mw.material("liquid", tint="#9b1b30", clarity=0.72)   # clarity 0 (opaque) to 1 (clear)
```

- **Optical bases (`glass`, `frosted_glass`, `liquid`):** `glass` is clear by default and takes an optional palette `tint` and `clarity`; `frosted_glass` blurs transmitted backgrounds with higher surface roughness; `liquid` tints and attenuates by depth according to `clarity`. Model walls at realistic thickness (`>= 2 mm`, e.g. `wall=0.004` on a lathe or `0.005` m panes).
- **Filling a vessel:** **use this when** a bottle, glass, cup, bucket or crate holds a liquid or loose material. `oil = flask.fill(level=0.66, material=mw.material("liquid", tint="#c8861e", clarity=0.85), meniscus=True)` returns a closed part that follows the inner wall 0.3 mm inside it, up to `level` (a fraction of the inside height) or `height=` (metres above the inner floor); `meniscus=True` curls the surface up the wall. The vessel needs a `wall=`; a round-bottomed flask works. A powder or sand is any opaque material (`fill(material=mw.material("soil"))`); a solid glass rod or tube is a plain `cylinder` or `rod` in `glass`. Liquids with `clarity` above about 0.6 show what is behind them, tinted by depth: clear oil reads amber, deeper where thicker.

<!-- section: lacquer -->
## Lacquer and Cut-Outs

```python
gloss_oak = mw.material("oak", tint="#5a2e1c", coating="lacquer", wear=0.05)
brass_grille = mw.material("brass", cutout="grille", scale=1.2)
custom_fret = mw.material("steel", cutout=mw.cutout_from(outline_points, tile=True))
```

- **`lacquer` coating:** adds a clear glossy dielectric top coat over any base (wood grain, metal, or ceramic still reads clearly underneath, and high `wear` scuffs the sheen). Lacquer fills the grain to a smooth mirror; `varnish` fills it partly.
- **Cut-outs (`cutout=`):** supports built-in patterns `"holes"`, `"slots"`, `"grille"`, `"lattice"`, or a custom 2D polygon via `mw.cutout_from(outline_points, invert=False, tile=False)` (an immutable `mw.Cutout`). Cut-outs bake into the base colour alpha channel (`alphaMode: MASK`, `doubleSided: true`) with opaque RGB dilated into transparent texels so edges never pick up dark or white fringes.

<!-- section: export -->
## glTF Export and Engine Behaviour

Assets that do not use glass, liquids, lacquer, or cut-outs export as before (single PBR material, JPEG albedo). A lamp's glowing core behind a glass shade glows through it (`.glow`, `toon`); give the core `.outline(None)` in toon. When any optical feature is present, materials are split by optical mode and export standard glTF 2.0 extensions:

- **`glass`, `frosted_glass`, `liquid`:** `alphaMode: BLEND` with `KHR_materials_transmission`, `KHR_materials_ior` and `KHR_materials_volume` (thickness from the geometry).
- **`lacquer`:** `KHR_materials_clearcoat`. **`cutout=`:** an RGBA PNG, `alphaMode: MASK`, `doubleSided: true`.

What each viewer displays:
- **meshwright's renderer:** perforated shadows, a second highlight for `lacquer`, and transparent parts drawn back to front with reflection, tinted transmission and refraction.
- **Blender and transmission-capable glTF viewers:** render `KHR_materials_transmission`, `KHR_materials_ior`, `KHR_materials_volume`, and `KHR_materials_clearcoat` natively. model-viewer shows a liquid behind glass paler: its transmission sees only opaque things.
- **Godot 4:** imports glass and cut-outs as they are. Godot draws `frosted_glass` half opaque: tint it toward what it holds. A liquid inside glass can flicker in front of it: `tools/godot/meshwright_transparency.gd` applies each node's `extras.meshwright.sorting_offset`.

<!-- section: checks -->
## Optical Checks and Parts View

- `glass_thin` — warns when a `glass` or `frosted_glass` part is thinner than 2 mm (risking z-fighting or vanishing).
- `transparent_inside` — warns when a prominent transparent part has no opaque interior behind it in any view where it is large (usually a missing liquid or object inside).
- `cutout_fringe` — warns when boundary texels on a masked material average far from its opaque colour.
- **`parts` tile:** labels transparent parts `[T]` with a diagonal hatch overlay and alpha-masked parts `[M]` with a perforated dot pattern. See `examples/potion_bottles.py` and `examples/display_case.py`.
