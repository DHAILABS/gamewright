<!--
meshwright guide source: chapter "export", served by guide(topic="export").
title: Game-engine export: the neutral style, collision, LOD, morph targets, lightmap UV2 and instancing
guard: 691
names: Collider collider .morph .collide

Maintainers: new text on the neutral style, masks, collision, LOD, morph targets, lightmap UVs and instancing belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Game-Engine Export: the Neutral Style, Collision, LOD, Morphs, Lightmap UVs, and Instancing

<!-- section: neutral -->
## Neutral Style — Geometry and Plain Material Slots

**Use this when** your game paints its own look in its shaders and wants clean meshes with plain named material slots instead of baked textures; use `flat`, `realistic`, `painted`, or `toon` when the asset itself must carry its surface look.

```python
mat_iron = mw.material("cast_iron", coating="blacking", coating_tint=pal.iron, name="iron", wear=0.4)
return mw.asset("village_well", ..., detail="medium", style="neutral", masks=["wear", "cover"])
```

- **What `style="neutral"` exports:** script shading (flat or `.smooth(crease=...)`) and metre `TEXCOORD_0`; one shared glTF material per material or palette name with exact `baseColorFactor` from your sRGB tint (`#6e6960` in -> `#6e6960` out), plain `roughnessFactor` and `metallicFactor` from the base or coating, zero images/textures, and no `KHR_materials_unlit`. Each material carries `extras.meshwright` (`name`, `base`, `coating`, `tint`). Joints, sockets, skins, clips, far forms, and LOD export as usual.
- **No accidental surface clutter:** `texture()`, `grime()`, `streaks()`, chip tinting, `gradient()`, wear, deposits, `stain()`, and soft/`lichen`/`moss` `cover()` export nothing visual unless requested; `cover(shell=...)` still builds its geometry shell. Pass `name=` on `mw.material(...)` to name a slot explicitly.
- **"Make it older" in `neutral`:** wear and grime show nothing here. Age shows in the `painted` and `realistic` styles and a look's `age` dial; in `neutral`, age it as geometry (`chip`, `push` dents).
- **Images and decals:** `mw.image(...)` exports no picture—its material keeps the image's average colour and records `"image"` in `extras.meshwright`; `part.decal(...)` records `(image, projection, position, size)` in the part's `extras` with nothing visual; image/decal checks are skipped.
- **Optional vertex masks:** pass `masks=["wear", "cover", "grime", "gradient", "stain"]` (up to 4, in order; `"cover"` carries lichen and moss) on `mw.asset(...)` to pack masks into `COLOR_0` (`RGBA`) and record the channel map in asset and root-node `extras.meshwright.masks`.
- **Sheets and checks:** neutral sheets drop `maps` and `atlas`, add a `materials` swatch tile (also `--render materials`), and run all geometry/structure checks while skipping `painted_*` and texture checks. Override any script with `--style neutral` or `--style painted` (see `examples/village_well.py`). `--style neutral` on a script with `look=` sets the look aside (`report["look_set_aside"]`).

<!-- section: game -->
## Game-Engine Export — Collision, LOD, Morph Targets, Lightmap UV2, and Instancing

**Use this when** the asset goes into Godot 4 or another engine and needs collision, LODs, blend shapes, lightmap UVs or instancing. See `examples/market_stall.py` (library entry `market_stall`).

```python
awning = awning_calm.morph("wind", awning_gust).collide("convex")
flap = mw.box(1.0, 0.08, 0.6, color="#b04030").morph("open", lambda p: p.bend(35, along="front", toward="up"))
sack = sack.morph("squash", scale=(1.1, 0.8, 1.1))
breeze = mw.clip("breeze", 2.0, morphs={"wind": [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]})
col = mw.collider(mw.box(1.2, 0.8, 0.6, color="#888"), name="counter_col")
return mw.asset(
    "market_stall", ..., col,
    style="neutral", clips=[breeze],
    collision="auto", max_colliders=16,
    lod=[1.0, 0.5, 0.25, 0.1], lightmap_uv=True,
)
```

- **Collision:** `collision="auto"` (solid props, architecture) picks a box, capsule or convex hull per part, merges touching shapes up to `max_colliders` (16) and skips `.detail("fine")` parts (`toon`) and thin trim inside a larger part's box (hoops, bands); a box over 4 m² never wraps open space under a roof. Override with `.collide("box" | "capsule" | "convex" | "mesh" | "none")` or pass a hand-made `mw.collider(part or group, name=...)` (an `mw.Collider`, placed like a part) to `mw.asset`. Godot 4 imports `StaticBody3D` + `CollisionShape3D` (`OMI_physics_body`, `OMI_physics_shape`). `--render collision`; checks `collision_missing`, `collision_loose`.
- **LOD:** `lod=[1.0, 0.5, 0.25, 0.1]` (optional `lod_distances=[...]`) writes one glb per level, keeping UVs and materials: level 0 is `<name>.glb`, the middle levels `<name>_lod1.glb`, `_lod2.glb`, ..., and the last level `<name>_far.glb` (so `lod=[1.0, 0.5, 0.2]` gives `_lod1` and `_far`); `report["lod"]` lists each level's `file`, `--render lod`.
- **Morph targets:** `part.morph(name, fn_or_part)` or `part.morph(name, scale=...)` (`at=(x, y, z), radius=r` swells one region), animated by `mw.clip(name, seconds, morphs={...})`; Godot blend shapes, `--render morphs`. Skinned morphs export on the skeleton's mesh. Sparse accessors are the default; pass `dense_morphs=True` on `mw.asset(...)` for dense keys.
- **Lightmap UVs:** `lightmap_uv=True` exports non-overlapping `TEXCOORD_1` (4 px margin), checked by `lightmap_uv_overlap`.
- **Instancing** is on (`instancing=True`): repeated parts (`repeat`, `around`, `along`, the same library part) share one mesh; `report["instancing"]` gives `meshes_saved`. Each glb stores each distinct corner once, with an index buffer.
- **Small glbs for the web:** `build(..., pack="web")` quantises each glb (`KHR_mesh_quantization`,
  JPEG normal maps); `report["pack"]` gives the bytes before and after, and `report["bytes"]` the
  largest meshes and textures.
