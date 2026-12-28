# Runtime integration

## Checkpoints and components

Use `world.graph().id(handle)` for a persistent instance ID. Pair it with a
relative path to address a node. IDs belong to a single save lineage. Reacquire
live handles with `resolve` after restoring. Do not reuse cached handles, observers
or resource bindings from a previous world.

Write a `gamewright::save::Checkpoint` with the game identifier, version
(start at 1) and game payload. Put `world.graph().snapshot()`, behaviours and
`player.bookmark(&world)?` together in the payload. Use `save::publish` for
atomic replacement or the bounded `save::Writer` for queued writes. Read with
`save::read(path, game, migrations, byte_limit)`. Supply one function for each
revision from 1 to the current revision. Rename paths in overrides, disabled nodes,
behaviours and bookmarks together. Migrations run in memory.

Restore into a freshly loaded scene with the current asset library. The snapshot
owns the full instance list, local transforms, enabled flags and component
overrides. Unmodified components and newly added children come from the current
prefabs. Removed paths require migration. A rejected snapshot leaves the graph
unchanged. Resume each timeline with `Timeline::resume` and sync before drawing.
For atomic replacement across multiple subsystems, stage them all before swapping
and release old renderer and mixer bindings using the old world's clear method.
The graph alone omits audio cursors, particle populations and physics solver state.

The [waygate tests](../tools/world-viewer/tests/timeline.rs) show an actual disk
migration, interrupted animation and a timer that survives a save. Implement
`gw_scene::gameplay::Behaviour<Signal, Output>` for an enum of typed components.
Attach by target and unique component key. Call `Runtime::step` once per simulation
tick and apply output commands afterwards. Ready runs on first activation.
Enabled and Disabled follow effective parent activation. Removed drops the slot.
Components receive targeted or broadcast signals in submission order, then timers
in key order, then Tick. Signals sent in callbacks wait until the next step.
Inactive slots pause timers and skip incoming signals. Timer counts include all
missed periods. Pulse coalesces them into one notification per update.

## Skeletal animation

Compose `gw_assets::skin::blend::Tree` from Sample and Blend nodes. Use absolute
seconds for looping clips. A named subtree restricts the layer to that joint and
descendants. Additive layers use the bind pose as reference. Pass the same rig
used to load the clips. Supplying a root extracts unwrapped local translation
from the pose. Apply the difference between successive travel samples through
the movement controller. Reset the baseline when changing clips or weights.
Rotations remain in the pose. Apply fitting, reach and orient to the palette
before calling `Skin::socket` for a prop or effect. The result is in model space.

## Simulation and presentation

- `gw_physics::scene::Simulation::tick` takes a `gw_scene::world::World<Body>`
  at 60 Hz. The node path supplies body identity and the node pose supplies
  position, yaw and uniform scale. Drive platform nodes before stepping.
  Dynamic bodies own movement. Their scene pose carries yaw and translation.
  Read full rotation from physics for tumbling meshes. Use `physics()` for
  joints, ray and sweep queries. Recreate joints after their bodies are rebuilt
  on scale changes or reactivation. The tick returns contact changes.
- Use `gw_scene::camera::Shot::orbit`, interpolate a `Rail` and feed the wanted
  shot to `follow`. Supply shake displacement and a sphere sweep fraction.
  A degenerate view returns None. Keep the previous valid camera.
- Pass controller or keyboard edges from `Actions` to `gamewright::actions::Toggles`
  for hold alternatives. Drain clear on focus, context or settings changes.
- `gw_assets::streaming::Stream` accepts a background Queue returning byte cost
  and a prepared chunk. Poll each frame with the full desired set and a shared
  upload budget. Draw visible chunks and dispose retired ones. A failed chunk
  leaves the old scene visible. Withdraw demand before retrying. The memory
  budget is soft during handoff and for active chunks.
- Use `navigation::avoidance::crowd` for small local groups in priority order.
  Supply moving disks and static sweep checks, then apply the accepted velocities
  together for at most the horizon. Use formation spots at shared destinations
  and Passage for single-file traversal. The solver can return Blocked.

## Landscape and character effects

See [offline shots](FILM.md) for tilt-shift and fixed-rate recording.

