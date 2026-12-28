<!--
meshwright guide source: chapter "printing", served by guide(topic="printing").
title: Printing through a print service: 3MF, STL and OBJ, sizes and units, processes and print checks
guard: 1243
names: print PrintOptions fit hole Fit Hole

Maintainers: new text on printing (print files, sizes, units, processes, print checks, hollowing, bases, colours for printing) belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Printing Through a Print Service

**Use this when** the asset is to be printed by a print service (resin, nylon powder, filament,
metal or micro printing): a miniature, a terrain piece, a part at real size. The service orients,
supports and slices it; meshwright gives one closed solid per printed object.

<!-- section: files -->
## Files, Sizes and Units

```python
return mw.asset("warrior", body, rigs=[rig], clips=[strike],
                print=mw.print(height_mm=32, process="resin_fine", base="round25", clip="strike", time=0.4))
```

- `mw.print(...)` (a `PrintOptions`) on `mw.asset(print=...)` makes every build also write print files beside the glb:
  `<name>_mm.3mf` and `<name>_mm.stl` by default (`format="obj"` writes an OBJ and its MTL instead).
  Sizes in print settings are millimetres; the model stays in metres. Command line:
  `--print 3mf --height-mm 32 --process resin_fine --base round25 --clip strike --time 0.4 --hollow 1.2`
  (others as JSON, `--print-options '{"separate": true}'`); MCP: `build(..., print={"format": "3mf", "height_mm": 32})`. These win over the script's.
