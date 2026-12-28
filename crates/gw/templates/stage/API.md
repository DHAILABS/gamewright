# Gamewright desktop API

Search locally with `gw api camera`, `gw api text baseline` or `gw api --json mouse`. Search matches every word within a section. Run `gw api` for this whole guide. The Rust examples use the imports in the generated projects.

## Install from source and move a project

With Rust and Cargo 1.95 or newer, Python 3.11+ and Git available, run these commands in the Gamewright checkout.

```sh
cargo run --locked -p gw -- install
gw doctor
```

The launcher goes in `~/.cargo/bin`. Include that directory in PATH. The installer copies a versioned runtime and the CLI to `~/.gamewright/local`. It leaves other launchers alone. Rerun the Cargo command to install a new revision. The installed `gw install` checks the existing installation. Compiling a game still requires Rust and its dependencies.

Each starter has its own Cargo workspace. New projects select the installed stable channel with rust-toolchain.toml and declare the minimum compiler in Cargo.toml. Run `rustup update stable` if `gw doctor` reports an older compiler. Commit rust-toolchain.toml, Cargo.toml, Cargo.lock, gamewright.json, source, assets and routes. Ignore `.gw/` and `target/`. The generated paths use a local `.gw/engine` link excluded from the [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html). On Windows, allow directory symlinks in Developer Mode.

After cloning, `gw check` and `gw run` restore a missing link. Run `gw bind` before invoking Cargo directly, to opt into an updated SDK, or to migrate the absolute dependency paths emitted by older starters. A fresh clone uses the current SDK. Existing links keep their revision until you rebind. When running the CLI from a source checkout the link targets that checkout. Use the installed launcher for an independent copy.

## Search Rust signatures and methods

The guide is built into every CLI. For a full offline symbol index, include `--docs` when installing from source with `cargo run --locked -p gw -- install --docs`. This uses rustdoc and the local dependency cache. The build takes longer and includes a searchable API.html in the installed SDK. Use `gw doctor` to find its root.

```sh
gw api --symbols Rig zoom_at
gw api --symbols --json Overlay label
gw api --symbols gw_assets rigid
```

Symbol search matches words in the public Rust path. A query such as `gw api --symbols Batch place` lists the individual signatures. Use the guide for examples and units.

## Starter commands and controls

Pick one command and a new directory. Each starter includes its own controls, observations and repeatable route.

```sh
gw new --empty-3d sandbox
gw new --top-down tactics
gw new --isometric village
gw new --third-person chase
gw new --tower-defense pass
gw new --windmill harbor
gw new --gameplay vault
```

In the four foundations, left click or tap to mark the ground, scroll to zoom and use Q or E to orbit. WASD moves the actor, or the camera on the empty stage. Right drag pans, or turns the chase camera. Escape exits. The existing `--3d` option starts the larger forest adventure. `--world` starts a data-driven world.

In Beacon Pass, click a circular pad to spend 40 gold on a tower. Click the tower again to upgrade for 30. Send the wave with Space or the button. Each kill earns 10. Protect three gates through two waves. Drag with the right button, zoom with the wheel and press Home to reset the view. R restarts.

## Game loop and fixed simulation

Implement `world_viewer::desktop::Game`. The host owns winit, presentation, resize, the 60 Hz clock and check mode. Set `const NAME: &'static str` and `type View` for per-device render resources. Return `anyhow::Result` from these methods except observe.

* `start() -> Result<Self>` initializes simulation state without a GPU.
* `tick(&mut self, input: &Input) -> Result<()>` advances once with `input.dt` in seconds. The first tick has `input.time == 0.0`. Keep game rules, timers, picking and randomness here. Seed random generators explicitly.
* `observe(&self) -> serde_json::Value` exposes testable state. Prefer integer units for cross-platform checks.
* `load(r: &mut Renderer, quality: Quality) -> Result<Self::View>` creates meshes, batches, textures and the stage once for rendering.
* The desktop runs loading on a worker. Both the game and its view must be `Send + 'static`. To report progress, override `load_with_progress(r: &mut Renderer, quality: Quality, p: &world_viewer::waiting::Progress) -> Result<Self::View>`. Call `p.title("Opening the valley")` and `p.step("Loading models")`. For a known count, call `p.total(models.len())` and `p.advance(1)` after each model. Each step resets the count. The default calls `load` while the waiting screen animates.
* `draw(&self, view: &mut Self::View, r: &mut Renderer, target: Option<&wgpu::Texture>) -> Result<()>` submits the scene and HUD. Pass target through. Multiple ticks may share a draw. A CPU check never calls load or draw.

