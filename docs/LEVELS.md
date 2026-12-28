# Building and playing The Tide Vault

[Play on Android](ANDROID.md), [play offline in a browser](WEB.md) or [download the 18-second playthrough](media/tide-vault.mp4) (888 KB).

![An astrolabe suspended above a polished floor in the Tide Vault](media/tide-vault.jpg)

Run the following from the repository root.

```sh
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example tide
```

Walk with WASD and turn with the arrows. Hold left Shift to sprint. Collect all three astrolabes, then walk through the rising gate. R restarts and Escape quits. The game includes the imported model. It runs without Blender.

The [editable level](../tools/world-viewer/examples/tide/vault.json) contains the grid, wall openings, pillars, marker positions and replay waypoints. Change a colour or a tile, then rerun the command to rebuild the game. The [game code](../tools/world-viewer/examples/tide/main.rs) adds lighting, a polished floor, an animated gate and pickup effects. [Trim and inlays](../tools/world-viewer/examples/tide/scenery.rs) use the marker positions. The [movement code](../tools/world-viewer/examples/tide/play.rs) selects collision boxes spanning the player's height and calls `gw_scene::move_disk` for both keyboard play and the recorded route.

## Build a level

```sh
cargo run --locked -- level tools/world-viewer/examples/tide/vault.json vault.glb
cargo run --locked -- level vault.glb
cargo run --locked -- inspect vault.glb
```

The first command compiles the level into a new GLB. Omit the output to check the layout without writing a file. Both `level` commands print the occupied cell count, triangle count, collision boxes and markers as JSON. The normal `inspect` command lists the mesh and bounds. Use `gw bundle` or an asset package to carry the GLB through the [existing pipeline](ENGINE-CHECKS.md).

Here is a complete example with two adjacent openings. Save it as `arches.json` and run `cargo run --locked -- level arches.json arches.glb`.

```json
{
  "version": 1,
  "unit": 0.5,
  "palette": {"stone": [0.3, 0.4, 0.5]},
  "parts": {
    "door": [
      {"op":"add", "min":[-4,0,0], "max":[4,7,1], "paint":"stone"},
      {"op":"cut", "min":[-2,0,0], "max":[2,5,1]},
      {"op":"mark", "at":[0,0,1], "kind":"threshold"}
    ]
  },
  "steps": [
    {"op":"grid", "at":[0,0,0], "pitch":[8,8], "rows":["DD"],
     "legend":{"D":{"part":"door"}}}
  ]
}
```

### Placement rules

- Use integer XYZ corners, Y up. `unit` gives metres per cell. A box includes `min` and stops before `max`. The example's openings are 2 metres wide and 2.5 metres tall.
- The builder applies steps in order. `add` fills a box with a named linear RGB colour, replacing earlier paint in overlaps. `cut` removes the contents. `keep` intersects **all accumulated solids** with the box. Cuts and intersections in a nested part also affect earlier geometry. Markers are independent of solid operations.
- `{"op":"add_outline","outline":[[x,z],...],"y":[lo,hi],"paint":"stone"}` fills a closed outline between two heights, and `{"op":"cut_outline","outline":[[x,z],...],"y":[lo,hi]}` empties one. Points are X and Z in cells, fractions allowed, and the closing point is implied (the last joins the first). An outline takes 3 to 4096 points and must enclose area without crossing or touching itself. `y` is two whole cells, inclusive lower and exclusive upper, as a box's. Outlines mix with boxes in written order; a later box fills or empties whole cells. Parts move and turn outlines with their `at` and `turn`. Walls follow each edge flat and smooth their normals where edges meet at under 35 degrees, and wall textures run along the wall's length. Collision uses whole cells, plus quarter cells where an outline crosses a cell. An `add_outline` painted with a `ceiling…` entry hides with the ceilings.
- `{"op":"add_sections","outline":[[x,z],...],"sections":[{"y":0,"inset":0},...],"paint":"stone"}` fills a shape whose walls lean and bulge through 2 to 64 horizontal sections, and `{"op":"cut_sections",...}` empties one. Heights `y` are strictly ascending in cells; middle sections may be fractional, while the lowest and highest must be whole cells. Each section gives either its own `outline` (3 to 1024 points, closed and simple) or `inset` (positive shrinks, negative grows) and/or `shift` (`[dx, dz]` in cells) applied to the optional top-level `outline`. When every section has the same number of points, points pair by index as written (all sections must run the same way round); otherwise every section is resampled by arc length to the largest count (at most 512) from its centroid's +X crossing. Each point follows a cubic Hermite curve in height; solid and collision are built layer by layer at each layer's middle, and walls draw as one smooth skin with flat floor and roof caps meeting its bottom and top rings edge to edge. Surfaces tile round the skin as they do along its bottom and up it by distance on the skin, so where a wall draws in its pattern narrows with it. Keep sections identical and upright within 1 m of a doorway so a box cut meets the skin cleanly, and give a barrel vault's top section a thin strip that still encloses some area rather than a line. An `add_sections` painted with a `ceiling…` entry hides with the ceilings.
- `{"op":"cut_profile","at":[10,0,21],"yaw":0,"through":[-1,1],"profile":[[-2,0],[2,0],[2,4],[1.85,4.77],[1.41,5.41],[0.77,5.85],[0,6],[-0.77,5.85],[-1.41,5.41],[-1.85,4.77],[-2,4]],"paint":"stone"}` cuts an exact passage of any shape through walls. `at` is the opening's floor centre in cells (fractions allowed), `yaw` turns it about +Y in degrees like a `mark` (at 0 the passage runs along +Z with `s` along +X), `through` gives the passage span `[d0, d1]` in cells (`d0 < d1`, up to 64 cells long), `profile` is a closed simple polygon of 3 to 512 `[s, h]` points in cells with non-zero area (either winding), and `paint` names the lining's palette entry. Inside a part it moves and turns with the part's `at` and `turn`. Wherever it is written, every `cut_profile` runs on the finished level after all other steps, in plan order among themselves. It clips overlapping wall triangles cleanly against the prism (keeping floors and walls that lie on its faces), lines the cut passage where it ran through solid with inward-facing quads smoothed across corners under 30 degrees (meeting slanted and curved walls cleanly, with courses running along the passage), and splits overlapping collision boxes into quarter cells so the player walks through.
- `{"op":"add_ground","outline":[[x,z],...],"y":[lo,hi],"paint":"stone","rise":{"step":4,"at":[x0,z0],"heights":[[0,0.3,...],...]}}` fills a closed outline from whole-cell base `y[0]` up to an uneven floor at `y[1] + rise(x, z)`. The outline follows the same rules as `add_outline`. `rise` is a grid of 1 to 256 rows and columns of heights in cells (fractions allowed), spaced every `step` cells (at least 1) from `at` in the part's own frame, with rows along +Z and values along +X. Between samples it interpolates smoothly with uniform bicubic Catmull-Rom, clamping to the edge values outside the grid, and turns and moves with its part. Every cell column whose centre lies inside the outline must end at least half a cell above `y[0]` and at most 2 cells above `y[1]`, and no two side-sharing columns may differ by more than 0.3 m so the player can walk over the slopes. Whole cells fill up to the layer below each column's rounded top (to 2 cm), with a smooth continuous top surface and per-column remainder colliders above; later steps stand on or cut through it as usual, dropping any remainder that is covered or cut away. For caves, start the cave's `cut_sections` one cell lower than the ground's base so the wall runs down into the ground.
- Use `{"op":"place","part":"door","at":[5,0,0],"turn":1}` to stamp a part. Turns range from 0 to 3 in positive quarter turns around the local Y axis. One turn sends +X toward −Z. The pivot is the local origin. Nested transforms compose.
- Grid columns advance along local +X and rows along +Z. `pitch` gives their spacing in cells. Rows must have equal length. A dot leaves a cell empty. Each legend entry can include a `turn`.
- A `mark` records its `kind`, world position in metres and accumulated turn. Its `at` takes fractions of a cell (unlike `place`, which stays in whole cells), and a `mark` may add `yaw`, in degrees about +Y in the sense of `turn`, applied after the quarter turns. The marker keeps `yaw` in 0 to 360. A `mark` may also set `"snap": "floor" | "wall" | "ceiling"` (default `"floor"`) so editors keep a dragged prop on its surface; a model's front is its local +Z, so a wall thing faces out of its wall at yaw 0 when the wall's face looks toward +Z. A game interprets markers as it chooses. The vault uses the order of wheel and waypoint markers to plan its automated walk.
- A mark of kind `model:ID` places a model. List each in the plan's top-level `models`: `"models": {"wheel": {"path": "../models/wheel/wheel.glb"}}`.
  Use a `.glb` or a `.gltf` with external buffers and images beside it. Model paths are relative to the plan file. Buffer and image paths are relative to the `.gltf` file. The model is in metres, Y up, with its origin on the floor under its middle. A model is solid unless it says `"solid": false`: its turned bounding box then blocks walking. A `model:` mark whose id is not listed fails the build, naming its part. `gw level` also fails when a listed file is missing. The [level viewer](#see-a-level-in-3d) and Design Mode's place view draw the models. A rigid model may set `"surface": "PALETTE NAME"` (a key of `surfaces`) to lay that surface's albedo, tint, normal, ORM, height, `size` and `vary` across its non-glowing materials by world position at `size` metres per repeat (glowing materials keep their own look), sharing the GPU textures with the walls; among the surface's `layers`, only `up` masks (with their `noise`, `tint`, `damp` and coat picture) apply on a model, while `foot` and `top` are skipped because they measure from the block-out floor and roof. A surface with `water` makes the model's upward faces that water, with `flow` along the zone's X and Z however the mark is turned, and its other faces the surface's picture; give such a model `"solid": false`, and give the water a `depth`, since no floor is measured under a model. Water cannot lie on a skinned model or on one that moves. Instead of `surface` (never both), a model may set `"relief": "PALETTE NAME"` with optional `"relief_strength"` (0 to 1, default 1) to keep its own atlas base colour and lay only the surface's normal, roughness, occlusion and height (parallax) by world position, mixed by the strength. A skinned model, such as a creature, plays the clip its entry names, looped: `"dwarrow": {"path": "dwarrow.glb", "clip": "idle", "solid": false}`. Without `clip` it holds the first frame of its first clip; a clip the file lacks fails the build, naming the clips it has. A model may list lighter versions to draw from a distance on, nearest first: `"lod": [{"path": "troll_3k.glb", "from": 15}]`, with `from` in metres from the eye in a picture 1280 pixels wide, rising, at most four. Each must read as the same kind of model; a skinned one needs the same joints, by name and order, and the clip its entry plays. The viewer multiplies each distance by the picture height divided by 800, then cross-fades to the next version over the last 15% before that distance. Complementary screen-door masks share the pixels between the two versions, with both playing the same instant of the clip. The compiled GLB keeps their markers but not the models.
- Lights. A model's entry may list the lights each of its marks gives: `"lights": [{"at": [0, 1.1, 0], "colour": [1, 0.55, 0.2], "strength": 6, "reach": 8, "flicker": 0.3}]`. `at` is in metres in the model's own frame, turned with its mark. `colour` is linear RGB, the hue. `strength` is the brightness one metre away, falling with the square of the distance and ending at `reach` metres. `flicker`, from 0 to 1, is how much of the strength wavers, each light on its own phase. A light standing on its own is a mark `light:ID` with its values in the plan's top-level `"lights": {"ID": {…}}`; several marks may share one, and `at` there is an offset from the mark. `"cone": {"toward": [0, -1, 0], "angle": 40}` makes a spot, `angle` being the beam's full width in degrees. Lights cast shadows unless they say `"shadow": false`. `"all_hours": true` keeps a light at full strength when `environment.lamps` dims the others by day, for halls, tunnels and furnaces that no daylight reaches. A light may also set `"effect": "ID"` to play one of the plan's effects at the light's position; when that effect is a `"flame"`, the light's strength flickers with the flame in place of its own `flicker`. The top-level `"ambient": {"colour": [0.35, 0.4, 0.5], "strength": 0.08}` is the light everywhere, and its optional `"fog": {"colour": […], "density": 0.05}` the air: after `1 / density` metres about two thirds of a surface has given way to the fog's colour. `ambient` may also list `"rooms": [{"rooms": ["U09", "U10"], "colour": […], "strength": …, "fog": {…}}]` for rooms with air of their own. A room is a top-level `place` step whose part holds a `room` mark (directly or in a nested `place`); names are checked against the plan's rooms and each room may appear only once. In a lit view, the eye takes a named room's air when that room's own boxes put a floor under the eye and a roof over it (lowest roof wins where rooms overlap); a room without a roof over the eye stays in the place's air. Changes blend linearly over 1 second. An optional top-level `"lantern": {"colour": [1.0, 0.72, 0.42], "strength": 10, "reach": 8, "height": 1.4, "flicker": 0.05, "shadow": true}` tunes the player's carried light (every field optional with those defaults; `reach` above 0 and at most 50 m, `height` 0.5 to 2.5 m above the feet, `flicker` 0 to 1). Only the lit views use it — Design Mode Walk, `level --walk`, `level --record --lantern` and `level --tour --lantern` — and the compiled GLB does not change; the lantern rides `height` above the feet, 0.3 m right and 0.25 m ahead of the eye horizontally, and comes first so the 64-light limit never drops it. Light a dark place from the player's lantern (and placed lamps), not by raising the rooms' ambient air. A `light:` mark whose id is not listed, or a value that cannot light anything, fails the build.
- Foe routes. A mark of kind `route:ID` is a waypoint on route `ID`, and `route:ID:pause=SECONDS` is one where the foe waits. The waypoints of a route are walked in the order of the `N` in each mark's id, `ID.wp.N` (waypoints without one follow, in plan order), so a generator writes them as `{"op": "mark", "id": "gate.wp.0", "kind": "route:gate", ...}`. `Level::routes` gives each route's markers in that order. Design Mode draws and drags them (see [DESIGN-MODE.md](DESIGN-MODE.md)); the level view does not yet move a foe along them, and the compiled GLB keeps them as ordinary marks.
- Effects. A top-level `"effects"` map defines visual effects placed by `effect:ID` marks or named by a light's `"effect"` field: `"effects": {"torch": {"effect": "flame", "scale": 1}, "smoke": {"effect": "chimney", "scale": 0.6, "seed": 3}, "drip": {"effect": "drip", "to": [0, -2.4, 0]}, "shaft": {"effect": "shaft", "to": [0.4, -6, 0.2], "scale": 0.8}, "custom": {"effect": "fx/peat_mist.json"}}`. `effect` names a VFX preset, one of the four built-ins (`"flame"`, `"drip"`, `"shaft"`, `"falls"`), or a recipe JSON path relative to the plan (ending in `.json`). `scale` (default 1, finite and above 0) sizes the effect: for a flame the height is `0.4 m × scale` (1 for a torch, 2.2 for a brazier, 0.3 for a lantern), and for presets it scales sizes, spreads, offsets, drifts, radii and relief via `Effect::tuned`. `to` (optional, metres in the mark's turned frame) sets where a beam, drip or shaft aims; a drip defaults to straight down to the block-out floor below, and a shaft defaults to 6 m down. `seed` (default 0) varies casts alongside a hash of each mark's id so two marks of one effect differ. `embers` (flame only, default `false`) switches to the deep orange-red `Flame::embers()` fire. Built-ins:
  - `flame`: burns a `Flame` at the mark (add a second smoke mark if you want rising smoke).
  - `drip`: drops a bright falling streak every 1.2 to 4 s (chosen per mark from its seed with jitter), leaving a wet `splash` decal on stone. On water the nearest eight impacts bend the reflection and lamp highlights in a widening ripple that fades within 1.5 s.
  - `falls` pours a sheet of water from the top centre of an `effect:` mark. For example, put `"spillway": {"effect": "falls", "to": [0, -4.5, 1.2], "width": 1.4, "mist": 0.6, "throw": 1.2, "seed": 2}` in `effects` and place an `effect:spillway` mark at the lip. By default the sheet leaves the mark along its turned +Z axis. Only `falls` accepts an optional chute such as `"run": [0, -2, 1.5]`, a vector of three finite numbers in metres with length 0.1 to 50 m. The water slides straight from the mark to the end of the run, then launches along the slope. Both `run` and `to` are measured from the original mark in its turned frame. The foot lands at `to` or, if omitted, where gravity takes the water to the floor or water below. Only `falls` takes `width` (metres across the lip, 0.1 to 20, default 1), `mist` (spray and mist, 0 to 1, default 0.5) and `throw` (forward speed in metres per second, 0 to 10, default 1). `scale` multiplies the width and launch speed. After about 3 m of free fall the sheet sways and thins into strands, with more gaps and falling drops the farther it falls. At `All` it throws up spray and low mist, leaves a wet splash on stone and churns water at the nearest four water impacts. The churn patch, white centre and curling streaks grow with width and free drop up to 2 m of drop, with little white at low `mist`. `Lights` shows just the sheet, even when selected. `Off` hides it. The starting mark must be within 40 m of the eye. On this laptop's integrated GPU (60 frames at 1280 × 800, High, lit with the lantern), a 1.35 m fall seen across the Drop Basin added about 2 ms, and standing at its foot about 7 ms: the sheet about 1 ms, churn and splash about 1.5 ms, and spray and mist the rest, because a fall's mist switches on the ray-marched volume pass, which fog in the same view would already have paid for. `"mist": 0` keeps a fall at about 2.5 ms close up.
  - `shaft` feeds the four nearest beams into `lens.mist` (radiance from a light at the mark, else ambient) and drifts `cave_dust` motes along each beam. Only `shaft` accepts `strength` (0 to 2, default 1), which scales mist and dust together. Set it to 0 to hide both. Dust fades within 1.5 m of the eye and the mist fades as the eye enters the beam. Each shaft mixes in at most 60% of its light.

  Dungeon presets worth knowing (all in [VFX.md](VFX.md)):
  - `campfire`: flickering coals, drifting smoke and rising embers.
  - `cinders`: drifting field of bright fire motes.
  - `embershower`: spiral of hot coals falling through the air.
  - `cave_dust`: glittering dust motes in a narrow air current.
  - `ground_fog`: low cool fog creeping over stone.
  - `steam`: hot white vent plume rising from pipes or grates.
  - `chimney`: soft drifting smoke rising above torches or kilns.
  - `incense`: thin aromatic wisps curling upwards.
  - `miasma`: crawling luminous green vapour over stagnant sumps.
  - `spores`: suspended luminous spores in damp caves.
  - `fireflies`: isolated golden flecks drifting in dark air.

  Finite presets re-cast cleanly when they end (advancing the seed each cycle) so placed effects never stop; fields with `"duration": "forever"` cast once. Only effects within 40 m of the eye play, and past it the smoke of recipes with a `far` (`chimney` and `campfire`, 150 m) shows as a few large puffs (start and stop as the eye moves; `--all-models` or `M` plays all except distant falls). `LevelStage::set_effects(Effects::All | Effects::Lights | Effects::Off)` sets quality: `All` in `level`, `--tour` and Design Mode Walk, `Lights` (flames and fall sheets, plus a selected effect mark while editing) in Design Mode's free camera, and `Off` for a bare view (`X` or `--effects` in `level`). Tour views advance effects for a fixed 2.5 s before each shot so smoke has risen and drips have fallen reproducibly. In a lit view, smoke, fog and every other volume takes its light from the room's air and the lamps shaded that frame, measured at the volume's centre: a quarter of what a wall turned to the lamp gets, since a cloud scatters light every way. Fog far from any lamp stays dark, and smoke over a fire is lit from below. A fire's own glow is unchanged. Particles (sparks, motes, drops) are still drawn at their own brightness. Only views draw effects; the compiled GLB does not change. An unknown effect id in a mark or light, a non-positive scale, a non-finite `to`, or a missing recipe file fails the build, and the level view refuses an unknown preset name with the three closest presets. On this laptop's integrated GPU over U03's weir basin (60 frames at 1280 × 800, High quality), effects `Off` measured 44.1 ms median, `Lights` (flames only) measured 44.1 ms median (~0 ms overhead), and `All` (flames, two `chimney` smoke plumes, three drips over water and `ground_fog`) measured 46.4 to 52.8 ms median (about 2 to 9 ms over `Off`, mostly from ray-marched volumes); loading with effects and pipeline preparation added about 0.27 s (4.95 s vs 4.67 s).