The additions below default to off. See the [courtyard pixel tests](../tools/world-viewer/tests/lighting.rs)
and [GPU effect tests](../tools/world-viewer/tests/effects.rs).

- Build a `landscape::terrain::Patch` from a world height and material query.
  Detail 0 uses 64 cells per edge, detail 6 uses one. Each tile has skirts
  and a repeatable subset of vegetation placements for Batch. Append river
  centerlines with surface height, half-width and depth before uploading the
  vertex and index arrays. Stream the resulting patches like other assets.
- Set `Landscape::surface` to a `surface::Surface`. Transition between seasons
  with `transition` and blend the atmospheric weather sample alongside it.
  Snow respects slope and frost line. Wetness and wear use world-space noise.
  Height mist integrates exponential density along the viewing ray.
- Bake a local `surface::Probe` from a linear radiance callback. The shader
  evaluates six directional averages for diffuse bounce and broad reflections
  inside one sphere. The caller supplies the incoming light, including bounced
  light. This approximation cannot resolve sharp images or moving occluders.
- Enable HDR post before creating the landscape. Set `Landscape::lens` to
  `Some(Lens { temporal: 0.8, shutter: 0.35, focus_metres: 8., blur_pixels: 4., ..Default::default() })`.
  The pass uses jitter, camera reprojection, depth rejection and neighbourhood
  clamping before bloom. It needs readable depth. Reduced motion suppresses
  motion blur. Call `Renderer::reset_history` on cuts. One view owns history
  per renderer. For independent rigid motion set
  `lens.motion[0] = Motion::rigid(current, previous, half_extents)` with
  centred affine transforms. Up to eight local boxes reproject visible points
  to the previous frame for temporal sampling and blur. Slots resolve in order.
  Tight bounds matter because other surfaces inside the same box share the motion.
  This approximation does not capture skeletal deformation.
- Set `advanced.debris.vortex` in an effect to a signed strength from -100
  to 100. It adds tangential acceleration about the vertical axis, alongside
  wind, gravity and planar collision. Existing heat volumes provide distortion.
- `Skin::expression` evaluates named morph curves for `reshape`. Retain body
  weights, then fit the palette and use `plant` for feet. In `skin::dynamics`,
  simulate a cloth grid or capture a ragdoll from the current palette. Step at
  120 Hz with model-space acceleration, pin moving anchors and supply a floor
  height. Use the cloth points for dynamic vertices or upload the resulting
  ragdoll palette. These are distance constraints with a flat floor, without
  angular limits, self-collision or cloth-to-body collision.

## Production tools

### Audio, UI and replication

Use `Mixer::occlusion` per voice and `Mixer::zones` after listener movement.
The strongest spherical zone wins. Its send rolls off at the boundary over
`blend` metres. Decay and send are normalized. The four delay lines affect
ambience, voice and effects. Music and UI bypass them. `Score::transition`
crossfades a named looping music state and preserves playback on repeated
requests for that same name.

In a [UI scene](UI-SCENE-RUNTIME.md), a Label or Button can emphasize complete
words in left-to-right text. For example, set the following fields on a button.

```json
{
  "id": "open", "type": "Button", "text": "Open gate",
  "accessible_name": "Open south gate",
  "emphasis": [{"word": "gate", "color": [1, 0.6, 0.2], "underline": true}]
}
```

Use `Scene::semantics` after layout to read the visible roles, labels, focus,
enabled state, shortcut and clipped bounds. This supplies data for accessibility
clients. A native screen reader bridge remains separate. Logical labels stay
intact when display text is shortened. Right-to-left labels retain their
original shaping. Use `Overlay::in_rect` and `pointer_in_rect` for fixed sheets.

For network games, use `gw_replica::prediction::Prediction` for local inputs.
Send the sequence returned by predict and transmit pending inputs in order.
A full queue returns None without stepping. Reconcile with a monotonic revision,
the last processed sequence and the authoritative state. Reuse the same
deterministic simulation step without side effects. Reconciliation replays all
remaining inputs. Reinitialize on session changes. Render remote motion through
`motion::Track`. The host supplies the transport.

### Assets, performance and diagnostics