```rust
fn main() -> anyhow::Result<()> { world_viewer::desktop::play::<Scene>() }
```

## Gameplay rewind, pause, and branching

Hold **Backspace** to travel backwards at twice game speed. Release it to play from that point. **F6** toggles pause and **F7** advances one tick while paused. Try a miss in `gw new --gameplay vault`, rewind to the start, then hold D for half a second. A recorded input route contains the choices you kept. Restarting a world, loading a save, or applying a hot reload starts a fresh history.

A `desktop::Game` can derive `serde::Serialize` and `serde::Deserialize` and add `world_viewer::checkpoint!();` in the trait implementation. Include timers, camera, random generator, inventory, ongoing actions and every value that can affect a later tick. Exclude GPU resources and audio devices. The host saves held input alongside the game. Implement `on_seek` to retire stale presentation effects and `suspended` to mute ongoing sound. Rewind cannot undo external writes, network traffic or already played audio. Keep these outside simulation ticks.

Use `desktop::Timeline::<MyGame>::new(true, MyGame::retention())?` for a programmable simulation. Call `advance(&frame)`, `rewind(180)`, `seek(tick)`, `fork()`, `edit(pointer,value)` and `status()`. The seek cursor is a completed tick. A new step or successful edit discards its future. Forks share immutable history payloads. Override `Game::retention` to change the default 1,800 ticks or 32 MiB payload limit. The first limit reached determines the available history. An oversized checkpoint clears earlier history and the window keeps playing. Set ticks to zero to opt out. Override `Game::transport` to reserve fewer keys.

Older games that implement only start, tick, observe, load and draw use deterministic replay from the beginning. Seeking cost grows with session length. The journal stops offering rewind when its memory or 100,000-block capacity runs out. Prefer native checkpoints for long games and any simulation with external state. Keep `Input::scripted` out of gameplay decisions.

## Physics, scenes, animation, sound, VFX and HUD in one game

The `--gameplay` starter enables the optional `gameplay` feature on world-viewer. Its complete example uses public `world_viewer::world::gameplay::{Rules, Runtime, Sim}` APIs. Supply a version 1 scene or version 2 composition in `Rules::SCENE`, a camera and a landscape with named `Assets`. Launch with `desktop::play::<Runtime<Vault>>()`. Simulation and route checks run without loading graphics. The runtime owns presentation, audio mixing, fixed updates, checkpoints and collision inspection.

* In `before`, read the current input and move scene platforms with `sim.world.set_local`. Use `sim.handle` for an instance and `sim.at` for a full node path. Store stable names or scene ObjectIds across restores.
* `Rules::clips` associates instance names with world timelines. Each tick advances players and emits named markers, then steps the 60 Hz rigid body solver. Add a `body` to a node. The engine supplies its path as solver id and applies the scene position, yaw and scale. Dynamic bodies drive their nodes. Fixed and platform bodies follow scene edits. Keep animation tracks on different nodes from dynamic bodies.
* In `after`, read `sim.contacts` and `sim.markers`. Use `sim.signal` for an animation transition and `sim.cue` for seeded particle bursts and one-shot clips. The last three seconds of cues, up to 1,024 events, rebuild visuals after a seek. Already played sounds stay silent. Ongoing scene emitters restart at the restored pose. `hud` receives the projected overlay.
* The generated `vault.json`, `seal.json`, `route.json` and `miss.json` demonstrate scene colliders, a moving platform, a dynamic sphere, event timing, a win and a loss. Use `gw record --video catch catch.mp4` to render the winning route with stereo game audio.

## Live MCP inspection and visual regression testing

In a trusted desktop project, launch `gw mcp --stage` for a headless stdio server or `gw mcp --live` to operate the actual window. Both build and run project code. The window starts paused. Only enable `--write` for in-memory gameplay edits approved by the game. Plain `gw mcp` remains the world data server. It does not execute a stage. Reserve stdout for the protocol and send game logs to stderr.