- Marks of kind `entry:ID`, `exit:ID` and `link:ID` are the ends of the place's connections: the ways in, out and between its floors, each standing where the player stands. A top-level `connections` lists them by id: `"connections": {"chute": {"name": "Deep Lake chute", "leads_to": "High Moor", "one_way": true}, "V1": {"name": "Flooded shaft", "leads_to": "L01", "one_way": true}}`. `name` is optional. `one_way` means into the place for an entry, out of it for an exit and toward `leads_to` for a link. `leads_to` names the other place for an entry or exit, and for a link the room its far end stands in; a one-way link needs it. A link has exactly two marks. A listed connection without marks, a mark whose id is not listed, or one id on marks of two kinds fails the build, except for a local terrain exit and entry pair described below.
- A top-level `surfaces` gives palette entries a tiling texture: `"surfaces": {"basalt": {"albedo": "../surfaces/basalt.png", "normal": "../surfaces/basalt_normal.png", "orm": "../surfaces/basalt_orm.png", "height": "../surfaces/basalt_height.png", "depth": 0.03, "size": 2, "tint": [0.8, 0.8, 0.9]}}`. Each key names a palette entry. `albedo` is required, an sRGB PNG or JPEG drawn as it is rather than in the palette colour. `normal` (tangent space, +Y up), `orm` (occlusion, roughness and metal in red, green and blue) and `height` (8-bit grey, light high) are optional. `depth` sets the metres of apparent depth for `height`'s full range (default 0.03, from 0 to 0.15), using parallax occlusion mapping (5 steps head-on to 14 at grazing with a linear refine, disabled on water) that fades smoothly to zero between 6 and 10 m from the eye so distant pixels pay nothing; a top-level `"parallax": false`, `Effects::Off` or `level --no-parallax` turns it off everywhere. On this laptop's integrated GPU over U03's weir basin (60 frames at 1280 × 800, High quality), looking along walls close by with the lantern, parallax added about 5 ms median (54.5 ms against 49.5 ms with it off); the ORM and height pictures and model surfaces cost about 5 ms more against the same place with none (43.4 ms), and 0.5 to 0.7 s of loading. A view with fewer walls near the eye pays less. At distance, mipped normal maps widen roughness (Toksvig) and ORM occlusion micro-shadows direct light so joints and shine hold up instead of flattening into planes. `size` is the metres one repeat covers, default 1. `tint` is linear RGB multiplying the albedo, so one grey set can serve several stones. `"projection": "world"` lays the images by world position instead of along the faces: three samples, on the planes square to X, Y and Z, blended by the normal, so domes, lumps and uneven floors show no seam, stretch or streak. Use it for rock and earth with no grain to follow; brick and dressed stone keep the default, `"uv"`, so their courses run along curved walls. It costs three texture reads where one would do, and only the views draw it: the GLB keeps its texture coordinates. A key the palette lacks, a size of 0 or less, a depth outside 0 to 0.15, or a negative tint fails the build; `gw level` also fails when a file is missing. The level viewer and the place view draw them. Entries without one stay in their colour, as do the compiled GLB and the game. [tools/surfaces/maps.py](../tools/surfaces/maps.py) derives a normal, an ORM and a greyscale height map from a painted albedo, lined up with it and tiling as it does: `uv run --with pillow --with numpy tools/surfaces/maps.py basalt.png --out surfaces --rough 0.6`.
- A surface's `vary` keeps a wall or floor from reading as one picture tiled. `"vary": {"tiles": "course", "courses": 6, "tint": 0.12, "damp": 0.2}`. `tiles` breaks the repeat in one of two ways:
  - `"course"` is for brick, ashlar, flags, timber and plate. Each course slides along its length by its own amount and nothing turns, so courses stay level. `courses` is how many courses one picture holds, from 1 to 64. With `step`, in pictures, a course slides only by whole steps, so joints that must line up still do: `0.5` for a picture two stones wide in running bond. The cut between courses runs in the joints. The place view finds them, as the rows whose brightness departs most from the rest, lighter mortar or darker. `phase`, a fraction of the picture's height from its top, sets them by hand.
  - `"shift"` is for rock, rubble, peat and earth. The picture moves by offsets that change over a few repeats, blended where they meet. `angle`, in degrees up to 180, lets it turn as well. Keep it 0, the default, or small for a picture with a grain or bedding. Use more for one with none, such as gravel or moss.

  `tint`, from 0 to 1, lightens and darkens large patches about `scale` metres across, 8 by default. `damp`, from 0 to 1, makes that much of the surface dark and glossy in patches. Patches follow world position, so they run across faces and parts. `vary` goes on a `ceiling_` twin as on any surface. Only the views draw it: the GLB does not change. On this laptop's integrated GPU, every surface of the real place varied cost about 2 ms a frame.