On source changes call `gw_assets::dependencies::Live::reload` with the current
graph, a reader and a builder. Changed parents receive the new children in
dependency order. Returned names include removals. No changes are published
if any read or build fails. Run this on an asset worker for large graphs.
The method reads each declared source once per scan and keeps its bytes
during the rebuild. The host controls file watching.

Set `GW_FRAME_TRACE` to a fresh JSONL path when launching a game to collect
timings. On Linux the trace includes peak resident process memory. The example
below enforces CPU frame, GPU and memory limits. Missing measurements fail
the requested checks. Choose budgets appropriate to the target machine.

```sh
python3 tools/frame-budget.py trace.jsonl --budget 20 --gpu-budget 15 --max-rss-mib 1024
```

Set `GW_CRASH_DIR` before starting Room or a new starter game to write
local JSON panic reports. These contain build identity, OS, architecture,
PID, time and source location. They exclude the panic message. The normal
stderr hook remains active. Reports cover Rust panics, excluding OS crashes.

### Discover and test the API

From the checkout, generate a searchable JSON catalogue from public Rust
documentation. Refresh after changing APIs. Cached searches are local.

```sh
python3 tools/api_index.py > target/runtime-api.json
python3 tools/api_index.py --cached world restore
cargo run -p gw -- new Watchtower
cargo run -p gw -- project Watchtower
cargo test --manifest-path Watchtower/Cargo.toml
```

Generate a replay of both gates with HDR camera effects, spatial reverb,
a serialized world handoff at the crossing and snow at the destination.

```sh
mkdir -p captures/runtime
(cd tools/world-viewer && GW_WORLD_MOVIE=../../captures/runtime cargo test --locked --test world_scenes)
```

### Package qualification

On the Linux build host, with the GNU Windows target and cargo-zigbuild
installed, build the standalone sample game and its archive.

```sh
cd tools/world-viewer
cargo build --locked --bin room
cargo zigbuild --locked --target x86_64-pc-windows-gnu --bin room
cd ../..
for game in room; do
    python3 tools/game_package.py build games/$game/package.json tools/world-viewer/target/debug/$game captures/builds/$game-linux.zip
    python3 tools/game_package.py build --windows games/$game/package.json tools/world-viewer/target/x86_64-pc-windows-gnu/debug/$game.exe captures/builds/$game-windows.zip
done
python3 tools/qualify_packages.py captures/builds
```

The last command verifies the local platform's archives, executes **trusted**
samples in temporary directories and reports completion and hashes. It also
runs on Windows with the Windows archives and Python. Cross-compilation and
ZIP verification alone cannot establish native Windows behaviour. The Linux
installer manages Linux releases only. The Windows archives contain play.exe
and accompanying files for extraction.

### Share building textures

A rigid GLB may keep geometry embedded while referencing PNG or JPEG tiles by
relative URI. For example, `models/hall.glb` and `models/tower.glb` can each
name `../tiles/oak.png`. Use a common project directory containing both folders.

```rust
let model = gw_assets::rigid::import_painted_path(root, "models/hall.glb")
    .map_err(anyhow::Error::msg)?;
let batch = Batch::painted(&renderer, &model)?
    .smooth(&renderer, &model.normals).map_err(anyhow::Error::msg)?;
let stats = world_viewer::paint::tile_stats(&renderer);
```

Use `gw_assets::Asset::from_path(root, source)` for the node hierarchy.
Paths resolve inside the canonical root, including through symbolic links.
Byte-only import has no directory context. Include every referenced file
in the distribution. Use `gltf_files::references` for dependency discovery.

Each CPU import reads encoded bytes. Drop the model after upload to reclaim
that memory. The automatic `paint::load` path behind `Batch::painted` shares
GPU maps by content and colour space per renderer. Colour and numeric use of
one image need separate GPU formats. An edited tile creates a new upload while
existing batches keep the old version. After the final surface drops, loading
again decodes and uploads again. The explicit `decode_all` and `surfaces`
path accepts caller-modified pixels and bypasses this cache.

### Save a running session

Use `world_viewer::world::session::Session` at a tick boundary after processing
removed behaviours. Store inventory and other domain state in the typed game
field. Give players stable names that also index their timeline definitions.
Enable the optional `snapshot` feature of gw-physics for the example below.

