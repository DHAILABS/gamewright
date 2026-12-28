# Shared Cinema materials

Use the [19-slot material package](../examples/materialx/surfaces.json) to start a scene without writing WGSL. Keep only the materials you need in `slots`. Names in that array determine vertex material IDs from zero. Unused parent materials can stay in the library. The starter uses `frame.parameters[0]` for corrosion and `frame.parameters[1]` for the wax coating. Set both to one for full coverage of their masks. Both default to zero.

## Author and inspect

```sh
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --bin shader
shader=tools/world-viewer/target/debug/shader
src=examples/materialx/surfaces.json
mkdir -p captures/shaders
"$shader" package "$src" --gpu --cache captures/shaders --plan captures/shaders/full.json
"$shader" package "$src" --quality economy --plan captures/shaders/economy.json
```

The JSON report contains the slot order, graph outputs, pins, operation counts, maps, RGBA8 storage, highest per-slot noise and texture cost, draw count and shader size. These are static graph costs. Lighting, overdraw, shadows and post-processing add work. The GPU option compiles native pipelines on the selected adapter. The plan file contains WGSL and reflected bindings. Texture bytes stay in their original files.

A minimal package can inherit a base and add a live mask.

```json
{
  "graphs": {
    "paint": {"nodes": {"s": {"op":"gltf_pbr","type":"surfaceshader","base_color":[0.1,0.18,0.6]}}},
    "metal": {"nodes": {"s": {"op":"gltf_pbr","type":"surfaceshader","metallic":1,"roughness":0.32}}},
    "wear": {"nodes": {"mask": {"op":"image","type":"float","file":"chips.png"}}}
  },
  "materials": {
    "clean": {"base":{"graph":"paint"}},
    "damaged": {"extends":"clean","layers":[
      {"surface":{"graph":"metal"},"mask":{"graph":"wear"},"signal":0,"blend":"mix"}
    ]}
  },
  "slots":["clean","damaged"]
}
```

Supply `chips.png` in the package directory. Set `frame.parameters[0]` between zero and one to reveal the metal. A missing image, invalid layer or unknown pin fails with context. The [included starter](../examples/materialx/surfaces.json) has no image dependencies.

- A graph can be inline JSON, a relative path to a JSON or MaterialX file, or an object such as `{"source":"library/looks.mtlx","material":"Steel"}`. In the last form the importer selects one material from a document. Paths are relative to the package and external references must stay inside it.
- A material can have a `base`, `layers`, `model`, `medium` and `optics`. A child inherits objects recursively. Arrays replace their parents and null removes an inherited property. Inheritance allows 16 levels, including the leaf. A missing base uses a white dielectric.
- A graph call accepts `graph`, `constants` and `signals`. For instance, `{"graph":"metal","constants":{"gw_polish":0.32}}` fixes a pin at compile time. Use `"signals":{"gw_polish":2}` instead to read channel 2 of `Frame::parameters`. Available pins are the graph's four scalar `gw_` constants. Avoid binding the same pin twice.
- Each layer has a `surface` call and an optional `mask` call. The red channel drives coverage. Scalar masks work directly. The optional `invert`, `amount` and `signal` adjust mask polarity, scale and live strength. The top surface's opacity also gates blending.
- `mix` interpolates the material properties and squared roughness. `height` thresholds the mask around 0.5 with a tunable `transition` width. `coat` adds a dielectric interface with its own normal, roughness, tint and index of refraction. `detail` reorients normals and modulates pigment and occlusion.
- Each package accepts up to 64 graphs, 256 slots, eight layers above a base and 12 distinct texture and color-space pairs. A slot can request at most 96 image reads and 256 noise evaluations across calls. A single graph retains the limits of 256 nodes, 32 reads and 128 noise evaluations. The linked program limit is 4,096 reachable nodes. The separate Landscape and preview paths have smaller budgets.

## Bind and edit