- A surface's `layers` coat it with up to two stains, where water and growth would put them. `"layers": [{"tint": [0.16, 0.13, 0.1], "damp": 0.6, "foot": 1.1, "noise": 0.4}, {"surface": "bs_moss_peat_earth", "top": 1.2, "up": 0.6}]`. A layer darkens or colours the surface by `tint`, a multiplier per channel, or lays another surface's picture over it with `surface`, which may be tinted too. `damp`, from 0 to 1, makes it dark and glossy as well. Where it lies:
  - `foot`, in metres, climbs a wall from the floor below, the peat stain of a flooded passage.
  - `top`, in metres, hangs from the roof above a wall, or from the wall's own top where it is open to the sky. It runs down in streaks, from a quarter of that to nearly twice as far.
  - `up`, from 0 to 1, covers faces that look up: floors, ledges and steps. `foot` and `top` go only on walls.
  - `noise`, from 0 to 1, breaks the cover into holes.

  Give at least one of `foot`, `top` and `up`, and at least one of `surface`, `tint` and `damp`. A surface named by a layer needs no palette entry of its own, and only one layer of a surface may name one. Heights are measured on the block-out: on a model wearing a plan `surface`, only `up` layers apply and `foot` and `top` are skipped. Only the views draw layers: the GLB does not change. Coating five surfaces of the real place cost about 2 ms a frame and 0.2 s of loading.
- Cracks use the built-in pictures `hairline`, `fork`, `branching`, `wide`, `stepped`, `jagged`, `crazed` and `seam`. Name one directly or add a style to the plan's top-level `cracks` map.

  ```json
  "cracks": {
    "mossy_fork": {
      "like": "fork", "tint": [0.9, 0.95, 0.85], "lip": 0.6,
      "plants": {"models": ["bs_crack_plants"], "every": 1.2, "chance": 0.6, "scale": [0.7, 1.2]}
    }
  }
  ```

  Give either `like` naming a built-in or all four pictures `albedo`, `normal`, `height` and `orm` as paths relative to the plan. Paint the split from left to right with alpha for coverage, 128 grey for unchanged stone and green up in the normal map. `tint` multiplies the albedo by three non-negative numbers, default `[1,1,1]`. `lip` from 0 to 1 (default 1) scales the bright edge. At 0 the split only darkens the stone.

  With `plants`, give a non-empty list of model ids from `models`, the spacing `every` in metres above zero, a `chance` from 0 to 1 per spot and a positive `scale` range, minimum first. A plant's origin sits on the split, X along it with a small random turn and Y out of the stone. Plants never block walking, even if the model is solid elsewhere.
- To place a crack by hand, give its first point a name, then add `.p.1`, `.p.2` and so on in the same part. Use the same `crack:STYLE` on every point. For example, these two marks run down a wall.

  ```json
  {"op":"mark","id":"split","kind":"crack:fork","at":[4,6,0],"snap":"wall","width":0.4},
  {"op":"mark","id":"split.p.1","kind":"crack:fork","at":[5,1,0],"snap":"wall"}
  ```

  As for any mark, `at` is in cells. The first mark's `width` is the width of the whole strip in metres, from 0.02 to 2 (default 0.25). The picture follows the points in number order on the nearest wall, floor or ceiling. A single point centres the picture there at its own proportions. It runs horizontally on a wall or along X on a floor before the mark's `turn` and `yaw`.
- To scatter cracks, add a layer such as `{"cracks":0.5,"styles":["hairline","fork","stepped","mossy_fork"],"width":[0.12,0.45],"on":"both","seed":3,"plants":0.4}`. Give a density `cracks` from 0 to 5 per square metre and at least one style. The viewer picks a style and a width for each split. The width range is in metres, minimum first, both from 0.02 to 2 (default `[0.12,0.45]`). Use `on` to choose `walls`, `floors` (including ceilings) or `both` (default). The same unsigned 32-bit `seed` (default 0) repeats the scatter on unchanged faces. `plants` from 0 to 1 (default 1) multiplies the style's chance. A crack layer can go alongside two coats. Keep coat keys out of it and leave water free of layers.

  Cracks and their plants draw at every effects setting. Turn both off with `"cracks_on": false` at the top of the plan or `level --no-cracks`. Only the views draw them. The compiled level keeps the ordinary marks. The viewer groups cracks in 6 m cells and draws only the cells within 40 m that are in view, fading them out from 25 m. On this laptop's integrated GPU (60 frames at 1280 × 800, High, lit with the lantern), with about 20,000 scattered cracks and 440 plants over the zone, cracks and plants together cost 0.8 ms in front of a wall at 4 m and 1.5 to 1.7 ms looking down a room or a passage.
- A surface's `water` draws its upward faces as moving, reflecting water. `"water": {"flow": [0, 0.4], "colour": [0.018, 0.018, 0.013], "clarity": 0.4, "ripples": 0.45, "foam": 0.45, "reflect": 0.85, "roughness": 0.04}`. Every field is optional; `"water": {}` gives defaults tuned for dark peat water in a torch-lit cave:
  - `flow`, default `[0, 0]`, metres per second along X and Z (use `[0, 0]` for a still pool, which drifts slowly in two crossing directions).
  - `colour`, default `[0.018, 0.018, 0.013]`, deep water colour in linear RGB.
  - `clarity`, default `0.4`, metres of depth down to the block-out floor below over which the bed fades into `colour`.
  - `depth`, none by default, 0 to 100 metres: a depth for the whole surface in place of the measured one. On a model's upward faces nothing is measured, so without `depth` the water there is deep and shows only `colour`.
  - `ripples`, default `0.45`, from 0 to 1: strength of two world-space scrolled layers of the surface's normal picture (or a built-in ripple normal when the surface has none).
  - `foam`, default `0.45`, from 0 to 1: a broken, drifting band where water meets stone walls, piers, boulders or flush stone banks, plus streaks in fast flow. On a model only the streaks are drawn, since its banks are not known.
  - `reflect`, default `0.85`, from 0 to 1: strength of reflections and lamp glints.
  - `roughness`, default `0.04`, from 0.01 to 0.5: tightness of lamp highlights and sharpness of screen-space reflections.

  A water surface may use `vary`, but cannot be combined with `layers`. Only the views draw water: the GLB does not change. Each connected water body (touching upward faces of one water surface at one height, the block-out's and the models' apart) gets a screen-space reflection box; each frame, the single body most prominent in the view (largest on screen, near the eye) receives lens screen-space reflection, while other visible pools keep fresnel and lamp highlights. `LevelStage::set_water_reflection(bool)` turns screen-space reflection on in `level`, in `--tour` and in Design Mode's Walk, and off in Design Mode's free camera; moving ripples and foam stay on. On this laptop's integrated GPU over U03's weir basin at 1280 × 800, water without reflection measured 45.9 ms median vs 40.5 ms baseline (about 5 ms, and 0 to 1 ms when not sharing the GPU), and turning screen-space reflection on measured 46.6 ms median (about 6 ms total over baseline).
- The [compiler](../crates/assets/src/blockout.rs) limits a build to 1,048,576 occupied cells, eight million cell operations and grid bytes, 100,000 expanded steps, 32 nested parts and 800,000 triangles. `gw level` warns past 400,000 triangles, since every view draws them all. Overlarge or cyclic layouts return an error with step and part context.

The [mesh builder](../crates/assets/src/blockout/mesh.rs) drops internal faces and merges coplanar faces of the same colour into rectangles. Each exposed surface has UVs at one repeat per metre. Collision boxes may span paint seams. Shapes follow the grid, including cuts, except a `cut_profile` passage. For rounded trim, use separate geometry as the vault does above head height.

### Package index

Run this from the package root to index a scene without drawing it.

```sh
gw index scene/plan.json --root . --zone cut --out scene/index.json
```

`--root` defaults to the plan's directory. For format 1, pass the directory containing `scene/` so paths include that prefix. `terrain.zone` supplies the zone ID when present. Otherwise give `--zone ID`. For a travel Ref, pass `--travel REF=STEP_MM,WADE_MM,WADE_PERMILLE` or set `GW_TRAVEL` as below. Host-supplied ground has no file or edge in the scene.

The index lists the plan and its dependencies once each with byte counts and SHA-256 hashes. Named tweaks must exist and are applied once. The resolver follows model variants and external glTF buffers and images, and rejects symlinks and paths outside the root.

`resolved.targets` lists every named mark and placed part, sorted by `path` then `kind`, with duplicates preserved. A mark keeps its exact kind from the plan. Its path is `ID` at the top level or `INSTANCE/ID` inside a named placement. For example, `{"path":"reading","kind":"part"}` names the placement and `{"path":"reading/plate","kind":"model:slab"}` names its mark. `resolved.areas` lists the paths of all `area` marks. The game adds `bindings`.

`settings` contains one View with draw and haze distances rounded to millimetres and linear RGB haze colour. A plain block-out without distance keys uses the format 1 sample's 20 m draw distance and 8–18 m haze. Its default colour is `[0.45, 0.5, 0.52]`. Terrain uses the defaults below.

### Metre-grid terrain

Open the plan in Design Mode or `level`. Check it with `gw level PLACE.plan.json`. A bare landscape can have empty `steps`. Ground uses neither the block-out cell budget nor its triangle budget. Ordinary plan operations and model placements still use `unit`. A GLB contains only the block-out. A terrain-only plan has no GLB mesh.

```json
{
  "terrain": {
    "zone": "high-moor",
    "travel": "walk-test",
    "file": "moor.ground",
    "scene": "moor.scene",
    "paint_warp": 3,
    "materials": ["grass", "rock"],
    "cliff": 1
  },
  "draw_distance": 1000,
  "haze_start": 120,
  "haze_full": 900,
  "haze_colour": [0.66, 0.77, 0.81]
}
```

Use `file` for a path relative to the plan, `zone` for a manifest ID, or both. A local load needs `file`. The same [reader](../crates/assets/src/zone_ground.rs) decodes either source. Scene files and material maps always resolve relative to the plan.

A zone requires a `travel` Ref string. Use the ID in the game's vocabulary. Here `walk-test` is the [shared walk fixture](../crates/assets/tests/data/walk-agreement/README.md) ID. Supply its values separately.

```sh
gw level PLACE.plan.json --travel walk-test=1500,600,450
level PLACE.plan.json --travel walk-test=1500,600,450
gw-design --place PLACE.plan.json --travel walk-test=1500,600,450
```

All three also accept `GW_TRAVEL=walk-test=1500,600,450`. The command line wins. Give the step and wade limits in millimetres, then the wet speed in thousandths of dry speed (1–1000). All three unsigned numbers are required. The plan contains only the Ref. A missing or mismatched binding fails the load. Only standalone terrain without a zone or Ref defaults to 1500, 600 and 450.

The host verifies the manifest digest, resolves the ground bytes and the travel Ref, then calls `world_viewer::desktop::level::read_with_ground_and_travel(path, bytes, travel_ref, parameters, progress)`. The parameters are `gw_assets::zone_ground::TravelParameters { step_mm, wade_mm, wade_permille }`. The loader checks the supplied Ref and gives the bytes precedence over any local file. For an assets-only check use `plan.build_with_travel(dir, Some(bytes), Some((travel_ref, parameters)))`. The older `read_with_ground` supplies no travel binding.