After MCP initialization, send `tools/call` requests with the following names and JSON arguments. The server returns structured results plus PNGs for camera and compare.

| Tool | Example arguments | Result |
| --- | --- | --- |
| scene | `{}` | Tick bounds, branch names, observations, diagnostics and live rendering budget |
| pause, resume | `{}` | Freeze or return control to the window |
| step | `{"ticks":30,"stick":[1,0]}` | Advance 1 to 3,600 ticks. Also accepts click, accept and ordered v2 events |
| trace | `{"tick":23}` | Inspect a retained tick without moving the cursor |
| rewind | `{"tick":0}` | Move the cursor within retained history |
| branch, restore, drop | `{"name":"miss"}` | Save, revisit or release one of eight named histories |
| edit | `{"path":"/speed","value":6}` | Apply a validated edit to a private candidate and commit on success |
| verify | `{"route":{"version":2,"frames":[{"ticks":90,"expect":{"/missed":true}}]}}` | Check JSON Pointers from the cursor. Optional commit applies a passing route |
| camera | `{"name":"before","debug":true}` | Render a baseline with diagnostics. The gameplay runtime outlines colliders |
| compare | `{"name":"before","debug":true,"limit":0.1}` | RGB mean absolute error on 0–255, changed pixel count and absolute difference PNG |
| pick | `{"at":[504,315]}` | Design pixel to RGBA, ground and game selection |
| profile | `{"samples":9}` | Warm offscreen samples, pass percentiles and cache statistics |

A live camera request renders the selected simulation state into a fresh offscreen view at check quality. This avoids temporal history from an unrelated branch. Implement `Game::debug`, `pick`, `diagnostics` and `edit` for custom stages. Compare on the same hardware and backend. A combined 64 MiB is available for named image baselines.

## Profiling and frame regression budgets

`gw profile` warms each desktop checkpoint, then reports nine synchronized offscreen draws. Inspect `passes` in the JSON report for p50, p95 and maximum milliseconds. Submit time measures CPU work through queue submission. Wall time includes GPU completion and excludes PNG encoding and readback. Hardware timestamps cover the scene, shadows, cascades, local lights, planar reflections, post and HUD when those passes run and the adapter supports timestamps. Missing categories have no measured samples. `gw profile --budget-ms 16.67` exits unsuccessfully when any checkpoint's p95 wall time exceeds the chosen limit and retains the report for inspection.

`Renderer::landscape_cache_stats` reports shader and pipeline reuse on this device. Clear unused cache references with `clear_landscape_cache`. Per-batch bounds reject offscreen groups of 64 placements and retain original ordering. `Landscape::stream_memory` reports dynamic GPU allocation, CPU mirror capacity and released bytes. `gw_scene::streaming::Pages::set_budget` can trim the least recently used inactive pages at runtime. Active cuts stay pinned until an entire replacement is ready.

## Live window, capture and dynamic resolution

In `Game::draw`, use `r.is_live()` for human play and `r.frame_kind()` for the exact host mode. `world_viewer::renderer::FrameKind` distinguishes `Live`, `Smoke`, `Record`, `Check`, `Benchmark`, `Trace`, `Exercise` and `Headless`. Saving live input remains live. The input flag `scripted` describes controls in tick and a surface target can also be a hidden smoke window.

Desktop games target 60 fps in live play by default. Override `Game::target_fps`, run `gw run -- --target-fps 30`, or use `gw run -- --fixed-quality` to disable the controller. The range is 15–240. A game can also call `r.set_target_fps(Some(30))` after choosing its base resolution. For a custom host, set `r.set_frame_kind(FrameKind::Live)` first and call `r.adapt_frame_time(elapsed_seconds)` once per presented frame. A target is a budget, with no guarantee of reaching that rate.

| r.quality_tier() | Width and height | Planar reflection | Sun filter | Indirect light |
|---|---|---|---|---|
| 0 | 100% | Authored | Authored | Authored |
| 1 | 100% | At most half | Fixed if soft | Authored |
| 2 | 85% | At most half | Hard | Authored |
| 3 | 70% | Off | Hard | Authored |
| 4 | 60% | Off | Hard | Off |
| 5 | 50% | Off | Hard | Off |