- Size: `height_mm=` (the model's height, base not counted), `scale="1:56"`, or real size (default).
  `unit="micron"` writes microns (STL has no unit: the file name says `_um`); keep real size for
  parts under a millimetre. The file is +Z up with the asset's front at -Y.
- Parts on joints print as separate objects laid beside the body (a lid beside its box). Open
  single-sided parts (cards, planes) are thickened to the minimum wall (`print_open_parts`), or
  left out with `thicken=False`. With `floating_parts` allowed, each separate piece is its own object.
- `separate=True` prints each top-level part or group given to `mw.asset` as its own object, no
  joints needed (an enclosure's base, body and lid): each is checked, and made exact, on its own,
  laid out with a gap, with one more STL each (`files["stl:<name>"]`). `objects` gives each one's
  `method` and `file`.
- `down="top"` turns every printed object so that face lies on the bed; `down={"lid": "top"}` turns
  one (`bottom` as modelled, `top`, `front`, `back`, `left`, `right`): a lid prints tabs up.
- `pose=mw.pose(...)`, or `clip=` and `time=`, pose skinned bodies; `morphs={"smile": 1.0}`.
- `base=`: `round25`, `round32`, `round40` or `square25` (3 mm tall, sloped), joined to the model.
- `hollow=1.2` (wall, mm) with `drain_holes=2` (2.5 mm, at the lowest points) saves material;
  `report["print"]["hollow"]["saved_cm3"]`.
- `colours=True` writes each part's colour into the 3MF and MTL; `colours=4` merges to four.
- Parts that are each closed and neither overlap nor touch print their own triangles, edges kept:
  `report["print"]["method"]` is `"exact"`, else `"grid"` with `grid_reason`. Overlapping parts
  take the grid, and so do holes (drilled ones too), fits and hollowing; `union` joins parts into one solid that prints exactly. `exact=False`
  forces the grid. `deviation_mm` gives the `max` and `p95` distance between print and model (about
  0 when exact); `print_coarse_grid` names the cell, and `resolution_mm=` with its time.
- **Use this when** a print needs a hole, a slot or a name. Cut, don't stack: a hole is
  `drill`, `mw.hole` or `cut`, not a dark disc laid on top; letters are `emboss` and `engrave`
  (`shapes/cuts`), with strokes and relief at least 1.5 × the minimum detail (`weight=0.16` at
  9 mm is a 1.4 mm stroke). A name engraved on a tag: `examples/print_name_tag.py`.

<!-- section: checks -->
## Processes and Print Checks

`process=`: `resin` (wall 0.8 mm, detail 0.3), `resin_fine` (0.4, 0.1), `nylon` (0.8, 0.5, no
supports), `fdm` (1.0, 0.4), `metal` (1.0, 0.5), `micro` (0.02, 0.005). `min_wall=`,
`min_detail=`, `min_gap=` and `min_hole=` (mm) replace them with the service's own sheet.

Warnings of class `"print"` (in `report["print"]["warnings"]`, the ones that are not advice also
in `report["warnings"]`), each with `parts` and `point_mm`, marked on `--render print`:

- Each located warning also gives `point_m` (the asset's own coordinates, metres, as the script
  wrote them), its `part`, and `source`: `"model"` (the model has it: fix the script) or
  `"print_step"` (only the grid made it: a finer `resolution_mm=`, or the exact path).
- `print_seam` (advice): overlapping parts meet in a seam, which is not a detail; `union` smooths it.
- `print_thin_wall`: walls under the minimum wall. `print_small_detail`: features, gaps or relief
  under the minimum detail, which vanish or close. Quote `min_mm` (with `min_point_mm`, `min_part`):
  the true thinnest patch, per part and for the whole print. Per part in `report["print"]["parts"]`:
  `thinnest_mm` (under which the thinnest 2% of its area lies), `relief_mm`, and the areas thinner
  than the wall or the detail (`below_min_wall_mm2`, `below_min_detail_mm2`).
- `print_floating`: pieces not joined to the main solid. Join them, or allow `floating_parts`.
- Advice: `print_trapped_volume` (a closed hollow), `print_overhang` (area facing down steeper
  than 45 degrees, processes with supports), `print_bump` (a part named like a recess that adds
  material), `print_coarse_grid`.
- `print_not_solid` should never fire; report it.

`report["print"]` holds what a service prices by: `size` (in the unit), `volume_cm3`,
`bounding_box_volume_cm3`, `area_mm2`, `mass_g`, `triangles`, `objects` and `colours`.
Axis order: print sizes are [x, y, z] with +Z up; `dims_mm` names them `width`, `depth` and `height`.
`--render print` draws the solid in grey on a millimetre grid (microns under 2 mm) from four
sides, thin walls orange, small detail red.

<!-- section: shop -->
## Print Shops, Fits, Holes and Relief

```python
lid = mw.group("lid", lid_top, skirt).hinge((0, H, -D / 2), about="right", max=100)
return mw.asset("box", body, lid, mw.fit("slip", lid, body), mw.hole(3.0, at=(0, 0, 0), axis="up", part=body),
                print=mw.print(height_mm=40, process="shop:pla", colour="white"))
```

- `process="shop:<offer>"` prints with a shop's offer: its material's limits judge the checks, and
  `report["print"]` gains `quote` (price, currency, material and support volume) and `order` (files
  with sha256, offer, colour, finish, checks). The shop is `shop=` (path, dict or `"example"`), else
  `print_shop.json` beside the script, else the example shop (`pla`, `petg`, `tpu`, `resin_standard`,
  `resin_tough`, `resin_flexible`, `pa12`; example prices). `colour=` and `finish=` come from the offer.
- `mw.fit(kind, a, b)` (a `Fit`), beside the parts: `"slip"`, `"press"`, `"snap"` cut a back from b by the
  material's clearance (or `clearance_mm=`); `"hinge_in_place"` prints both assembled with the gap
  open. Model the parts touching; the print makes the gap. `report["print"]["fits"]` gives the
  clearance built. Only `a` loses material; `b` keeps its size. `"snap"` makes no tab or catch:
  model the tab and its recess as parts. A fit takes the grid, also with `separate=True`.
- `mw.hole(diameter_mm, at=, axis=, part=, depth_mm=)` (a `Hole`) cuts a hole that prints at that diameter (the shop's
  compensation added); `report["print"]["holes"]`. The diameter is in millimetres of the print, `at=`
  in metres of the model (a point on the hole's axis). `axis=` is `"up"` (default), `"front"`, `"left"`,
  another named direction or a vector, pointing out of the face the hole opens on; through the part
  unless `depth_mm=`. The hole is in the print only: print pictures and print files show it, the
  normal picture and the glTF do not.
- **Drill or hole?** `part.drill` (metres) makes the hole in the model, so the game model and the print both
  have it (printed, it gets the same compensation, `"made_by": "drill"`, cut once); it scales with
  `height_mm=` or `scale=`, while `mw.hole` keeps its millimetres. Use `mw.hole` for a screw in a
  scaled print, an imported model, or a part that should stay solid in the game. An M3 screw passes
  through `mw.hole(3.4, ...)` (3.2 to 3.4 mm clearance) and bites into 2.5 mm.
- Text decals (`part.text`) are checked against the material (`report["print"]["text"]`,
  `print_text_small`); embossed and engraved letters fall under the detail checks. Strokes and
  relief need 1.5 × the minimum detail. Through a shop, text decals are raised by that much
  (`text_relief=` in mm, `0` keeps them colour), and a layered material's surface becomes relief
  where it is deep enough to print (`relief=False` turns it off).
- What stays colour only is listed in `report["print"]["lost_detail"]`. `--render "print preview"`
  shows the print in the offer's colour and finish with its layer lines.