```rust
let data = live.capture(|p| p.snapshot().map_err(anyhow::Error::msg))?;
save::publish(path, &Checkpoint { game: "gate".into(), version: 1, data })?;
let slot: Save<Reward, (), Vec<String>, gw_physics::snapshot::Snapshot> =
    save::read(path, "gate", &[], 1 << 20).map_err(anyhow::Error::msg)?;
let replacement = slot.stage(fresh_world, &timelines, |state, inventory, _scene| {
    anyhow::ensure!(inventory.len() <= 64, "inventory overflow");
    gw_physics::World::from_snapshot(state).map_err(anyhow::Error::msg)
})?;
```

Only after staging succeeds, clear old bindings and swap the complete session.
The [gate test](../tools/world-viewer/tests/timeline.rs) compares inventory,
a pending reward, a moving body and an animation with uninterrupted play.
The physics blob contains Rapier solver state, bodies, pending platform targets
and joints. Use trusted saves from the same build only. The binary format is
versioned separately and bounded to 128 MiB before base64. The checksum detects
accidental damage. It cannot authenticate a save. Rebuild from game data on
incompatible engine upgrades. The host owns external contact observers and
separate simulation bindings. Bundle those in game data when applicable.

### Stream a partitioned world

[Crossing](../crates/assets/examples/crossing.rs) loads a height field on
workers, crosses a series of boundaries and teleports twice. Run with
`cargo run -p gw-assets --example crossing`. Start a
`gw_assets::region::Region::new(64., vec![1, 2], 0.05)` to cover a 3×3
inner square of 64 m cells plus a less detailed outer ring. The final
argument is hysteresis as a fraction of a cell. Keep world coordinates
in double precision and call `relative` before converting to GPU positions.

Pass `wanted(eye)` to `Stream::poll` with a per-frame UploadBudget. Supply
the full set every frame. The previous set remains visible until all new
cells are ready. Use `acquire` to hold a resource beyond visibility. Its
cloned leases share a single allocation. Drop every lease to permit eviction
on a subsequent poll. `usage` reports key, byte cost, outside references
and visibility. Check `stats` for background queue state. The byte budget
covers resident payloads at caller-supplied costs. Staging buffers, active
leases and overlapping views can require additional memory. A continually
moving camera can outrun loading, so size the outer ring for travel speed.

### Gameplay and replay

Attach `gw_scene::gameplay::abilities::Actor` to `Runtime<Actor, Command>`.
Pass a vector of target and change pairs to step. Route a Command through
`Runtime::send` to one Target or all active actors. A slash-separated state
checks the leaf first, then ancestors. Transitions emit departures up to the
common ancestor followed by entries down to the destination. Cast checks
resource cost, blocking statuses and cooldown before mutation. A successful
cast applies local statuses, refreshes their remaining time and routes the
ability name as a signal. Use the emitted changes for effects on other
actors. Timers stop when disabled. Game code supplies resource regeneration.
The [ward example](../crates/scene/examples/ward.rs) demonstrates the rules.

`gamewright::playback::Playback` wraps a Game and an ordered command log.
Advance with wall time, draw an interpolated observation through `sample`,
and use `current` for authoritative state. The host supplies interpolation
for its own fields. Use `pause(true)` to freeze the phase. Rate is in
thousandths, so 500 means half speed. Discarded catch-up intervals do not
skip commands. The [cart example](../crates/gamewright/examples/playback.rs)
checks identical event histories at seven frame rates.

```sh
cargo run -p gw-scene --example ward
cargo run -p gamewright --example playback
```

### Scene inspection

`World::inspect("south/magic")` lists the exact subtree with IDs, owners,
components, activation and both transforms. Pass an empty string for all.
After sync, pass the returned FrameStats to `World::census`. Forward its
counters to `Census::trace` during a FrameTrace sample. Stale bindings before
sync indicate pending cleanup. Stale bindings afterwards indicate a defect.
After clear, pass empty frame stats and check `released()`. This covers world
bindings and placements. Other owners may still hold GPU or mixer resources.
Use `Stream::usage` to find retained leases. Avoid gathering a full tree
every frame on a large world.