In working light, distances are in metres from the eye. The camera far plane equals `draw_distance` (10 to 16,384 m). Use `0 <= haze_start < haze_full <= draw_distance`. Haze uses smoothstep between those distances and reaches the horizon colour at `haze_full`. The optional `haze_colour` sets the daytime horizon in non-negative linear RGB. Terrain defaults to 240, 40, 230 and the renderer's horizon. The older `far_distance` spelling is accepted for `draw_distance`. Ordinary plans retain their extent-based view.

#### Terrain detail, model range and landmarks

`level --detail 1` uses the metre mesh within 64 m. Beyond that, 16 m tiles gradually merge interior samples on 2, 4 and 8 m grids. Tile boundaries, joins, holes and standable edges keep their original vertices. Closed slopes steeper than 55° use face normals. Walking and picking still use the metre grid.

Use ordinary `model:ID` marks. On a terrain plan the viewer estimates a model's projected size from its longest local axis at a reference width of 1280 pixels. It fades out over the last fifth of the distance to 1.5 pixels across. A positive `draw` in metres replaces that distance. Existing `lod` versions keep their cross-fades.

Versions named in `lod` change at their `from` and nowhere else. A model over 2,000 triangles without `lod` or a surface of its own gets one version with a quarter of them, drawn below 48 pixels across.

Small triangles cost as much as large ones. `GW_FAST_ON=versions` makes up to three coarser versions of every model without `lod` while the level loads (two for one with bones), in place of that one. It is off by default because it changes the picture. Each has a quarter of the triangles before, or half if a quarter would lose too much, and takes over where those of the version before would cover less than 8 pixels on average. A model needs 500 triangles, or 200 if all of its kind in the level have 10,000 together. Faces that cannot be seen from outside are left out. A version takes over only where it strays less than 1.5 pixels from the original, and one that would lose more than 12% of the model's picture, such as thin grass, is not made. A game that calls `landscape::keep_versions` with a folder keeps them on disk for the next start. With `landscape::bring_versions` it can bring them ready made, so that the first start does not wait either. `LevelStage::set_triangle_pixels`, `Landscape::triangle_pixels` or `GW_TRIANGLE_PIXELS` sets the number; more is faster and coarser. While a model is longer than a fifth of the picture's height it keeps its best version; `set_whole` or `GW_WHOLE` sets that share (0 is off).

`Batch::rigid` gives a game's own models shared corners, and these versions when they are on. `Versions::of` prepares both on a helper thread for `Batch::rigid_with`. With `Versions::default()` a model is drawn as loose triangles, which looks the same and needs no preparation, for one that comes during play.

```json
{
  "models": {
    "lamp": {"path": "art/lamp.glb", "draw": 110},
    "tower": {"path": "art/tower.glb", "landmark": true,
              "lod": [{"path": "art/tower-far.glb", "from": 120}]}
  }
}
```

`landmark` applies to every placement of that entry. It is never hidden by distance up to the zone's `draw_distance`, even with a smaller `draw`. Its version follows distance like any other model. Few models need it: without `draw`, a 1 m object already shows to about 440 m. To flag just one placement, use a second model ID with the same path. On box plans, ordinary props retain the old distance rule unless the model has a range override or is a landmark.

A thick wall can hide the models behind it, so they are not sent at all. This is off by default; `GW_FAST_ON=walls` turns it on. Name boxes of solid matter in the root `extras` of its GLB, in the model's own metres with Y up:

```json
"extras": {"gamewright": {"hides": [{"middle": [0, 4, 0], "size": [7.6, 8, 1.2], "turn": 0}]}}
```

`turn` is in degrees about +Y, right-handed, 0 by default. A box must lie wholly inside solid matter in every `lod` version, since anything behind it vanishes, and it may not cover a door, window or slit. A box that reaches out of the model's bounds is reported and left out. Few large boxes work best: each one hides only what lies wholly behind that box alone, and each frame uses the 48 that cover most of the view. A wall that is hidden or fading with distance hides nothing, nor does one closer than half a metre to the eye. Where the view is cut open to the hero, a wall within 1.9 m of the line from the eye to them hides nothing either, and no wall does while the round window or the roof cut is on. Shadows and reflections still see everything. Characters and creatures are still drawn. `models_walled` in the trace counts what was left out.

Set `--detail` from 0.5 to 2 (default 1), or adjust **Detail** in Design Mode. `GW_DESIGN_DETAIL` sets the editor’s initial value. It multiplies model ranges, mesh transition distances and terrain detail distances. Protected terrain edges, the far plane and how far landmarks show stay fixed. `--all-models` bypasses model ranges.

On GPUs with indirect multi-draw and first-instance support, the viewer draws predicted terrain depth, builds a maximum-depth pyramid, then tests the current terrain and bounded model placements before shading. `--no-cull` bypasses this test. Mirror and cut views use frustum culling alone for terrain.

With `--trace FILE`, each frame's `detail` includes `gpu_terrain_ms` (predicted depth and land colour), `gpu_visibility_ms` (pyramid and tests), `gpu_models_ms` (opaque depth and colour), `gpu_water_ms` (terrain sheets), `gpu_shadow_ms`, `gpu_cascades_ms`, `gpu_local_shadows_ms` and `gpu_post_ms`. Unavailable intervals are null. `depth_pyramid` reports whether the two-phase test ran. `terrain_triangles_before_occlusion` counts terrain after mesh selection and frustum culling. `models_drawn` counts placements within range before frustum and occlusion tests. `models_sent` counts those left after the frustum, size and haze tests, and `model_draws` the draws they take in one pass of a zone: one for each placement and material tested by itself, one for a whole run of small equal models. The scene total already includes the terrain, visibility, model and water intervals.

#### Outdoor environment

Add a top-level `environment` to a terrain plan. The level viewer and Design Mode use it in the outdoor view, including at low detail. Entering a closed terrain chamber or switching to indoor lighting (`level --lit`) leaves the outdoor air behind. With no `environment`, working light, distance haze and water keep their previous appearance.

```json
{
  "draw_distance": 1000,
  "environment": {
    "sun": {"bearing": 236, "elevation": 17, "colour": [1.0, 0.83, 0.58], "strength": 2.85},
    "ambient": {"upper": [0.31, 0.33, 0.445], "lower": [0.23, 0.176, 0.17], "strength": 1.0},
    "sky": {"kind": "vault", "zenith": [0.035, 0.043, 0.076], "horizon": [0.295, 0.295, 0.35], "panorama": "look/vault.png"},
    "haze": [
      {"at": 120, "colour": [0.212, 0.222, 0.29], "amount": 0},
      {"at": 235, "colour": [0.245, 0.25, 0.315], "amount": 0.29},
      {"at": 900, "colour": [0.295, 0.295, 0.35], "amount": 1}
    ],
    "height_fog": [{"floor": 1, "density": 0.00135, "falloff": 7, "colour": [0.28, 0.29, 0.355]}],
    "banks": [{"id": "loch", "centre": [-383, 4, 228], "radii": [87, 11, 51], "yaw": 31, "density": 0.024, "edge": 0.44, "colour": [0.245, 0.325, 0.36]}],
    "haze_open": {"from": 40, "to": 105, "scale": 2.15},
    "air": {"shade": [0.21, 0.25, 0.34], "lit": [2.65, 2.28, 1.90], "forward": 0.4},
    "bounce": {"strength": 1.0, "sky": 1.35},
    "grade": {"exposure": 0.0, "contrast": 1.06, "saturation": 1.18, "vignette": 0.2,
              "curve": [0.04, 0.16, 0.42, 0.74, 0.93]},
    "occlusion": {"radius": 0.6, "reach": 48}
  }
}
```

Every entry in `environment` is optional. Positions and distances use world metres regardless of `unit`. Colours are non-negative linear RGB. Strength and density are non-negative.