The controller checks twelve-frame averages using nonblocking GPU timestamps and falls back to frame intervals when samples are unavailable. Inspect `r.budget_report()` for timing and quality decisions. It drops one tier above 110% of budget and recovers after four seconds below 80%. `r.set_target_fps(None)` restores the base size and authored effects. Benchmarks, route frames and recordings keep the selected base quality. Tick rate, HUD coordinates and click positions stay fixed.

For manual resolution changes use `stage.resize(r, width, height)` before drawing. Calling `r.resize_frame(width, height)` directly also works. Each Landscape synchronizes its depth, lens and multisample targets on the next draw. Read the current pixel size with `r.extent()`.

## Bloom, HDR, ACES, ambient occlusion and a WGSL grade

Run `gw new --windmill harbor` for a complete working example. In `Game::load`, enable HDR first so the landscape pipelines use the correct target format. Install the final colour grade and occlusion, choose material code and multisampling when building the scene, then configure the lens. This version uses the stock maps with an empty ground layer.

```rust
use world_viewer::{
    desktop::{self, Quality}, landscape::Landscape, lens::{Indirect, Lens},
    post::{Bloom, Occlusion, Settings, Tonemap}, renderer::Renderer,
};

fn scene(r: &mut Renderer, quality: Quality) -> anyhow::Result<Landscape> {
    let high = quality == Quality::High;
    r.enable_post(Settings {
        exposure: 0.95, tonemap: Tonemap::Aces,
        bloom: high.then(|| Bloom { strength: 0.19, ..Default::default() }),
        ..Default::default()
    });
    r.set_grade(Some("fn gw_grade(c:vec3f, uv:vec2f)->vec3f {
        return c * vec3f(1.04, 1., 0.96);
    }")).map_err(anyhow::Error::msg)?;
    r.set_occlusion(high.then(Occlusion::default));
    let maps = desktop::maps()?;
    let layers = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
    let paint = "rgb * mix(vec3f(0.78,0.86,1.),vec3f(1.),smoothstep(-0.6,0.25,p.y))";
    let mut stage = Landscape::with_albedo(r, &[], &[], &layers, high, true, Some(paint))
        .map_err(anyhow::Error::msg)?;
    stage.lens = Some(Lens { indirect: high.then(Indirect::default), ..Default::default() });
    Ok(stage)
}
```

Try `gw run -- --quality low` and compare with `--quality high`. Both keep the tone curve and grade. In this recipe high requests MSAA and adds bloom, occlusion and indirect light. The last boolean in `with_albedo` enables the depth prepass. Use bright linear values above the bloom threshold on lamps. The HUD is composited after the grade.

* Between draws, edit exposure, saturation, tonemapping or bloom through `r.post_settings()`. Use `r.set_occlusion(...)` and `stage.lens` for screen effects. Changing these settings needs no landscape rebuild. A newly enabled effect may allocate targets on first use.
* `r.set_grade(...)` compiles a post pipeline. Call it when the trusted WGSL changes. A rejected edit leaves the last working grade in place.
* Rebuild the landscape to change MSAA, depth prepass, the albedo expression or the set of compiled material programs. The albedo expression operates on painted surfaces before lighting. Use `Landscape::try_configured` for standard materials.

## Water reflection and shadow cost

`Water { planar: true, ..Default::default() }` under `stage.lens` enables a reflected HDR view above the water plane. Use `r.set_planar_resolution(world_viewer::renderer::PlanarResolution::Half)` to draw the reflection at half width and height. It skips volumetric compositing in the reflection. The main view keeps the volume pass. Use `Full` for native resolution or `Disabled` to omit the extra view. `r.planar_resolution()` reports the effective setting.

For a cheaper soft sun edge, set `stage.fixed_shadow_filter = true` and `stage.shadow_softness = 2.0`. This uses four near-map taps and keeps far shadows at their basic filter width. With the default filter, softness above zero enables blocker search and variable penumbra. Set softness to zero for hard shadows.

## Viewport dimensions, aspect ratio and pointer coordinates