```sh
mkdir -p captures/runtime
(cd tools/world-viewer && GW_WORLD_PREVIEWS=../../captures/runtime cargo test --test world_scenes)
```

This writes `scene.json` and `waygates.png` in the same directory.

### Terrain handoff and leak checks

Use `landscape::terrain::TerrainStream::new(16., vec![0, 1], budget, 3, sample)`
with a thread-safe height and material function of global DVec2 coordinates.
Poll with the renderer, mutable landscape, global horizontal camera location
and a shared chunk upload budget. Keep drawing relative to `origin()` until
the next complete region commits. Rebase models and reset camera history on
origin changes. A change uploads the assembled terrain once. The stream
owns the entire terrain vertex buffer, so append independent scenery as models.
A layout such as `vec![1, 2, 4, 6]` blends geometry on the GPU before
each mesh density change. Two through four rings with a nonzero inner
radius support this. Other configurations retain stitched discrete levels.
Use the camera or streaming focus as the player argument of Landscape::draw.
The sampled terrain stores three coarser heights in its unused tint channels.
Geometry inspection and culling account for them. This implementation targets moderate ring counts. Large radii can be expensive
because the final merged buffer is rebuilt on each handoff.

The renderer checks a mixed-detail tile boundary for paired interior edges
and full area. A second test compares the same repeating surface across a
boundary, a repeated poll and a teleport to 16 billion metres.

For streamed assets, `Stream::retained(polls)` lists offscreen resources
that have stayed leased outside both the displayed and requested views for
at least that many consecutive polls. It reports the key, age and reference
count. Inspect the owner before treating a retained asset as a leak.

## Material instances and light probes

In world-viewer, build a separate `paint::Surface::layered` per animated
instance from the same Look and overlay. Clones share the instance. Call
`set(&renderer, dry.blend(wet, t))?` with two `paint::Parameters` values.
Opacity weights the layer, emission adds glow, tint is linear RGB. Pass
a trusted single WGSL colour expression such as `rgb * (1. + params.x * sin(time))`
to `Landscape::with_albedo` when building the landscape. The expression runs
on painted surfaces and also has UV (`uv`) and world position (`p`) available.
See `layered_instances_animate_independently_under_custom_albedo` in tests/paint.rs.

Enable `physical_ground` for the same GGX sunlight response on terrain and
models. Start with `shadow_reach = 160.` for three directional cascades and
`shadow_softness = 2.5` for blocker-dependent filtering across cascades. All three projections snap in light space.
Point and spot lights use the same roughness and metal response for mapped models
and physical ground. Unmapped surfaces keep the diffuse path. Add up to seven entries in `probes` alongside
`surface.probe`. Set `surface.indirect` and `surface.reflection` to taste.
Call Probe::relight after lighting changes with a diffuse hit query and
visibility test. The strongest spatial weight controls falloff while relative
weights blend radiance. See tests/lighting.rs for a two-probe overlap example.

## Lakes, beams and contact shadows

Enable HDR post-processing before constructing Landscape. For a perspective
camera, set `scene.lens = Some(Lens { water: Some(Water { level: 0.33,
..Default::default() }), ..Default::default() })`. Advance Water.seconds with
the simulation. Supply a dry, submerged bed. The horizontal water plane spans
the view, so avoid the older opaque river ribbon in the same water body.
Absorption operates per metre. Foam width uses vertical depth. Distortion and
reflections sample visible geometry with a sky gradient outside the frame.
Set `Water::planar` to true for a second HDR camera mirrored across the
water level. This includes off-screen scenery, clips submerged terrain and
models and costs an additional scene draw and HDR image. The HUD and
temporal history are written only on the main pass. Use the default
screen-space mode on tighter budgets.

Set Lens.contact to a Contact with direction towards the light and reach
around 0.8 metres. Add up to four Mist entries, each with a bounding sphere,
linear radiance and scattering density. A nonzero axis concentrates the light
in a beam with a Gaussian cross section. Opaque depth terminates the integral.
Volumes composite in slot order. They do not query a shadow map. The lighting
test `lake_fog_and_contact_respect_depth` shows each control in isolation.

