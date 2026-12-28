# Lowline

[Watch the 40-second film](https://gamewright.app/media/lowline.mp4) · [Compare the walks](media/lowline-walk.mp4) · [Game and asset recipes](../games/lowline/) · [Renderer](../tools/world-viewer/src/cinema/) · [GPU measurements](lowline-results.json)

![Rain and reflected neon at the mouth of the night market](media/lowline-market.jpg)

The east gate has lost power. Walk through the market, restore the three relays at 7, 17 and 28 metres, then cross the lane beyond the last shutter. The live game and the recorded route use the same fixed-step Rust simulation and compiled shaders. The film follows a programmed camera route with cuts. Players can stop to inspect the equipment or move the camera around the courier.

| Input | Action |
|---|---|
| W A S D or up and down | Walk |
| Left and right arrows | Turn |
| E or Restore relay | Reactivate the next nearby relay |
| C or Orbit | Switch between a close-up and the follow camera |
| Drag and scroll | Orbit and change distance |
| H | Toggle the controls for a clean shot |
| Rain or Snow | Change the weather over four seconds |
| Escape | Return to the title screen |

Touch controls provide movement, turning, orbit and the relay action. The game is one street with constrained movement. The umbrellas use wind animation. There is no traffic or crowd simulation.

## The six rendering areas

| Area | Reusable implementation | What the scene tests |
|---|---|---|
| Materials | [MaterialX library](../tools/world-viewer/src/materialx/library.rs), [stock passes](../tools/world-viewer/src/cinema/stock.rs), resource reflection and cached native pipelines | The vertex, surface, volume, particle and post stages share six graphs and two images. A second GPU fixture uses the stock passes without game shader code. |
| Characters | [Four-weight skinning](../tools/world-viewer/src/cinema/geometry.wgsl), warm skin transmission, iris shading, hair and fur highlights, woven fabric and enamel in [materials.wgsl](../tools/world-viewer/src/cinema/materials.wgsl) | Animated high-detail Meshwright person with rain shell, boots, pack, trimmed hood, wet hair and facial implants. The mouth stays closed during the film. |
| Temporal rendering | [Pose history](../crates/spatial/src/cinema.rs), previous vertex deformation, jitter, motion and depth buffers, history clipping, lower-resolution reconstruction, motion blur and lens blur in [resolve.wgsl](../tools/world-viewer/src/cinema/resolve.wgsl) | The camera cuts between a walking courier, close-up steam and a banking taxi. Depth rejection and resets limit trails. Transparent weather uses depth fades and reduced history weight. |
| Weather | Layer mixing, surface deposits, oriented fading tracks, ripple normals and contact bending | Rain becomes snow, boot prints clear deposits, plants move, metal darkens, rusty patches break up the reflections. Surface masks and timed tracks approximate accumulation. There is no fluid or terrain deformation solver. |
| Lighting | Filtered directional shadow map, mirrored geometry, local illumination, light shafts, fog cones, short-range screen-space occlusion and indirect light | The taxi headlamps cross steaming machinery and shutters. Puddles see the underside of the train. Chrome uses an analytic environment. Off-screen bounce and local light occlusion remain limited. |
| Scalability | [Shared pass plan](../tools/world-viewer/src/cinema/mod.rs), native timestamp queries, [browser pipeline warmup](../tools/world-viewer/src/cinema/web.js), quality variants | Full renders at output size. Economy shades at 70% per axis, drops the expensive light gather and lens blur, and reduces shadow, reflection and weather costs. The browser picks a tier at startup. |

The pass family is opt-in. Landscape and Solstice retain their original renderers. Advanced skin and fibre responses are real-time approximations. The original build used a fixed palette and light array, one resident scene and an in-memory pipeline cache. Particle velocity history and validation on other GPUs remain open.

![Courier portrait in the market](media/lowline-courier.jpg)

## Use the renderer from a game

The [shared material package](SURFACES.md) adds data-driven material layers, optics, diagnostic views and pipeline persistence to the renderer. The measurements and limits above describe the original Lowline build.

For standard opaque and masked surfaces, use `world_viewer::cinema::compile_surfaces`. It creates the shadow, reflection, depth, surface, weather, temporal, bloom and output stages. One material can have several instances. Pins retain authored defaults unless explicitly overridden.

```rust
use world_viewer::cinema::{Instance, compile_surfaces};
use world_viewer::materialx::{Library, Quality};

let source = r#"{"nodes":{
  "gw_rough":{"op":"constant","type":"float","value":0.45},
  "plate":{"op":"gltf_pbr","type":"surfaceshader",
           "base_color":[0.46,0.48,0.50],"metallic":0.93,"roughness":"@gw_rough"}
}}"#;
let mut polished = Instance::new(source);
polished.constants = &[("gw_rough", 0.1)];
let mut animated = Instance::new(source);
animated.signals = &[("gw_rough", 0)];
let plan = compile_surfaces(&mut Library::default(), &[polished, animated],
                            Quality::Full, 5000)?;
```

- Use a `PipelineCache` per device. Pass the plan, cache, renderer and directory to `Scene::new`. Rebuild sized attachments after a resize. Store one `History` per viewport. Set view, projection, directional light projection, time, joints and lights on `Frame`. In the example above, `frame.parameters[0]` drives the second instance. Call `history.encode(&frame, camera_id, [width, height])` for each submitted frame, then `Scene::encode`. Change camera ID on cuts.
- Store little-endian triangle indices as u32 in `indices.bin`. Each 68-byte record in `vertices.bin` consists of position (three floats), normal (three), UV (two), linear tint (three), controls (four), four joint bytes and four normalized weight bytes summing to 255. Use joint zero with weight 255 for static geometry and an identity transform. The palette has 96 transforms. There are 16 local lights and 16 active footprints.
- In the stock passes, the first control selects the material instance. The second selects the shading response. Values 5 and 7 give wet ground and foliage. Values 10 through 15 select skin, eye, hair, fur, cloth and enamel. The third control sets soil coverage. Foliage uses UV.y for bend weight. Image files resolve under the supplied scene directory.
- For custom pass behavior use `cinema::compile`. [Lowline's hooks](../games/lowline/district.wgsl) supply the specific light boxes, mechanical jets, rain, window grid, flying vehicle and color grade. [The example](../tools/world-viewer/examples/lowline.rs) shows how to pair the plan with the renderer and timestamp queries.

![Steam escaping from the flange between corroded pipe sections](media/lowline-steam.jpg)

## Reproduce the assets and route

The cook used Meshwright revision `9fc5ca970dc5de255713d7e27a644a841d77ec60` from the studio checkout. The Python wrapper and extension must match. The following Linux recipe stages the extension in the cook directory. The input scripts require NumPy, Pillow, DejaVu Sans Bold and Noto Sans CJK Bold. The generated GLBs, raw audio and intermediate captures stay in the ignored captures folder.

```sh
mw=path/to/meshwright
uv venv captures/lowline-env --python 3.12
export PYTHON="$PWD/captures/lowline-env/bin/python"
uv pip install --python "$PYTHON" numpy pillow playwright
export PYTHONPATH="$PWD/captures/lowline-env/mw"
mkdir -p "$PYTHONPATH"
(cd "$mw" && cargo build --release --locked -p meshwright-py --features pyo3/extension-module)
cp -r "$mw/python/meshwright" "$PYTHONPATH/"
cp "$mw/target/release/lib_core.so" "$PYTHONPATH/meshwright/_core.abi3.so"
games/lowline/cook.sh
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example lowline
viewer=tools/world-viewer/target/debug/examples/lowline
"$viewer" --shots 0,4,7.5,11,16,22,29,37
"$viewer" --manual --portrait --dest captures/lowline/portrait --shots 3,12
"$viewer" --snow --quality economy --dest captures/lowline/snow --shots 3,12
games/lowline/bench.sh
```

[The courier recipe](../games/lowline/courier.py) uses `mw.person` with a high-detail body, garment binding and layered fit. [The motion cook](../games/lowline/motion.py) samples the walk and idle clips into 32 poses each. The engine interpolates the 56-joint rig, applies the inverse rest translations and retains the previous pose. The rain shell fit report covered 784 points across 38 sampled poses and found zero inside the body. It measures this garment before runtime detail and deformation. A second cook produced byte-identical vertex, index, motion, sign and weather files. The full scene contains 293,586 triangles. [The taxi](../games/lowline/taxi.py) and [pump](../games/lowline/foundry.py) are also Meshwright recipes. The street kit, hair strands and set dressing use procedural geometry in the scene cook.

![Lowline taxi banking above wet pavement](media/lowline-taxi.jpg)

## Courier movement

[Watch the 12-second comparison](media/lowline-walk.mp4). The original clip carried the wide bind stance into the walk. In the revised run the boot centers are about 16 cm apart on a straight path at full speed. [Stride](../games/lowline/src/stride.rs) keeps the support boot planted in world coordinates while the body turns. Each boot rolls around the heel and toe of the rigid sole. The leg solver uses the actual thigh and shin lengths. When the courier comes to rest, the next movement begins at toe-off. The motion cook adjusts weight transfer, counter-rotation of the shoulders, arm swing and finger curl on the Meshwright source. The courier also glances at the nearest unpowered relay.

Run `cargo test --locked --manifest-path games/lowline/Cargo.toml -- --include-ignored` after the cook. The tests check the support pivot during a curved walk and sample boot clearance, leg length and vertical head movement at all 2,400 ticks of the route. These tests cover this particular rig and flat street. Uneven terrain, stair climbing and a general retargeting system remain outside this sample.

## Sound and packaging

The film and game feature **Neon Shadows** and effects by Cyberwave Orchestra. The scene mixes night storm, alley and rain beds, concrete footsteps, machinery, flyby sounds, electrical cues, steam releases and a moving metal gate. Both mixes take footfall events from the same simulated heel strikes as the ground impressions. The renderer recorded 54 contacts for the 40-second route. The interactive client also triggers cues on relay activation.

The recordings aren't in this repository. [mix.py](../games/lowline/mix.py) shows how the cues are placed and expects your own Ogg files in `captures/lowline/sound`. The silent renderer and the tests work without them.

```sh
games/lowline/film.sh
rustup target add wasm32-unknown-unknown
"$PYTHON" games/lowline/package.py captures/lowline/web
python3 -m http.server 8152 --bind 127.0.0.1 --directory captures/lowline/web
```

Open the local server in Chrome. With Playwright and Chrome installed, run `"$PYTHON" games/lowline/check_browser.py http://127.0.0.1:8152/` in a second shell. The check exercises the movie, both launch modes, orbit, zoom, HUD, weather, mute and the entire route. The video plays without WebGPU.

## Frame budget

AMD Radeon 680M, Linux Vulkan, offscreen. The values sum seven GPU timestamp intervals. They exclude CPU simulation, readback, encoding and display presentation. The 40-second route was sampled at 60, 30 and 15 Hz for the first three runs. The final row is a 30 Hz fixed-step film capture with competing work on the host. The capture frequency is independent of real-time playback.

| Quality and output | Frames | Median GPU ms | p95 GPU ms | Frames over 16.67 ms |
|---|---:|---:|---:|---:|
| Economy 960 × 540 | 2,400 | 6.64 | 8.46 | 44 |
| Economy 1280 × 720 | 1,200 | 9.47 | 12.63 | 0 |
| Full 1280 × 720 | 600 | 21.10 | 24.65 | 598 |
| Full 1920 × 1080 during capture | 1,200 | 48.19 | 66.69 | 1,200 |

Auto selected 1280 × 720 Economy in the final Chrome playthrough on this machine. Timings vary with host load. An earlier build under heavier load selected 960 × 540, with a 19.42 ms native p95 at 720p Economy. The full renderer still needs optimization for a 60 FPS target. [Per-pass data](lowline-results.json) identifies opaque lighting as the largest cost.