- `sun` points **towards** the light. Bearing runs clockwise from north (0° along −Z, 90° along +X) through 360°. Elevation runs from the horizon (0°) to overhead (90°). The key and its shadows follow this direction. `ambient` mixes light from above and below by surface normal. The plan’s `light:` marks and model lamps illuminate nearby terrain and models in place of the working lamp at the eye.
- `sky.kind` chooses the palette sky (`open`), a grey cloud deck (`overcast`) or a dark ceiling with a soft opening towards the key (`vault`). Override either gradient colour. An optional `panorama` is a plan-relative 2:1 equirectangular sRGB PNG. North is the centre column, east is three quarters across and the top row looks straight up. Alpha reveals the gradient. Terrain water reflects this sky over a dark bed and fades to the shore by depth.
- For a vault with a panorama, set `sky.lens` to e.g. `{"strength":0.6,"height":26}` to bend the picture near the horizon, including its reflection. Strength runs from 0 to 1. Omit the lens or use zero strength for the usual projection. Height is the elevation in degrees where the effect fades out, greater than 0 and at most 90. Both fields are required when present. The shift follows the sun direction and leaves more of the picture visible through horizon haze. Looking past a tall nearby bank adds a curved ripple that moves with the eye.
- `haze` takes 2 to 32 stops in strictly increasing distance from zero through `draw_distance`. Both colour and amount interpolate linearly, holding the nearest endpoint outside the curve. An amount of 0 leaves the surface visible and 1 replaces it with the given colour. Omit the curve to use `haze_start`, `haze_full` and `haze_colour` as a two-stop shorthand. Supplying any shorthand key alongside the curve fails the build. The format 1 View records the endpoint distances and final colour.
- Up to two `height_fog` layers have full density per metre at and below `floor`. Density halves every `falloff` metres above it. Falloff must be positive.
- Up to eight `banks` have unique, non-empty IDs, an XYZ centre and positive local XYZ radii. `yaw` turns the ellipsoid clockwise in degrees from above, default 0. `edge` from 0 to 1 gives the fraction of the radius that feathers out from the core. The renderer integrates the visible segment even when both endpoints are outside the bank. With `air`, a smooth density profile feathers at least the outer 37% of the radius even at zero edge. World-space noise breaks up the cloud and the sun lights its side.
- `haze_open` increases the distances of all haze stops and reduces extinction in layers and banks by the same factor. It rises smoothly from 1 at eye height `from` to `scale` (at least 1) at the higher `to`, leaving draw distance fixed.
- `air` colours the haze, height fog and banks. Their linear RGB is multiplied by `shade + lit × visibility × phase`. Use non-negative RGB multipliers. The Henyey–Greenstein phase is 1 across the sun. Set `forward` to 0 for uniform scattering or raise it toward 0.95 for a stronger glow facing the sun. The forward gain rolls off below 1.625 and the sky compresses bright highlights at constant hue before grading. Haze, fog and banks share three samples of the baked sun and breaks map per ray. Below 3% opacity only the shade term contributes. The three ray positions stay fixed as a bank enters the view. Banks brighten on the sunward side and can only increase the in-scattering already present along a ray. Haze and height fog approach the horizon hue. All surfaces, including distant terrain paint and cover, lose colour by the same rule as transmission falls. The sun samples broaden toward the far plane to keep narrow ground shadows out of the sky. Shafts are faint across the beam and strongest along it.
- `air` also enables soft near shadows. The live map replaces the coarse model silhouettes near the eye, fading back to the bake by 24 m. Two depth probes measure the gap to the caster. Contacts use one filtered comparison, wider shadows use up to five. Omit `air` to keep the previous atmosphere and shadow filter.
- `bounce` adds one diffuse reflection from sunlit ground to terrain and models. Both controls accept 0–2. `strength` sets the colour returned from nearby ground, using the terrain painting or the palette tint when unpainted. `sky` scales the ambient light lost to terrain and rigid models. Use 0 for unoccluded ambient, 1 for the normal horizon estimate or 2 for stronger shelter. With positive strength, steep faces also gather light from visible lower slopes and receive directional skylight on exposed facets. This extra sky contribution uses `sky` up to 1. Reflected light and the extra skylight fade out from 140 to 220 m. Both `air` and `bounce` request the fixed daylight bake, using the viewer key direction if `sun` is absent.
- `grade` uses exposure stops (default 0, maximum +6), contrast 0.25–4 (default 1), saturation 0–2 (default 1) and vignette 0–1 (default 0). The optional `curve` replaces the usual tone mapper with five **sRGB display values** in 0–1 for deep shade, shade, midtone, lit surfaces and sky. A 0.30 target gives a neutral grey of about 77/255 before vignette. Use `[0, 0.25, 0.46, 0.70, 1]` for a near-identity curve. The input levels are 0, 0.05, 0.18, 0.45 and 1 in linear luminance after exposure and contrast around 0.18. The viewer decodes targets to linear light before fitting smooth cubic segments without overshoot. The last segment eases into the sky target and holds it above 1. Saturation scales chroma, with a common RGB scale for highlights that exceed display white. Vignette comes last.
- `lamps` multiplies the strength of the plan's own lights, both `light:` marks and model lamps, in the outdoor view. It is 1 when absent and must not be negative. The top-level value is the day's. `times.dawn`, `times.dusk` and `times.night` may each set their own, and the numbers blend between the hours like the rest: `"lamps": 0.3, "times": {"dawn": {"lamps": 0.8}, "dusk": {"lamps": 0.8}, "night": {"lamps": 1}}`. An hour that names none takes the day's. At 0 the lights are skipped altogether. Lamps standing in houses out in the zone count as the plan's own. A light with `"all_hours": true` never dims. The player's lantern, a game's own lights such as spells, a glowing material, a flame's particles and the indoor view (`level --lit`) stay as they are. A viewer from before these settings refuses a plan that has either.
- `occlusion` adds screen-space contact shading with radius 0.05–8 m and reach 1–4000 m. Zero in either field disables it.
- For timing comparisons, set `GW_AIR_OFF` before starting the viewer. Supply any comma-separated subset of `air,soft,bounce,curve,mist,banks`. Each disables just its feature. `air` includes shaft and mist shaping, `soft` selects the previous shadow filter and `curve` keeps the other grade settings. Use `mist` to omit the ribbon geometry or `banks` to omit the ellipsoids. Compare `GW_AIR_OFF=shader` with `GW_AIR_OFF=air,soft,bounce,curve` to isolate the cost of carrying the disabled paths in the compiled shaders. Both disable all four features. Only `shader` makes that choice a compile-time constant.
- See [Fixed sunlight, breaks and mist](#fixed-sunlight-breaks-and-mist) for the optional sun mask, shafts and mist ribbons.

#### Two aligned grids

All numbers are little-endian and all planes use `row * width + column`. X increases east, Z increases south, Y is up. Sample (0, 0) lies at the northwest corner at the signed origin (x, z) in metres. Floor world X and Z **before** subtracting the origin. For raw data each cell includes its lower edges and excludes its upper edges. Standing positions use the boundary rule below. Use a positive footprint with at most 1,000,000 cells.

**Standing ground** uses the game's uncompressed GWGROUND v1 file. Write the 64-byte header with Python `struct.pack("<8sIIiiIIII24x", b"GWGROUND", 1, 64, x, z, width, depth, 1000, 0)`. Append three complete planes in order, i32 absolute standing height in mm, u32 water depth in mm (0 dry), then u8 standable (0 or 1). Total length is exactly `64 + 9 * width * depth`. The raw ground owns all movement.

**Scene** is optional. To write `terrain.scene`, use the 24-byte header `struct.pack("<8siiII", b"GWSCENE1", x, z, width, depth)` with the same origin and dimensions as the ground. Append four complete planes in this order. With `n = width * depth` the file has exactly `24 + 10*n` bytes, without padding or compression.

| Byte offset | Element | Meaning |
| --- | --- | --- |
| 24 | i32 | Absolute drawn bed or land height in mm |
| 24 + 4n | i32 | Absolute water level in mm, strictly above the bed, or −2147483648 for dry |
| 24 + 8n | u8 | Hole, 0 draws the cell, 1 omits land and water. Provide the opening's sides in the scene |
| 24 + 9n | u8 | Zero-based index into `terrain.materials` |

Supply all four planes, including valid values at holes. For boards over a loch write +350 mm dry standing ground, a submerged scene bed, water level 0 and hole 0. Place the boards with ordinary plan operations. For a chamber write the floor as standing ground and the hill as the scene height, also with hole 0. Only use hole 1 where the scene supplies the visible opening.

Without a scene file, draw the standing heights with water at height plus positive depth, no holes and material 0. The optional older `regions` file supplies only the n material bytes and cannot be combined with `scene`. Use one to six non-water palette entries. Matching `surfaces` provide albedo, normal, ORM and height maps, tint and repeat size in metres. Each cell uses its own index. Optional `cliff` sets the material index for joins, defaulting to the higher cell. Projection follows the triangle normal in world metres.

`terrain.paint_warp` controls the displacement of the paint lookup in metres per axis (0–16, default 3). Set it to 0 for exact outlines with the usual shared-corner blend. For precise boards, roads or markings use 0. At load time two scales of world-space noise offset a bilinear lookup of the material plane. A displaced sample cannot jump a cliff, a change of standability or a hole. With `terrain.vary`, the displaced material fades back to the local one as the difference in ground height grows from 5 to 20 cm. This keeps a raised bank from painting over the track below. Corners average the incident weights on each surface. Joins keep their own material. The source indices, geometry, map picking and walking data stay unchanged.

Give every wet sample in a standing body the same water level. Sheets extend over adjoining dry samples and intersect the drawn bed. They use the common Landscape water shader. Varying levels interpolate on the same triangles. No flow direction, tide or waterfall is encoded.

#### Ground colour and relief

Add `"colour": "high-moor.colour.png"` to `terrain` for a continuous painting of the land. The path is relative to the plan. Supply a single **8-bit RGB or RGBA PNG**, exactly the ground width by depth. Each pixel belongs to a cell centre. Column 0 is west and row 0 is north. For ground origin (−500, −500), the first pixel is centred at (−499.5, −499.5) metres. The painting stays fixed to the grid when `paint_warp` moves the material boundaries.

RGB is the **sRGB albedo** to see at distance, before lighting. Paint the broad colours of turf, heather, peat and rock here. Alpha is linear wetness from 0 (dry) to 255 (soaked, darker and glossier). A three-channel PNG supplies zero wetness. Keep the full RGB values in dry pixels even when alpha is zero. An editor that clears transparent pixels will erase that ground colour.

Near the eye each tiled albedo is divided by its linear average so the tile adds local detail to the painting. Without a picture, tiles keep their own colour and tint and fade to their own average. In either case the viewer bakes pale crests, darker hollows and damp banks from the drawn heights and water at load. With fixed sunlight, baked sky visibility scales the ambient light once. Otherwise the ground colour bake estimates distant terrain occlusion from the surrounding horizons. It takes the wetter of the shoreline and the painted value. Scene overrides take precedence and holes contribute no height or water. This affects shading only.

The viewer keeps tiles up to 1024 square, using 512 square when all inputs fit. At a blend it samples the two strongest materials on at most two planes. The geometric face normal selects a horizontal, inclined (35° or 60°) or vertical projection for each triangle. Inclined and vertical planes follow the downhill direction in 16 fixed bearings. Each material uses its own metres per repeat. To give an outdoor material relief, use the same `surfaces` fields as indoors, for example `"height": "../surfaces/wm_peat_height.png", "depth": 0.03` inside the peat surface. Light greys stand high at material edges.

At the default detail setting, parallax on the dominant projection fades from 6 to 10 m. The existing parallax switches still apply. Normal and roughness detail fade from 40 to 84 m and tiled albedo from 72 to 135 m. Beyond that a single filtered ground lookup supplies the baked colour and wetness. Slopes over 30° retain one filtered tile sample to vary the brightness of the painting along the face. The detail setting scales all three fade ranges.

##### Tile variation and contact shade

Add either of these optional objects inside `terrain`. The values shown are the defaults for an empty object. Omit the object to disable its effect.

```json
"vary": {"cell": 4.0, "turn": 1.0, "blend": 0.25},
"contact": {"strength": 0.6, "reach": 1.3, "cover": 0.4}
```

`vary` offsets and turns the dominant projection in a fixed grid of hexagons. `cell` sets the spacing between centres in metres (1–32). `turn` limits rotation in fractions of a full turn (0–1). Zero keeps the offsets. `blend` sets the transition width as a fraction of the cell (0.05–0.5). The two nearest cells share the blend, which narrows at three-way corners. Parallax eases out as the two weights become equal. The second plane keeps its original coordinates and contributes only above a 10% share. From 28 to 36 m the second cell, plane and material fade out together. The dominant tile keeps its offset and turn.

With `vary`, the colour map uses up to 8× anisotropic filtering. The lookup shifts by up to 0.45 m per axis to break up straight edges. This shift, blend contrast recovery and the second material’s normal and roughness fade out from 12 to 15 m. For nonmetal terrain the viewer packs occlusion and roughness alongside the normal at each mip level. Beyond 36 m a tile changes only the brightness of the painted colour, preserving its saturation as detail fades. The environment’s distance haze stretches the normal, roughness and albedo ranges by up to 1.6× at haze amounts of 0.05 or less. The original ranges apply at 0.35 and above.

`contact` bakes shade under placed models and cover when loading the stage. `strength` (0–1) is the centre darkening for a model at least one metre tall. Shorter models cast lighter shade. `reach` is a positive multiplier on the footprint radius. `cover` (0–1) limits the shade from local cover density. The bake uses the rules’ masks, clearance, clumps and ground filters before random placement, spacing and distance thinning. It darkens sky fill and bounced light, and reduces direct sunlight by half as much. Reload after moving models.

The shade map covers the entire grid at four samples per metre on each axis. Model footprints use that resolution everywhere. Cover density uses it within 72 m of the level start and one sample per square metre elsewhere. The shade fades between 48 and 72 m from the eye. Its three R8 levels take 21 MB for a 1000 × 1000 m zone. If the device cannot fit the longest edge, the viewer skips the finest levels until it fits.

For terrain pipeline diagnostics, set `GW_GROUND_OFF` before launching the viewer. A comma-separated list removes portions of the shader before compilation. Use `vary` for the hexagon sampling, `contact` for baked shade, `warp` for the colour lookup shift, `contrast` for blend contrast recovery, `haze_detail` for extended detail ranges and `sampler` to fall back to the decal sampler. For example, `GW_GROUND_OFF=vary,contrast` leaves the colour warp active on a plan with `terrain.vary`. Use `GW_GROUND_OFF=all` to disable all ground shader changes while retaining mesh relief, shadows and bounce. Restart the viewer for each change. Plan parsing and CPU baking are independent of these switches.

For performance comparisons, `GW_GROUND_OFF=far` restores the persistent bank projection, four-load daylight and bounce lookups and the general shader for distant tiles. `GW_GROUND_OFF=march` restores the 5–14 step height march. `GW_GROUND_OFF=tiles` disables early rejection of the second material after the first height sample. Combine them as `GW_GROUND_OFF=far,march,tiles` to keep the original six features enabled. These diagnostics work in release builds.

Changes meant to save time without changing the picture have a switch each. `GW_FAST_OFF` takes a comma-separated list of names to leave out, or `all`. `GW_FAST_ON` adds names and is read after it, so `GW_FAST_OFF=all GW_FAST_ON=open-land` measures one alone. `GW_FAST_OFF=batches,lean-models,corners,lamp-grid` is the state before those four came; `all` turns off older changes too, so it is no fair "before" for frame times. On by default on every system: `plant-light` works out daylight, fill, lamps and haze at the corners of rule-grown plants, `plant-order` draws those plants nearest first, `open-land` gives plain land under open sky a small ground program, `batches` draws equal models of up to 256 triangles a material together in place of testing and drawing each by itself (`GW_BATCH_TRIANGLES=N` sets another limit), `lean-models` gives most models a smaller program, `corners` lets rigid models share equal corners, and `lamp-grid` weighs a distant lamp only where it stands. `GW_FAST_OFF=batches,lean-models,corners,lamp-grid` turns the last four off. Off by default: `walls` leaves out models wholly behind a solid wall, `versions` makes coarser versions of models that bring none (this one changes the picture), `plant-depth` draws the plants' depth first, `ground-blend` halves the band where two ground materials meet between 5 and 14 m from the eye, and `narrow-cut` makes what `Landscape::cutaway` opens a cone that fits the character, with a near plane of 0.1 m where the game says that a wall is beside the eye (`Landscape::wall_near`). On by default, and only at work in the simple lighting: `flat-rings` shows the decals `target`, `arcs`, `studs` and `hoop`, which that lighting has no other form of, as flat bands on the walked floor. A decal with another pattern, such as an image, names one of the four in its field `flat`, or it isn't seen in that lighting. A game then calls `vfx.lay` with its floor once a frame while `Landscape::flat_marks` says so; `LevelStage` does it itself. Tiles that a decal touches, water, rooms, weathered ground, cliff skins and mist over water always use the general programs.

Ground with height maps has quarter-metre geometry near the camera. It fades into the metre grid from 10 to 15 metres, scaled by the detail setting. `GW_NEAR_GROUND=30` restores the former reach of 20 to 30 metres, to compare pictures and frame times.

`GW_PIPELINE_TRACE=1` writes one line to stderr for each landscape shader module and pipeline created, with its milliseconds, entry points, sample count, source size and thread. Reused pipelines are silent. Clear the driver's shader cache first to measure a first start.

Models use a smaller shader when their surface has no water, coats, brushed metal, glass or material graph and no decal reaches them. The engine reads this from the material, so there is nothing to set per model. Where such models fill the view it is a large saving on some cards: 6.8 of 18.9 ms at 3440x1440 on a GTX 970, none on a Radeon 680M. It is on by default: `GW_FAST_OFF=lean-models` turns it off, for comparisons.

##### Quarter-metre relief and distance haze

On a metre grid, a terrain surface with a height picture and positive depth enables the finer mesh. For example, keep the surface's usual maps and add the last two fields below.

```json
"grass": {
  "albedo": "../surfaces/wm_grass.png",
  "normal": "../surfaces/wm_grass_normal.png",
  "orm": "../surfaces/wm_grass_orm.png",
  "size": 1.7,
  "height": "../surfaces/wm_grass_height.png",
  "depth": 0.14
}
```

Give an 8-bit greyscale height PNG (RGB is read as luma). Black to white spans `depth` metres, with the original surface at grey 85. This lets turf stand slightly higher than a protected tread. The default is 0.03 and the allowed range is 0–0.15. The engine packs the height into tile alpha. The depth and colour vertex shaders sample that same alpha and the two strongest material weights. With `terrain.vary`, both passes follow the same tile offsets and rotations as the top projection. Parallax can still be disabled separately.

At detail 1 the 0.25 m mesh has full displacement through 20 m, fading back to the metre triangles and their normals by 30 m. Both distances scale with detail. The renderer streams fixed patches in 4 m steps. It protects tracks marked in `terrain.cover.clear`, water, holes, ledges, steep slopes, decks and chamber roofs. The displacement tapers to zero at protected edges. Collision, walking, model placement and CPU picking retain the original grid. Use the land file for larger changes of grade.

With this option flat deep water can simplify away from shore. On outdoor views with an environment, distance haze accelerates terrain and model transitions. The viewer skips bounds wholly past the final 98% haze crossing, including landmarks, and accounts for `haze_open`. Local fog banks never shorten the whole view. Cover batches are also tested against the current terrain depth pyramid where available. Without a positive-depth terrain height picture the ground retains the metre grid.

For a CPU-only comparison on the dressed Moor, set `GW_DETAIL_PLAN` to its plan path and `GW_TRAVEL` to its travel binding. The viewer library test `arrival_submissions` reports both sets of triangle candidates for the 1280 × 720 recording eye before GPU occlusion. Use `--trace` and `GW_COVER_STATS=1` on the device for timings and actual cover submissions.

#### Jointed cliff faces

Enable `terrain.rock.skin` for broken crag bands and pinnacles. For the Moor, use these settings inside `terrain`.

```json
"rock": {"skin": true, "ledge": 3.6, "joints": 22, "dip": 6, "roughness": 1.0}
```

Omitting `rock` or leaving `skin` false keeps the ordinary terrain. Set `ledge` to the vertical spacing between beds in metres. It must be positive and defaults to 6. The main joint bearing `joints` defaults to 30 degrees clockwise from north. The beds dip down to the right when looking along that bearing. Set `dip` strictly between −90 and 90 degrees (default 4). The `roughness` multiplier runs from 0 to 2 (default 1). Zero keeps the facets and mineral bands without horizontal displacement.

Paint the crags in the scene. A cell qualifies if its material index equals `terrain.cliff` or its material name is `rock` or `scree`. The viewer checks the original assignment before paint warp or corner blending. A steep grass cell keeps the ground shader. Set `cliff` to 4 for the Moor, whose fifth material is rock.

With the skin enabled, the metre grid and crags share a filtered map of stone coverage and normals. The edge blends across roughly one to two cells, including in the distant colour map. Surface height and world-space noise break up the edge. For a straight boundary, the two cell centres either side start at one-sixth and five-sixths stone. Give narrow bands room for this blend.

Stone uses its own `surfaces` repeat size in world metres at every distance. The projection tilts with the face so that texture follows the slope. Loose scree retains its own tile on gentle aprons. Block tones change across joints and beds, with darker clefts, lighter upward faces and patches of moss and pale lichen. The common outdoor lighting and haze apply to the result.

The mesh replaces qualifying closed cells with a centre slope above about 55°. It keeps the original rim and stays two metres clear of standable cells and scene holes. Represent roads, stairs and doorways on those grids. A decorative mark alone reserves no space. Walking, collision and terrain ray tests still use the original data.

Bedding cuts form shelves across the face. Horizontal displacement tapers at narrow crests and never exceeds 55 cm. The foot picks up a fringe of the adjoining ground. Upward shelves borrow their surface from gentle dry ground within six metres uphill. This gives turf on ledges below a grassy bench. No extra plants are placed. Use the cover rules for loose stone and ordinary model marks for large fallen blocks. A rigid mark with the cliff `surface` shares the bands, joints, rain streaks, moss and lichen. Set its `relief` to that name instead to keep the model’s own base picture.

The skin shares the terrain's 16 m tile culling. In clear air at default detail, the viewer switches to meshes simplified in 4, 8 and 16 m bins at 40, 88 and 184 m from the centre of the rock bounds, including height. Tile edges stay fixed and sharp folds can retain more samples. Each transition finishes before the viewer switches triangles. With quarter-metre relief the first transition runs from 18 to 39 m and distance haze can bring the later switches closer. Lower detail shortens all three distances. Higher detail keeps the 40 m near limit.

#### Matching the walk

Both viewers use [the same functions](../tools/world-viewer/src/desktop/level/terrain.rs). Use `foot_height` to place feet. The following rules apply to ground plans only. Block-out boxes and models supply no floors, obstacles or headroom tests in these plans. Write decks, treads, walls and chamber floors into the standing grid. Plans without terrain keep their ordinary box collision and 0.55 m step.

1. The checker rejects any standable sample deeper than `wade_mm`. Standable 0 always blocks standing, even on dry ground. A wet standing cell takes `wade_permille / 1000` of dry speed in Walk.
2. Use the raw height of the standing cell for feet and reach. At a point on a shared line prefer east or south. At a corner try southeast, southwest, northeast, then northwest. Take the first in-bounds standing cell. This includes the far edge of the zone.
3. Split the straight move at grid lines. Both cells must be standing. A cardinal step passes when the absolute height difference is at most `step_mm`. At an exact diagonal crossing either two-edge route suffices. When neither side cell is standing, test the direct diagonal height difference and leave any further obstruction to the game’s blockers. The same cell is legal. Other moves between non-neighbours fail the predicate.
4. Drawing and picking use NW–SE triangles. Continue the drawn rock between two blocked cells regardless of height. At an edge touching a standing sample, keep a vertical join above the step limit. Without a scene, a level dry tread above water ends at its edge when the next dry sample back is at the same height. An explicit scene bed wins over that inference. Water and changed scene heights may continue across a standability boundary. Holes never lend their heights to a neighbouring cell.
5. On a simple stair-step boundary the viewer fits a line through the midpoints of the four edges on each side of a corner. It moves the corner toward that line. At isolated turns and height-only ledges the shared corner moves 0.25 m along each horizontal axis toward the lone quadrant. Both lips and the adjoining tops move together. A 45° run becomes a straight line. Junctions and the outside rim stay on the grid. Walking uses the original grid and boundary rule. The maximum visual displacement at a turn is about 0.354 m. Top triangles average their lighting normals across page seams. Joins keep hard normals.

On a continuous road the eye follows the NW–SE grade at 1.65 m above it. On a separate tread, over a hole or under a drawn hill it follows the standing height. The eye eases sudden steps at up to 7.5 m/s, so a 1.5 m step takes at most 0.2 s at a steady frame rate. Large transfers reset it immediately.

Record a straight walk from `--walk-from "SITE"` or `--at X,Y,Z,YAW,PITCH` with `--walk-yaw DEG --fps 60 --frames 120 --record DIR --trace FILE`. The heading overrides the start yaw. Each frame advances at the usual 2.8 m/s dry speed. After the JSON Lines header each frame records `detail.eye_y_m` in metres and `detail.foot_mm` in millimetres. The latter stays on the raw standing sample. Omit `--record DIR` for the trace alone.

Design Mode shows north-up relief under the plan and starts Walk in working light. Home uses a spawn, an entry, the origin if walkable or the first walkable sample in row order. Marks for spawn, sites, entrances, exits and routes must be on standable cells. `--reach` floods terrain cells from spawn using the same step predicate and local transfers. Automatic room tours still measure box floors. Use `--tour DIR --eyes FILE` for fixed outdoor views.

#### Ground cover grown from rules

Put `cover` inside `terrain`. Both Design Mode and `level` grow decorative rigid models in 16 m tiles around the camera. This example uses two grass clumps from the Moor.

```json
"cover": {
  "seed": 8554,
  "clear": "high-moor.clear",
  "rules": [
    {
      "id": "turf",
      "class": "cover",
      "models": {"dress_16": 5, "dress_13": 3},
      "on": ["grass", "heather", "peat"],
      "slope": [0, 32], "height": [0, 136], "water": [1, 9999],
      "density": 3.2, "spacing": 0.32,
      "clumps": {"size": 8, "fill": 0.94},
      "scale": [0.75, 1.12], "tilt": 0.62, "tint": 0.14,
      "mask": "cover/turf.png", "draw": 45
    }
  ]
}
```

Choose an unsigned 32-bit `seed` (default 0) and a unique `id` per rule. The seed, rule name, world cell and candidate number determine each root. Reordering the rules leaves the beds in place. Each rule needs `models` with positive weights, an `on` list of terrain material names and a `density`. All paths are relative to the plan file.

* `clear` is optional. Write the little-endian header `struct.pack("<8siiII", b"GWCLEAR1", x, z, width, depth)` matching the ground, followed by one byte per cell in ground order. Use 1 to keep roots out of paths, decks and model footprints, 0 elsewhere. A rule's optional `mask` is an 8-bit greyscale PNG with one pixel per ground cell. The byte divided by 255 multiplies candidate density.
* `slope` runs from 0° on flat land to 90° on a wall. `height` is in metres above sea level. Both use the drawn top triangle at the root. `water` measures horizontal distance in metres to the nearest wet cell, centre to centre. Without water this distance is infinite. Ranges include both ends. Omitted ranges leave the corresponding filter open. To allow submerged roots include zero in an explicit water range. Holes and separate standing decks above the bed stay clear. Outdoor growth disappears inside a closed chamber.
* `density` gives candidates per square metre at full mask (0–64). `spacing` in metres excludes neighbours of the same rule, even across a tile edge. Omit it for no minimum. Actual counts also depend on `clumps.size`, the patch scale in metres (default 12), and `fill`, the approximate fraction in beds (0–1, default 0.65).
* Use opaque GLBs with the origin at the root. Each instance gets random yaw and a uniform size from the positive `scale` range (default [1, 1]). `tilt` blends upright toward the ground normal and `tint` varies value and hue. Both run from 0 to 1 and default to 0. The viewer samples the GLB base colour into mesh vertices and blends roots toward `terrain.colour` or the terrain material's average albedo. Use ordinary marks for objects that need collision, picking, shadows or detailed finishes.
* `class` sets the maximum reach. The default `cover` reaches 60 m, `middle` reaches 200 m and `large` uses the plan's draw distance. `draw` overrides the class distance in metres. A fixed rank thins smaller plants with distance and detail. Each root fades over the last fifth of its reach. The distant mesh comes from the last authored model LOD or automatic mesh simplification.

To use plant shading, add any of these four fields to a rule. A rule with none of them keeps the original shading, mesh transition and range fade above.

```json
"root": 0.85, "tip": 0.36, "two_sided": true, "normal_up": 0.84
```

* `root` (0–1, default 0.5) mixes the plant base toward darkened local ground colour. By 40% of model height the plant has its own colour. `tip` (0–1, default 0.2) brightens the upper part, reaching a factor of 1 + `tip` at the top. Both use local height above the model origin before scale and slope alignment.
* `two_sided` defaults to true for class `cover` and false for `middle` and `large`. True draws both sides of blades, reverses back-face normals and lets sunlight wrap around and shine through leaves. Use false for solid objects such as stones.
* `normal_up` (0–1, default 0.5) blends each face normal toward the actual terrain normal at the root, independent of `tilt`. Use a high value for a soft carpet and a low value to keep facets distinct.

These rules draw one opaque mesh per visible instance. Mesh switches are staggered by stable rank. Across the last third of `draw`, density falls to zero and the remaining plants take on the ground colour. Each root shrinks as it leaves the visible set. A short, dense rule (class `cover`, `density` at least 10, explicit `draw` up to 30 m) keeps full density through 10 m, thinning toward a quarter by 22 m before the final range fade is applied. Detail scales these distances. For example, try `"density": 34, "spacing": 0.072, "draw": 22` with small blade patches. A larger spacing can remove most of a dense rule's candidates. Give taller tufts their own longer range.

For GPU review set `GW_COVER_STATS=1`. Each rendered view prints instance and triangle submissions by rule to stderr, counting both meshes during transitions. On devices supporting in-pass timestamps it also prints milliseconds for gathering, depth and colour. Counters synchronise the GPU, so turn them off when benchmarking whole frames.

#### Fixed sunlight, breaks and mist

On terrain, give `environment.sun` to bake light from a fixed direction. Bearing points toward the light, clockwise from north (−Z). Elevation is 0–90 degrees above the horizon. With `environment.light` alone the bake uses the viewer's key direction. Mist alone leaves the lighting unchanged.

```json
{
  "environment": {
    "sun": {"bearing": 236, "elevation": 17, "colour": [1, 0.83, 0.58], "strength": 2.85},
    "light": {
      "breaks": "look/breaks.png",
      "shafts": [
        {"at": [-34.13, 12.02, -30.68], "toward": [0.79281, -0.29237, -0.53476], "radius": 3.8, "length": 38, "colour": [1, 0.843, 0.622], "strength": 0.29}
      ]
    },
    "mist": [
      {"line": [[-55, -61], [-47, -58], [-39, -58], [-32, -54], [-27, -47]], "height": 9, "thickness": 3.5, "width": 15, "density": 0.34, "colour": [0.435, 0.423, 0.463]}
    ]
  }
}
```

At load, the viewer traces the drawn terrain toward the sun, projects placed rigid model triangles and estimates open sky from eight horizons. Each metre cell stores sun and sky for the ground and a separate pair for models so they avoid their own projected ground shadows. The live directional map covers only the near 24 m half-width. Animated models cast only live shadows. Reload the plan after changing the sun, grid, mask or placements.

* `light.breaks` is an optional 8-bit greyscale PNG without alpha, relative to the plan. Match the ground width and depth exactly. Pixel (0, 0) covers the northwest cell. The byte divided by 255 multiplies the direct sun after shadowing. Black blocks the sun, white admits all available sun. Sky fill and lamps are independent.
* `light.shafts` accepts up to 12 additive cones. Each starts at XYZ `at`, follows the normalised XYZ direction `toward` for `length` metres and widens to `radius` metres. Use positive length and radius. These are visible beams. Paint the corresponding pool of light into the breaks map.
* Each `mist` ribbon follows a `line` of at least two XZ points. Its centre sits at `height` metres above sea level. `thickness` is its full vertical extent and `width` its full horizontal extent across the line, both positive. With `air`, `density` scales the scattered light with a maximum weight of 0.18. Without `air`, opacity saturates at 1 and up to two mist layers contribute to a pixel.

Colours are non-negative linear RGB. Strength and density are non-negative. Cones and ribbons fade at the eye and where they meet scene depth. With `air`, shafts soften across their width and along their length and dim when viewed from the side. Mist fades edge-on and at segment joins. Both use noise fixed in the world. Soft ribbons add the integrated air colour at the ribbon depth and a sunlit contribution through the intervening haze. Only the strongest coverage contributes where ribbons overlap or double back. The closed-chamber rule below switches off the outdoor bake, beams and ribbons.

#### Sites and a closed chamber

Write a mark such as `{"op":"mark","kind":"site:Barrow chamber","at":[1400,10,1400],"yaw":0}`. At `unit: 0.25` this places the site at (350, 2.5, 350) metres. Use a unique name for each site. The Plan tab and flight show the name after `site:`. Select the site on the plan and choose **Walk from here** in its inspector. The editor starts at the mark's yaw and gets the foot height from the grid. Escape restores the previous editor view. In `level` use `--walk-from "Barrow chamber"`. Fixed tour pictures stay clear of labels unless you set `GW_LEVEL_SITES=1`.

For a chamber beneath a hill, give the inside cells dry, standable ground at floor height. Surround them with a closed ring of standable 0 cells covering the walls. Keep the true hillside height in the scene, with hole 0. Build the floor, walls and ceiling as a closed block-out and leave room for the 1.65 m eye. When the eye is over a walkable cell and below an explicitly higher scene surface, the camera omits the whole outdoor grid, including water, and suppresses direct sunlight. Block-out and models remain visible. This works for a sealed room reached by a transfer. An open tunnel with a view of the outdoors needs a different visibility rule. A lower scene bed under boards does not hide the outdoors.

On a terrain plan you can pair one `exit:ID` with one `entry:ID` under the same connection ID, omitting `leads_to`. Travel runs from exit to entry. For separate arrival and return spots use two IDs. For example these steps in the synthetic plan use quarter-metre units.

```json
{
  "connections": {"down": {}, "up": {}},
  "steps": [
    {"op":"mark","kind":"exit:down","at":[-250,20,162]},
    {"op":"mark","kind":"entry:down","at":[-1238,10,1422]},
    {"op":"mark","kind":"exit:up","at":[-1238,10,1430]},
    {"op":"mark","kind":"entry:up","at":[-250,20,170],"yaw":180}
  ]
}
```

Alternatively place exactly two `link:ID` marks for two-way travel. A one-way link needs `leads_to` naming the room at exactly one end. Both ends of local travel must have walkable cells. Use a different cell for each departure. Entering that cell during a legal movement step transfers the walker immediately to the destination mark's X, Z and facing, with feet on its cell surface. It ends the current move. Standing still there cannot fire the return trip. Leave the cell and re-enter it to go back. An unpaired exit or a destination in another place remains metadata.

Generate a kilometre fixture with `python3 tools/world-viewer/tests/terrain_land.py OUTPUT_DIR`. Set `GW_TRAVEL=walk-test=1500,600,450` and `GW_TERRAIN_PLAN` to its `moor.plan.json` to test it in the viewer's `kilometre_fixture` library test. Set `GW_REAL_PLAN` to a designer plan for mesh sizes and the million-cell checkerboard stress test.

### Ids, handles and tweaks

A generated plan is rewritten often, so hand edits live in a companion **tweak file** that only editors and `gw tweak` write. Every loader (`gw level`, the level viewer, Design Mode and `blockout::read`) reads the plan, applies the tweak file in memory and then builds.

- **Step ids**: any step may carry `"id"`, 1 to 64 characters of `A-Z`, `a-z`, `0-9`, `_`, `-` and `.`. Ids are unique within each part and within top-level `steps`. The build checks them and otherwise ignores them.
- **Plan fields**: a plan may add four optional top-level fields:
  - `"tweaks"`: path to the tweak file, relative to the plan's directory (missing on disk means no tweaks yet).
  - `"notes"`: path to the companion notes file (for example `"old-mill.notes.json"`), relative to the plan's directory. It does not change the build or compiled GLB.
  - `"handles"`: named requests the generator promises to act on when it next runs, each `{"label": "...", "kind": "height" | "move" | "size", "value": N | [x, z], "rooms": [...]}`. `height` takes a number of cells, `move` takes `[x, z]` cells (the room's `place` step), and `size` takes `[width, depth]` cells. `rooms` is optional; when omitted, a view uses the part of the handle's name before its first `.` if that is a room. Handles do not change the build.
  - `"regenerate"`: `{"command": ["bin/rebuild-place", "old-mill"], "dir": "../../.."}`, run by Design Mode on a click in `dir` (relative to the plan's directory, default `.`). Neither the build nor the loader runs it.
- **Tweak file**: JSON with `{"version": 1, "next": N, "tweaks": [...]}`. Each entry names a path in `"at"`:
  - `PART/ID`: the step with that id in `parts[PART]`.
  - `ID`: the top-level step with that id, or the sole top-level `place` step of part `ID`.
  - `lights/ID` and `connections/ID`: entries of those maps.
  - `ambient/ROOM`: the room air entry whose `rooms` holds `ROOM` (shared airs change for all their rooms).
  - `handle/NAME`: a declared handle.
  - For `add`, `at` is the part name (or `steps` for the top level) to append to.
- **Kinds and merging**:
  - `set`: replaces top-level fields of the target (never `op` or `id`), recording the generator's original values in `was` (`null` when absent). A second `set` on the same path merges in, keeps the first `was`, drops keys returned to `was`, and drops the entry when no keys remain.
  - `remove`: hides a step (`"remove": true`) and keeps the original step in `was`. Replaces a `set` on the same path.
  - `add`: appends a step with id `edit-N` from `next` (which counts up and is never reused). A `set` or `remove` on that step edits or deletes the `add` in place.
  - `delta`: requests a change on `handle/NAME`, keeping the handle's original value in `was`. A second `delta` adds to the first; back to zero drops it.
- **Statuses**: applying tweaks reports one status per entry: `applied`, `changed` (the generator changed those keys underneath; the edit still wins), `gone` (target missing or merged entry no longer parses; skipped so the build goes on), and for handles `pending` (plan still equals `was`), `absorbed` (plan now equals `was + delta`), `changed`, or `gone`. `gw level` and the level viewer print one summary line when tweaks are present.
- **Command line** (`gw tweak`):

```sh
gw tweak PLAN set PATH KEY=VALUE...     # VALUE is JSON, else a string
gw tweak PLAN remove PATH
gw tweak PLAN add PARENT STEP-JSON      # prints the new edit-N id
gw tweak PLAN handle NAME DELTA         # DELTA is a number, or X,Z
gw tweak PLAN list [--json]
gw tweak PLAN drop N|PATH
```

Every edit checks that the tweaked plan still builds before writing the file atomically.

**Notes** (`gw note`): a companion notes file (`{"version": 1, "next": N, "notes": [...]}`) holds findings pinned to a world point (`at`) or a placed thing (`on`, a `marker_sources` tweak path or room id), with `room` filled automatically from `at`, `text`, `by`, optional `picture` (relative to the notes file's directory), and `state` (`"open"` or `"done"`). Ids (`n-1`, `n-2`, …) count up from `next` and are never reused after drop. Writes are atomic and a missing file reads as empty.

```sh
gw note PLAN add (--at X,Y,Z | --on PATH) [--by NAME] [--picture FILE] TEXT
gw note PLAN add --from FILE.jsonl [--by NAME]
gw note PLAN list [--json] [--state open|done] [--room ID]
gw note PLAN done ID
gw note PLAN open ID
gw note PLAN drop ID
```

`--by` defaults to `$USER`, else `designer`. `--from FILE.jsonl` adds many notes in one pass: each non-blank line is a JSON object with either `at` (`[x, y, z]`) or `on` (`PATH`), `text`, optional `by` (falling back to `--by`, then the default) and optional `picture`; unknown fields are refused, every line is checked before anything is written, and the notes file is written once. `add --at` (and a `--from` file with no `on` entries) skips building the full level mesh.

**Advice to generators**: write stable ids for everything a person may move or tune (props, lights, placements), declare handles for structural changes only you can make (floors, ceilings, room positions and sizes), never write the tweak file yourself, and when you want to fold hand edits back into your own sources, read `gw tweak PLAN list --json` and drop absorbed or folded entries with `gw tweak PLAN drop`.

### See a level in 3D

The level viewer opens a plan or the GLB that `gw level` wrote. You fly through it and walk it in the game renderer. A plan is compiled each time it opens, and R reloads it after an edit, keeping your place.

```sh
cargo build --locked --release --manifest-path tools/world-viewer/Cargo.toml --bin level
tools/world-viewer/target/release/level tools/world-viewer/src/bin/level/two-storey.json
```

| Key | Action |
| --- | --- |
| WASD, mouse drag or arrows | Move and look. Flying, WASD stays level with the ground whatever the tilt |
| Q and E | Fly down and up. Shift is faster and the wheel sets the flying speed |
| F | Walk at player height on the floor below, or fly again |
| T | Toggle the player's lantern in lit views (on by default when walking) |
| X | Cycle placed effects: all, flames and fall sheets, or off |
| C, then `[` and `]` | Cut away everything above a height, and lower or raise the cut |
| R, Home and H | Reload the file, return to the start and toggle the help |

Without terrain, walking uses the level's own collision boxes. You stand on the highest box top under you. You climb ledges up to 0.55 m, fall into pits and stop at walls and at the level's edge. Stacked floors work, so a gallery over a hall is walked at either height. The start is the eye above the first `spawn` marker (its `turn` and `yaw` face the player), else the first `entry:` marker, else a view from above. `--at X,Y,Z,YAW,PITCH` sets the start in metres and degrees, with yaw 0 looking toward −Z and 90 toward +X. `--walk` starts on the floor. `--cut HEIGHT` starts with the level cut at a height, as C does. Box plans normally draw models within 40 m. Terrain plans use [model ranges](#terrain-detail-model-range-and-landmarks). M or `--all-models` draws every one. L or `--lit` lights the level by the plan's lights, ambient and fog, under a roof with no sky or sun, in place of the flat working light; the 64 lights nearest the eye are shaded each frame. K or `--shadows` lets the two nearest cast shadows, which costs 15 to 35 ms a frame on a laptop's integrated GPU. T or `--lantern` carries the player's lantern in lit views (on by default when walking, and in Design Mode Walk; free-camera Place has no lantern), using the plan's `"lantern"` key or its defaults (`colour [1.0, 0.72, 0.42]`, `strength 10`, `reach 8`, `height 1.4`, `flicker 0.05`, `shadow true`) — use it to light a dark place rather than raising the rooms' air. V hides every ceiling at once, at any depth, and `--no-ceilings` starts that way: a ceiling is an `add`, `add_outline` or `add_sections` painted with a palette entry whose name starts with `ceiling`. The view builds the plan again without those adds, so the walls under them keep their tops; walking and the reach check still meet the ceilings. `--column X,Z` opens no window and prints every box over a point, lowest first, with the part that placed it and the clear height between boxes, then the models whose boxes come within 3 m, to find what blocks a walk. A plan's models are drawn at their markers with their painted textures; solid ones block walking and the reach check, which leaves model markers out of its list. R reloads them with the plan. `--record DIR --frames 1` writes the start view as a PNG without a window (add `--lantern` with `--lit` to light it from the player's lantern). `--reach` opens no window. It floods the level from the `spawn` marker by the same walking rules and prints the walkable regions. For a plan, each top-level `place` step with a `room` marker is a room, reached where a player stands on its own floor, inside its walls and below their tops. A room the spawn misses starts a region from its floor. It names other markers by the part that placed them, lists markers with no spot to stand within 1 m or with their floor well below them, and for each room not reached gives the nearest point that is. `--tour DIR [--views N] [--doors] [--rooms ID[,ID...]] [--eyes FILE] [--lit] [--lantern] [--size WxH]` opens no window, builds the plan once, and renders a tour of every room reached on foot from the start (`DIR` must not exist or be empty; `--views` defaults to 3, 1 to 12; `--size` defaults to `1280x800`; `--lit` draws by the plan's lights and room air with shadows off, ceilings shown and no cut; `--lantern` adds the player's lantern at each eye with the same offsets as Walk, recording `"lantern": true` at the top of `tour.json`). Walkable points belong to the room whose own floor box top they stand on (preferring rooms over joins, then smaller footprint area), so overlapping room boxes never steal views or doorways. Rooms are ordered by walking route length from the start; each room gets `N` views spread across its own standable floor (`ROOM-1.png`, …) looking across the room at −5° pitch. Candidate eyes must keep 0.45 m clear of both the block-out and rigid models in all 26 directions and must not sit inside a model; a 16 × 10 grid of two-sided camera rays measures `open` (the share travelling further than 1.5 m), and a view with `open < 0.5` is retaken at ±45°, ±90° and further spread spots until a clear, non-blind pose is found, else the most open pose is kept and marked `"blind": true`. The same plan gives the same eyes on every run, so a tour taken again after a fix compares view for view. `--doors` frames each doorway (`door-A-B.png`, A nearer the start): for a join part, the eye stands in A on the line through the join's footprint centre from its A-side to its B-side boundary steps, backed off up to 1.5 m, facing toward B with `"join"` naming the join, and `"through"` saying whether a walk that keeps to the join's own floor gets from A's side to B's, with `"through_m"` the metres it got along the join's line (the whole crossing when it gets there; `tour.md` writes NO WAY THROUGH beside a door that fails, which `--reach` cannot catch when both rooms are reached another way); direct room-room contacts without a join keep the middle-step method, and joins no longer make room-join pairs of their own. `--rooms ID[,ID...]` limits the tour to the named rooms and any doorways touching them. `--eyes FILE` retakes pictures from the exact eyes in an earlier `tour.json` or a JSON array of `{"file": "...", "at": "X,Y,Z,YAW,PITCH"}` (or five-number `at`; other fields are ignored, so views copied whole from a `tour.json` work as they stand), without clearance retakes or back-off, filing `door-*` under doors and other eyes under their own-floor room (still filtered by `--rooms` when given). It writes `DIR/tour.json` — routes with straight runs collapsed, room air, room `facts` (`floor`, `ceiling`, `open` sky share, `size`, walkable `area`, block-out `surfaces` shares within 1 m horizontally, and `water`, which is true when any such face uses a palette name containing `water`, since the engine has no other idea of water), camera poses, `--at`, `open`/`blind`, `median` (median Rec. 709 luma of the saved sRGB picture, 0 to 1, two decimals), and a `seen` list per picture tested against the block-out and rigid models (each model ignores its own triangles, and markers get a 0.3 m allowance so a light inside its lamp model stays visible; a room's own `room` marker is omitted) — and `DIR/tour.md` for reading by hand (printing each picture's `median` beside its line). The [sample plan](../tools/world-viewer/src/bin/level/two-storey.json) has a stair to a gallery, a doorway and a pit. The [tests](../tools/world-viewer/src/bin/level/main.rs) walk all three.

### Drawing performance

The viewer draws lighter versions of models from a distance. Models change to coarser versions as described above; `level --keep-versions DIR` keeps those in a folder for the next start. Creatures beyond 20 m are posed every second frame, and beyond 40 m every fourth, at 800 pixels high and scaled like model distances; a creature out of view is not posed at all. On box plans, ordinary props and creatures past their last version are left out below 4 pixels across, and their lights stay. `level --full-detail` draws the originals except for landmarks, and `--cull-pixels N` sets the size limit, 0 for none. Design Mode draws the same way; `GW_DESIGN_DETAIL=full` draws its pictures at full detail.

The viewer groups level triangles and models into 8 m cells and draws only the cells in view. After the depth pass it tests each visible box against the scene, so later frames can skip opaque geometry and models hidden behind walls more than 12 m from the eye. Use `level --no-cull` to turn off both cell tests for comparison. A cell newly uncovered can come in a frame or two late; a jump of more than 4 m or a turn of more than 60° starts afresh and draws everything in view. In the Old Mill (354k level triangles, about 1,700 models) on the laptop's GPU at 1280×800, lit, it took 10 to 17 ms off a frame: Sorting Floor 69.5 to 52.4 ms, Weir Rock 88.4 to 73.2, a passage 47.2 to 36.7, drawing 1k to 70k of the level's triangles instead of all of them. The pictures are the same with and without it. For measuring, `GW_RECORD_SIZE=WxH` sets the size of `--record` and `--benchmark` frames, and `GW_SHADER_DIR=DIR` reads the landscape shaders from DIR instead of the built-in copies.

### Use the runtime API

```rust
use gw_assets::blockout::{Level, Plan};

let plan: Plan = serde_json::from_slice(source_json)?;
let level = plan.build().map_err(anyhow::Error::msg)?;
let bytes = level.glb().map_err(anyhow::Error::msg)?;
let loaded = Level::from_glb(&bytes).map_err(anyhow::Error::msg)?;
assert_eq!(loaded, level);
```

Use `mesh` and `uv` for rendering, `solids` for collision and `markers` for game objects. The GLB contains vertex colours, face normals and UVs. It stores the gameplay data under `extras.gamewright` in the root document. Load trusted output from the compiler. External tools can strip the extras or change the geometry without updating the boxes. Rebuild from the level file after layout changes.

## Import an art asset

For glTF and GLB use the existing `gw bundle ROOT MODEL.gltf NEW.glb` path. For trusted Blender, FBX, Collada and Wavefront OBJ sources, run the offline converter with Blender on PATH or set `GW_BLENDER` to its executable.

```sh
cargo build --locked -p gw
cargo run --locked -- import "Tide wheel.blend" wheel.glb
cargo run --locked -- inspect wheel.glb
```

The [import command](../crates/gw/src/import.rs) starts Blender in the background with factory settings and automatic script execution disabled. The [conversion script](../crates/gw/src/import_model.py) uses the selected installation's importers and glTF exporter. Use trusted local projects, as Blender can follow external scene references. Keep MTL files and images with the source until conversion. The command validates the GLB with the rigid importer before publishing it to a new path. The destination filesystem must support hard links.

The report gives bounds, triangle count, byte count and the material and texture counts used by the painted renderer. Plain diffuse colours can be baked into the vertices. Inspect the result under the intended lighting. Our Blender 4.2.23 LTS run produced 6,792 triangles for each of the four astrolabe conversions, with bounds matching within 0.1 mm. The Blender and FBX versions retained glowing surfaces. The OBJ and Collada versions lost the glow. Blender builds differ in available importers, particularly for Collada. The checks cover rigid models. Qualify animation clips, rigs and custom shaders separately.

To regenerate the [astrolabe](../tools/tide_relic.py), choose a fresh directory and run the following with Blender 4.2 on PATH.

```sh
blender -b --factory-startup --disable-autoexec --python-exit-code 1 --python tools/tide_relic.py -- art
cargo run --locked -- import "art/Tide wheel.blend" new-wheel.glb
```

## Verification

```sh
cargo test --locked -p gw-assets
cargo build --locked -p gw
python3 -B tools/test_model_import.py -v
python3 -B tools/check-engine.py --only level
cargo test --locked --release --manifest-path tools/world-viewer/Cargo.toml --bin level
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example tide -- \
  --record vault-frames --trace vault.jsonl --frames 540 --fps 30
```

The Blender test reports a skip when the executable is unavailable. The [level checks](../crates/assets/src/blockout/tests.rs) compare exposed faces and collision occupancy with a reference solid, test nested rotations, round-trip GLB bindings and reject malformed plans. The engine check exercises the level and bundle commands, plays the route and saves five frames in visual history.

The finished vault has 38,524 occupied cells, 3,016 triangles before props and decorative geometry, 173 collision boxes and 48 markers. The Linux Vulkan recording picked up the three astrolabes on frames 79, 224 and 364 and reached the exit on frame 446. The recording uses a fixed time step. Its playback rate is independent of rendering speed.

On 15 December 2026 the Linux Vulkan and OpenGL runs reached the same final state. The five vault captures matched on repeat Vulkan runs. A separate X11 software-rendered window accepted movement, turning, reset and quit. A fresh SDK extraction built the CLI and the example, passed both interchange tests and completed the recorded walk.