```rust
use std::path::Path;
use world_viewer::{cinema::{Frame, History, PipelineCache, Recipe, Scene}, materialx::Quality};

let root = Path::new("assets/courtyard");
let file = root.join("surfaces.json");
let (plan, report) = Recipe::load(&file)?.compile(Quality::Full)?;
let mut cache = PipelineCache::persistent(renderer.device());
let mut scene = Scene::new(&renderer, &mut cache, &plan, root)?;
let mut history = History::default();
let mut frame = Frame::default();
frame.parameters[0] = 0.85;
frame.parameters[1] = 1.;
frame.environment.fog_density = 0.026;
frame.environment.cloud_cover = 0.52;
frame.environment.contact_length = 0.18;
frame.set_lens(50., 24., 2.8, 6., 16. / 9., [0.03, 500.]);
```

Supply the camera view, sun matrix, time and joint poses each frame. [The vertex format and submission sequence](LOWLINE.md#use-the-renderer-from-a-game) are shared with the custom path. Material IDs must be whole numbers in range. A triangle should use one slot. Use UV.y for plant bend weight. The third material control is soil coverage.

For a native structural edit, call `scene.reload(&cache, file, Quality::Full)?` and keep the returned `Pending`. Poll `pending.poll(&mut scene, &mut history)` once per frame. `Ok(None)` continues the current scene. `Ok(Some(report))` installs all new bindings and clears temporal history. On error, keep rendering the current scene and discard that request. Only the latest requested generation may install. The worker recompiles graphs and pipelines and uploads maps while retaining resident geometry. A game can trigger reload from its own file watcher. Pin changes need no worker.

A cache shares four recent pipeline sets per device. Call `cache.save(dir, &renderer.info)` after warming to persist driver data where supported. Restoring requires the caller to guarantee that the bytes came unchanged from its own trusted cache. The renderer never reads arbitrary driver binaries from asset packages. In WebGPU, [the executor](../tools/world-viewer/src/cinema/web.js) warms the generated plans asynchronously. Regenerate the plan, executor and frame producer together after a layout change.

## Add game effects to a material package

A trusted game module can use the material compiler, optics, pass layout and light model while supplying its own WGSL. [Lowline II](LOWLINE2.md) uses this path for the welding arcs, mechanical eyes and instrument displays. Start with [STANDARD_EFFECTS](../tools/world-viewer/src/cinema/standard_fx.wgsl) and adapt the five functions. Keep the shader source in game code. The JSON recipe stays data-only.

```rust
let effects = include_str!("vesper.wgsl");
let (plan, report) = recipe.compile_with_effects(Quality::Full, effects)?;
let web = recipe.web_bundle_with_effects(root, effects)?;
let pending = scene.reload_with_effects(&cache, file, Quality::Full, effects)?;
```

`deform` receives the sample time and actor for both present and previous geometry. `illuminate` returns linear RGB and the temporal reaction or diffusion signal. Call `stock_deform` and `stock_illuminate` for ordinary surfaces. `emit` and `opacity` generate and shade the requested sprite count. `grade` combines the resolved image and bloom. If a hook samples a graph image by slot, check the map order in `report.maps` before using the plan. The [Vesper module](../games/lowline2/vesper.wgsl) expects the wear texture first.

Use the same module when reloading or exporting. The plain methods select the standard module. Invalid WGSL leaves the last installed scene active. The browser bundle includes the custom code in both quality tiers.

## Ship a WebGPU scene

Put the game's `vertices.bin`, `indices.bin` and material package together in the scene directory. A single command validates geometry, builds both quality tiers and packs each referenced image once. No GPU is required to export.

```sh
mkdir -p dist
"$shader" package assets/courtyard/surfaces.json --web dist/courtyard.bin
cp tools/world-viewer/src/cinema/web.js dist/cinema.js
```

Serve these files over HTTPS or localhost. Enable transport compression for the binary because it includes raw RGBA8 and WGSL. Only load trusted bundles generated by the game build. The game supplies a canvas and frame data from `History::encode` through its own simulation.

```js
import { cinema, unpackCinema } from './cinema.js'

const response = await fetch('./courtyard.bin')
if (!response.ok) throw Error(response.statusText)
const { files, uniformBytes } = unpackCinema(await response.arrayBuffer())
const start = await cinema(canvas, files, 'auto', uniformBytes, console.error)
const scene = await start(firstFrame)
// Send each subsequent frame as a Uint8Array of exactly uniformBytes bytes.
await scene.render(nextFrame)
// Release the scene's render targets when the game leaves the level.
scene.dispose()
```

The automatic setting times warm frames, reducing quality or resolution as needed. Use `'full'` or `'economy'` to force a tier. The current executor targets 16:9. Resize the displayed canvas with CSS while keeping that aspect ratio.

## Light, characters and liquids

| Control | Behavior |
|---|---|
| `model` | `standard`, `ground`, `foliage`, `skin`, `eye`, `hair`, `fur`, `cloth`, `enamel`. The standard path also accepts the existing per-vertex response ID. |
| `Environment` | Sun direction and intensity, sky, height fog, cloud coverage, wind, water level, underwater absorption, exposure in stops, shutter in seconds, vignette and bloom. Set the light projection consistently with the sun. |
| `ProbeVolume` | Supply up to eight centers and radii and a Landscape `BakeScene`. Call `update(level, &frame, budget, bounces, blend)`, then `apply(&mut frame.environment)`. Budget counts probes per update. Each uses 256 directions, sun visibility, emissive triangles, current local lamps and up to four diffuse bounces. |
| `medium` | `air` uses the opaque or cutout path. Choose `glass`, `lake`, `ocean`, `river`, `waterfall`, `water`, `milk`, `wine` or `ice` for depth-tested transmission. |
| `optics` | Set RGB `absorption` per metre, linear `scatter`, `ior`, `thickness` in metres, wave amplitude `waves`, animation `speed`, `foam` and horizontal `flow`. Zero thickness uses opaque depth. The open-water presets displace vertices and derive normals from the same wave field. |
| `Frame::set_lens` | Focal length and sensor height in millimetres, f-number, focus distance in metres, viewport aspect and clipping range in metres. Returns false on invalid inputs. |
| `frame.environment.view` | `Shaded`, `Motion`, `Depth`, `Reaction`, `Diffusion`, `PlanarReflection`, `LinearColor`, `Bloom`. Use Reaction to identify pixels with reduced history weight. |

The refractive subpass samples an immutable opaque color and depth snapshot and writes the nearest transparent surface. One plane supplies reflections at `water_level`. Full quality also traces reflected rays against visible depth and falls back to probes and sky. Only the nearest dielectric is resolved. Stacked panes, nested liquid boundaries and off-screen detail remain approximate. The open-water models need subdivided meshes and authored shore geometry. Underwater mode is explicit. The shader does not solve fluid dynamics.

Skin uses wrapped transmission and depth-gated screen-space diffusion. The red channel spreads farther than blue. `skin_radius` defaults to five millimetres. Hair graphs support pigment absorption and approximate three directional scattering lobes. Provide the curve direction in the same space as the normal. These models require appropriate geometry and textures.

For a moving occluder, call `level.refit(&[(face_id, moved_triangle)])` before the next probe update. Use the original triangle indices passed to `BakeScene::new`. Batch all triangles of a door, vehicle or other moving object in the same call. Invalid batches leave the previous geometry in place. Only the affected leaves and their ancestors change. Rebuild for added or removed triangles. A large displacement can also make rebuilding worthwhile. Games choose which geometry contributes to probes and when to refresh them.

## Measure a game route

Write consecutive `History::encode` outputs as little-endian floats, starting on a camera cut. Keep the producer and renderer at the same revision. Use the recorded viewport dimensions. The game package directory must contain the matching `vertices.bin`, `indices.bin` and textures.

```sh
"$shader" profile assets/courtyard/surfaces.json --frames captures/poses.bin --width 1280 --height 720 --fps 60
python3 tools/check_cinema.py --web
```

The profiler warms each tier, then measures seven GPU intervals. Refraction is part of opaque timing. It reports median, p95, p99 and over-budget frames. The recommendation requires 15% headroom at p95. A null recommendation means neither tier fits. Timestamp queries are required for the CLI profile. CPU simulation, presentation and encoding are excluded.

[The portable test](../tools/check_cinema.py) generates two opaque quads and a refractive quad. [Recorded Vulkan timings](cinema-results.json) cover 120 frames per tier. This is a regression workload. Use a recorded game route for shipping decisions. Browser pixel checks need Chrome, Playwright and Pillow. They check the bundle reader, a foreground occluder using the twelfth texture binding, absorption and a visible strip for each of the 19 presets in both tiers.

Run the native checks with `cargo test --locked --manifest-path tools/world-viewer/Cargo.toml --lib cinema` and `cargo test --locked -p gw-spatial`.