`world_viewer::renderer::DESIGN_SIZE` is a glam Vec2 of 1008 × 630 logical pixels. `renderer::SIZE` is a wgpu Extent3d with those integer dimensions. The board is 16:10 with origin at top left and positive Y down. A window or captured PNG can be a different size. The stage fits the board, centers it and maps input to that same rectangle. Never rescale `input.controls` a second time.

With a custom host, `renderer::design_pointer(window.inner_size(), physical_position)` accounts for bars. Coordinates outside [0,1008) × [0,630) can occur. Use `hover()` and `select()` for in-board points. `Rig::project`, `Rig::ray`, overlays and recorded click coordinates all use design pixels.

## Camera lenses, zoom, pan and orbit

Use `world_viewer::landscape::{Rig, Lens}`. World coordinates use metres with Y up. Isometric and top-down are orthographic views with a full vertical height in metres. Perspective takes a vertical field of view in radians. The top-down preset puts negative Z at the top of the screen.

```rust
let mut rig = Rig::isometric(Vec3::ZERO, 16.)?;
rig.set_clip(0.05, 300.)?;
rig.pan(vec3(1., 0., 0.));
rig.orbit(0.2, 0.); // yaw about world Y, pitch about camera right
rig.zoom_at(vec2(504., 315.), 0., 1.25); // keep this ground point fixed
rig.set_lens(Lens::Perspective { fov_y: 55_f32.to_radians() })?;
```

Other constructors are `Rig::top_down(target, height)`, `Rig::orthographic(eye, target, up, height)`, `Rig::perspective(eye, target, fov_y)` and `Rig::look_at(eye, target, up, lens)`. Use a nonparallel up vector. Near and far default to 0.05 and 500. The scene's haze and draw distance are separate. Access `eye()`, `target()`, `forward()`, `view()`, `projection()` and `lens()` on the rig. Zoom factors above 1 magnify. A failed drag or zoom returns false and leaves the pose unchanged.

## Camera picking, projection and hit testing