## Sky and storm cycle

`Sky::at(55., 10., 16., 10.).apply(&mut scene)` positions the sun and moon,
sets the directional key and updates twilight and night. Arguments are latitude
in degrees north, days after the spring equinox, local solar hours and days
since new moon. +X is east and -Z north. This is a game approximation with
circular orbits, direct scattering and enlarged discs. The night sky retains
the stars and aurora.

Pass a precipitation Sample to scene.atmosphere.set and to
`Climate::advance(sample, temperature_c, simulation_seconds)`. Apply Climate
to the scene each frame to update wetness, pooled water and snow from retained
millimetres. Adjust surface.frost_line to the local elevation. For a flash call
`climate.strike(1.)` and advance with real seconds during the decay. Reduced
motion suppresses the flash. See the lighting test
`climate_changes_the_sky_and_pools_on_flat_ground`.

## Agents, schedules and traversal

Build a Navmesh normally. `navigation::links::route` connects walk paths by
directed Link actions for ferries, ladders and doors. Costs are equivalent
walking metres. Supply a reverse link separately, and omit closed links when
replanning. Execute Walk legs with path sampling and Traverse legs with game
logic. Up to 128 links are supported. The planner can perform quadratic
numbers of mesh searches. Use it for small hubs. Use avoidance::crowd for
nearby moving obstacles and walkers between searches. See the two-ferry test
in [links.rs](../crates/scene/src/navigation/links.rs).

Use `agents::Memory::observe` with monotonic seconds, range, field of view
and a visibility callback. Hidden observations age out. Schedule entries are
minutes after midnight and carry over past midnight. A Behaviour selector
tries children in order, a sequence stops on unfinished work and a Utility
node chooses the greatest finite score. Tick from the root, keeping action
progress on the agent. The [market example](../crates/scene/src/agents.rs)
tests occlusion, expiry, fallback behaviour and midnight rollover.

## Production examples

- Run `cargo run -p gw-assets --example cook -- model.glb` twice. The first run
  indexes the imported XYZRGB triangles and writes compressed geometry to
  `target/example-package`. The second checks the package and should write
  nothing. The codec restores the imported vertex bits, including signed zero.
  Keep source GLBs for textures, rigs and other attributes. Add dependencies
  before parents in `package::Builder`. Changes propagate through the graph.
- Call `gw_audio::Mixer::stems` with equal length loops and one linear gain
  per loop, then `stem_mix` with new gains and a fade duration. Muted layers
  keep phase. Use spatial voices and `zones` separately for world acoustics.
  See the silent layer regression in `crates/audio/src/stems.rs`.
- See the loopback example in `crates/replica/src/transport.rs`. Give
  `Peer::connected` a connected UDP socket. Poll receive until None and send
  1–1200 bytes per datagram. Associate the peer with a trusted game identity
  before passing input through `Authority`. The game supplies validation,
  authentication, reliability and protection for public networks.
- From tools/world-viewer run `cargo run --example score -- wilderness film.wav`.
  `film::Sequence` maps integer frames to shot and local animation time.
  Its soundtrack schedules events on the 48 kHz sample grid, including
  non-integral samples per frame. The example synthesizes three four-second
  phrases aligned with the film's cuts.
- Run `cargo run --bin wilderness -- --exercise --frames 48 --quality low --trace run.jsonl`
  after building the trees and fox. Exercise drives the interactive input path
  offscreen. Omit exercise for the film path. The JSONL file is replaced,
  starting with device metadata, then one record per synchronized frame.
  The summary excludes the cold frame when possible and excludes PNG encoding.
  Linux reports process peak resident KiB. Use `--record frames` for PNGs and
  set `GW_CRASH_DIR` to opt into local Rust panic reports.

### Check a checkout or a download

[The workflow](../.github/workflows/check.yml) does what a new maker does, on
Linux, Windows and macOS: it installs Gamewright, builds a model, starts a game
and plays its recorded route. Run the same steps by hand with

```sh
cargo run --locked -p gw -- install
gw model build meshwright/examples/barrel.py
gw new --tower-defense pass
cd pass && gw check
```

`python3 tools/sdk.py` writes the ZIP for download from the committed files.