Use `rig.project(world_point)` to get an optional visible design pixel and `rig.pick(pixel, y)` to intersect a horizontal plane. Neither performs an occlusion query. For overlapping models, compare positive entry distances and keep the closest. `rig.ray(pixel)` starts on the near plane and ends at the far plane. Orthographic rays have different origins and parallel directions. See also [Godot's camera projection and ray methods](https://docs.godotengine.org/en/stable/classes/class_camera3d.html).

```rust
if let Some(pixel) = input.controls.select() {
    if let Some(ray) = rig.ray(pixel) {
        let hit = ray.bounds(vec3(-0.5, 0., -0.5), vec3(0.5, 2., 0.5));
        let point = hit.map(|d| ray.origin + ray.direction * d);
        let ground = ray.plane(0.);
    }
}
```

`ray.sphere(center, radius)` and `ray.bounds(min, max)` return distances for a sphere and a world-axis-aligned box. `ray.terrain(spacing, |xz| Some(height))` samples along the ray, refines the first crossing and skips holes reported as None. Choose spacing small enough for narrow features. For exact mesh intersections, test your own triangles against the finite ray.

## Mouse, keyboard, scrolling, dragging and touch

Use `let c = &input.controls;` with `desktop::Button` and `winit::keyboard::KeyCode`. The host converts [winit window events](https://docs.rs/winit/latest/winit/event/enum.WindowEvent.html) to the same ordered events used in replay.

* `c.select()` returns the first left mouse press or completed single-finger tap. `c.hover()` excludes bars. `c.pointer` can be outside the board during a drag. `c.motion` and `c.wheel` sum this tick's movement and scroll lines. Forty physical scroll pixels count as one line.
* `c.held(button)` persists. `c.pressed(button)` and `c.released(button)` return transition positions, including a press and release in one tick. `c.drag(button)` returns the original press and current point. `c.drag_step(button)` gives just the movement during the press this tick.
* `input.down(KeyW)`, `c.pressed_key(KeyW)`, `c.released_key(KeyW)` and `input.axis(KeyD, KeyA)` use physical keys. Auto-repeat produces no extra presses. Losing focus cancels contacts and releases held buttons and keys. Check `c.cancelled` to abandon a drop.
* `c.finger(id)` returns start and current design pixels. Moving over nine pixels, cancelling or adding a second finger suppresses a tap. For pressure, multiple clicks, or exact ordering, iterate `c.events()` and match `desktop::Event`.
* `c.stick` and `c.accept` expose portable route actions. Bind actual keys, clicks or gestures in your tick as well.

```rust
if let Some((from, to)) = c.drag_step(Button::Right) { rig.drag(from, to, 0.); }
if let Some(p) = c.hover() { rig.zoom_at(p, 0., 1.12_f32.powf(c.wheel.y)); }
```

## Ground materials, model batches and scene rendering

`desktop::architecture::stage_on(r, quality, Ground::Grass)?` creates a lit stage with a 180 m square floor just below zero. `stage(r, quality)?` defaults to Stone. The six stock ground layers in index order 0–5 are `Grass`, `Meadow`, `Sand`, `Moss`, `Stone` and `Earth`. Use `Ground::ALL`, `ground.layer()`, `ground.vertex(position, tint)` or `ground.floor(half_extent, y, tint)` when building terrain.

```rust
let mut piece = Mesh::default();
piece.block(vec3(0., 0.5, 0.), Vec3::ONE, [0.08, 0.42, 0.7]);
let mut batch = piece.batch(r);
batch.place(r, &[[2., 0., 1., 1., 0.]]); // x, y, z, uniform scale, yaw
stage.draw(r, target, rig.target(), rig.camera(&[batch]), |ui| {
    ui.world_ring(Vec3::ZERO, 2., 2., [1., 0.7, 0.2], 1.);
});
```

For floating islands and model-only stages, pass `&[], &[]` as the ground vertices and indices in `Landscape::try_configured`. Keep the six texture layers. Empty terrain skips the ground draw, shadow, depth and picking passes. Use `stage.replace(r, &vertices, &indices)` to add a floor later, or `stage.replace(r, &[], &[])` to clear it.

Build and retain batches in View. Update instances with `place`, `place_scaled`, `place_affine` or `place_affine_tinted`. Use `rig.camera(&batches)` for models under either camera lens. Keep the outer world position near the subject for scene lighting and culling.

Set `stage.tile_tints[Ground::Grass as usize] = vec3(1.3, 2.6, 0.55)` to brighten that material everywhere. Tile multipliers are linear RGB, accept values above 1, and apply before blending. In daylight and interiors, tiled ground uses the RGB passed to `Ground::vertex` or `floor` only when `stage.ground_vertex_tint = true`. It can also exceed 1. At night outdoors that RGB already modulates lighting.

## Scenery batches, sun shadows and automatic LOD

Set `batch.scenery = true` for background props that only need ambient light, direct sun, a near shadow, base colour and haze. This skips local lights, panels, probes, decals and full material shading for ordinary opaque and masked surfaces. Blended sections and shader graphs retain their regular shading. Set `batch.casts_sun_shadow = false` separately to remove a batch and all its stand-ins from every sun cascade. It still receives shadows and can cast local light shadows.

Use `Batch::auto_lod(r, &mesh, 12, 80.)` for a rigid triangle list or `Batch::painted_auto_lod(r, &model, 12, 80.)?` after `import_painted`. Both generate a stand-in on a grid with 12 cells along the longest axis and select it below 80 pixels of projected diameter. The painted path shares textures and keeps per-corner UVs and normals of surviving triangles. Add `.fade_pixels(10.)` to ease the switch. For thin leaves, animated meshes and delicate silhouettes prefer an authored `with_stand_in`. `stage.draw_sampled` reports visible, stand-in and sun caster counts.

## GLB assets, named parts and sockets

Run `gw inspect model.glb`. Skinned GLBs report `joint_count`, `joints`, `clips` and `animations` with names, key time bounds and `duration_seconds` for each embedded clip. Declare asset files in gamewright.json under sources. For a rigid painted model, call `gw_assets::rigid::import_painted(bytes).map_err(anyhow::Error::msg)?` then `Batch::painted(r, &model)?`. Use `Batch::vegetation(r, bytes)?` for trees as in Beacon Pass.

For independently animated mesh groups use the authored node names. A pivot is the authored origin in model space. Keep the returned assembly with its matching batch.

```rust
use world_viewer::landscape::assembly::{Assembly, Motion, Order};
let (mut parts, mut batch) = Assembly::grouped(
    r, bytes, &["Turret"], Order::Height, 0., Motion::default()
)?;
batch.place(r, &[[0., 0., 0., 1., 0.]]);
for part in parts.parts_mut() {
    if part.name() == "Turret" { part.rotate(Vec3::Y, yaw)?; }
}
parts.sample(r, &mut batch, 1.)?;
```

Rotation is absolute. Sample time is in seconds. The default growth animation lasts 0.6 seconds. Preserve the GLB node hierarchy when exporting sockets and apply the same parent transform to attachments.

## Animated Meshwright kit with an authored pivot

```sh
gw new --windmill harbor
cd harbor
gw inspect harbor_mill.glb
gw check
gw run
```

Open `harbor_mill.py` beside the bundled GLB. The kit is assembled in its resting pose. Group the four vanes around the axle with `mw.group("Sails", *vanes).spin(at=mw.Point(0, 3.12, 1.50), about="front")`. Leave the tower under a separate root. Inspect the Sails origin in the GLB. It carries the pivot in model space, so the name can stay plain. The prebuilt GLB runs without Meshwright.

In `src/main.rs`, `Assembly::grouped` takes `&["Tower", "Sails"]` and collects all descendants of each group. Place the returned batch once. Look up the Sails index by name in `parts.parts()` during load and keep it with the batch. At draw time, apply the angle from gameplay around the front axis.

```rust
v.parts.parts_mut()[v.sails].rotate(Vec3::Z, -(self.angle as f32).to_radians())?;
v.parts.sample(r, &mut v.models[0], 1.)?;
```

The sample time holds construction at its finished pose. A click or Space toggles a gust. Check `route.json` for the exact input edges and expected sail angles. The same route drives the movie.

## Vegetation wind weights and ambient particles

Run `gw import --wind tree.glb windy.glb` for one Y-up plant in a self-contained rigid GLB. Use a new output path. No Blender installation is needed for a GLB. The same flag works with Blender conversion of blend, OBJ, FBX and DAE files. Existing weights are preserved. The generator uses height above the root, distance from the trunk, and names such as bark, trunk, leaves and canopy.

Load the result with `Batch::vegetation(r, bytes)?`, set `stage.breeze.wind` to an XZ vector and advance `stage.breeze.seconds`. For hand-authored vegetation each primitive needs a `_CUSTOM0` float VEC4. In order the four channels are trunk bend, branch sway, leaf flutter and phase in turns. Use values in 0–1. Keep the first three at zero for fixed roots.

For ambient particles use `"duration":"forever"` in an `Effect::parse` GPU field and retain the handle to stop it with `vfx.stop(handle, false)`. Numeric duration and cycle each range from 1/120 to 120 seconds. Cycle sets one mote's repeat period. A finite field expires even when the motes cycle.

## Text measurement, anchors, wrapping and whitespace

`ui.label(p, text, &BODY, rgb)` keeps its historical first-baseline origin. For a top-left HUD use `ui.label_top_left(p, text, &BODY, rgb)`. With `ui.label_at(p, text, &BODY, rgb, style)` the defaults are left and top. Choose `Align::Left`, `Center` or `Right` and `Anchor::Top`, `Middle`, `Bottom` or `Baseline`. The position is the anchor of the actual text. Width is a maximum. Colors are linear RGB.

```rust
use world_viewer::overlay::{Align, Anchor, TextStyle, Wrap};
let style = TextStyle {
    align: Align::Center, anchor: Anchor::Top,
    width: Some(240.), wrap: Wrap::Preserve, leading: 3.,
    max_lines: Some(2),
};
let layout = ui.measure_text(vec2(504., 16.), "Gold   90\nWave  1", &BODY, style);
ui.draw_text(&layout, [1., 0.9, 0.7]);
```

Read `layout.top_left`, `size`, `truncated` and each line's `text`, `width` and `baseline` before drawing. Measure and draw in the same overlay. `Wrap::None` respects newlines and fits long lines to a supplied width. `Wrap::Preserve` wraps at words then grapheme boundaries. Both preserve repeated spaces and expand tabs to four spaces. `Wrap::Collapse` explicitly normalizes whitespace. Font metrics include height, ascent and descent.

## Record input, deterministic replay and checks

From a project, run `gw run -- --save-input session.json`, play and exit with Escape. Use a new file name. Replay with `gw run -- --check session.json`, optionally adding a frames directory. Recording stores tick counts, ordered transitions and an assertion on the complete final observation. Keep simulation independent of draw frequency and OS time. A recording checks only what observe exposes.

```json
{"version":2,"frames":[
  {"ticks":1,"click":[504,315],"expect":{"/picked":true}},
  {"ticks":12,"events":[{"event":"key","code":"KeyW","down":true}]},
  {"ticks":1,"events":[{"event":"key","code":"KeyW","down":false},
    {"event":"wheel","lines":[0,1]}],"expect":{"/ticks":14}}
]}
```

Desktop stage routes accept v1 and v2. Stick persists for the block. Accept, events and click apply on its first tick. A click emits pointer, left down and left up. Zero ticks can inspect initial state. Each expect key is a JSON Pointer checked after the block. Use an empty key for the entire state.

V2 also accepts ordered `events` with these shapes.

```json
[
  {"event":"pointer","at":[120,80]},
  {"event":"button","button":"right","down":true},
  {"event":"pointer","at":[130,82]},
  {"event":"button","button":"right","down":false},
  {"event":"touch","phase":"start","id":5,"at":[40,42],"pressure":0.7},
  {"event":"touch","phase":"end","id":5,"at":[40,42]},
  {"event":"leave"},
  {"event":"cancel"}
]
```

Touch phases are start, move, end and cancel. The desktop limits are 256 v1 blocks or 100,000 v2 blocks, 4,096 events per block and one million total ticks. The host checks and captures each v1 block. For v2 it captures blocks with expectations and always the last block.

## Full replay video capture with stereo audio

In a desktop stage, use a case name from `gamewright.json` and a new MP4 path. For a saved input tape, use the player's `--capture` directly. These examples use Harbor Mill.

```sh
gw record frames
gw record --video harbor harbor.mp4 --fps 30 --quality high
gw run -- --capture route.json small.mp4 --fps 24 --quality low
```

Checkpoint PNGs need no encoder. MP4 uses FFmpeg on PATH with libx264 and AAC. Every input tick runs at 60 Hz, including those between pictures. Select 1–60 fps, default 30. A final partial interval includes the last tick. A failing expectation aborts publication. Keep the render size constant through the take.

By default the soundtrack is silent. In `Game::capture_audio(&mut self, view: &mut Self::View, stereo: &mut [[i16; 2]]) -> anyhow::Result<()>`, queue the current tick's sounds and call `view.offline.render(stereo)` on a `gw_audio::Mixer`. Each tick supplies 800 zeroed signed 16-bit stereo frames at 48 kHz, after simulation and before any draw. Use gameplay time to schedule cues. Keep the audio device for live play only. Harbor Mill demonstrates both mixers.

For raw output, `desktop::capture_game::<MyGame>(&route, fps, quality, picture, audio)?` accepts a `gw_cases::Scenario` by reference. The picture callback receives a one-based tick and a borrowed RGBA image. The audio callback receives a zero-based stereo sample offset and a borrowed PCM slice. Each callback returns `anyhow::Result<()>`. Sinks receive data as the route runs, so publish their output only after the call succeeds. No FFmpeg process runs in this API.

## Inspect, render, profile and export a native player

`gw inspect` validates the project, hashes inputs and reports models. `gw check` builds and simulates declared routes without a display. `gw record frames` renders checkpoints into a new folder with numbered subdirectories and route copies. `gw profile` records dimensions and draw plus readback time in microseconds. These are headless checkpoint timings. For a live window run `gw run`. For an automated window test, use `gw run -- --smoke-window`.

Check `gw doctor` for `native_export.target`, `supported` and `supported_targets`. Development readiness is separate. Native packaging includes Intel and Apple silicon Macs, x86-64 Linux and x86-64 Windows. Build on the destination platform with Python 3.12+ and a matching Rust host. Unset a conflicting `CARGO_BUILD_TARGET`.

`gw export game.zip` packages a native desktop player for this machine's target, extracts it and exercises the declared routes. Supply a fresh destination. Keep gamewright.json in sync with your cases, files, controls and observation paths. Add a recording under cases to make it a regression test.
