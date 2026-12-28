# Testing Gamewright across games

Run `python3 -B tools/check-engine.py --characters` to check the
[character acceptance ledger](CHARACTERS.md). This opt-in run reports open
areas and fails until all eight scenarios and the playable tavern qualify.
Prepare [the tavern and the four-wizard controls](COPPER-HART.md#prepare-a-clean-checkout)
first. The full run profiles the reference Radeon and records an uncut replay.
For the CPU scenarios alone use `bash games/tavern/play.sh --audit`.

For [native Android](ANDROID.md#reproduce-the-android-checks), run `python3 -B tools/test_android.py vault.apk --serial emulator-5554 --trace native.jsonl --out android-frames` on a dedicated x86-64 emulator. Use the serial from `adb devices` and an APK built with both ABIs. This checks the signed package, native checkpoints, touch input, graphics recreation, rotation, walkthrough and restart. Physical handset testing is separate.

For [offline browser export](WEB.md#repeat-the-checks), install the Wasm target and run `cargo test --locked --manifest-path crates/web/Cargo.toml --all-targets`. Export The Tide Vault with `cargo run --locked -- web crates/web/Cargo.toml vault.html --example tide`. Run `node tools/test_web.mjs vault.html` to exercise Chrome offline with real WebGL draws, emulated two-finger input, graphics recovery and a complete walkthrough. Supply the native trace as the next argument to check all 18 states.

For [The Tide Vault](LEVELS.md), run `python3 -B tools/check-engine.py --only level`. It checks the solid operations and swept movement, exports a GLB, rebundles it and compares collision and marker data. It also plays the route to completion and saves five frames. The separate Blender interchange test uses `python3 -B tools/test_model_import.py -v` after building `gw`. Set `GW_BLENDER` to the Blender executable. Without Blender the interchange test reports a skip.

For [texture preparation](TEXTURES.md), run `python3 -B tools/check-engine.py --gl --only painted --only opengl`. The painted stage tests the encoder, CLI and model uploads and saves `cooked-models.png` in the visual history. The OpenGL stage repeats the DDS rendering tests.

For the [desktop follow-up](DESKTOP.md), run `python3 -B tools/check-engine.py --gl --only opengl --only lighting --only ui-scenes --only adapter-report`. The lighting stage saves `static-probe.png` and `polished-floor.png` in the visual history. The OpenGL stage also exercises both reflection paths. The adapter checks test how the runner distinguishes physical and hosted results. A live desktop run is separate.

Run `python3 tools/check-engine.py` from the repository root. It never signs in or sends player commands. Use `--logic-only` without a GPU to skip image replay and 3D class captures. The CPU settings capture still runs.

Use `--list` to see the enabled stages with their prerequisites. Repeat `--only` to select several cases. A stage unavailable in the selected mode produces an error. The source fingerprint covers local code and common input formats. The report lists files that changed while tests ran. Repeat those checks against a stable tree before treating them as a single build. The hash excludes generated output, dependencies outside the tree and the host environment.

Use `python3 -B tools/check-engine.py --only shattered` for [The Shattered Kingdom](SHATTERED.md). Fetch `games/kingdom/Cargo.toml` dependencies first. The stage runs core, renderer and installer checks, then exercises the packaged route, inspector, 100-client test, rollback and 31 unique images. Run the full 720p trace, endurance test and keyboard restart separately as described in the guide.

Use `python3 -B tools/check-engine.py --only kingdom` for [The Living Kingdom](KINGDOM.md). Fetch the game dependencies first with `cargo fetch --locked --manifest-path games/kingdom/Cargo.toml`. The stage runs core and renderer checks, installer rejection tests, an extracted 34-stop playthrough, file update and rollback, a 48-client local party and 21 images. The full-day trace, windowed join and X11 keyboard run are separate checks in the game guide.

Use `python3 -B tools/check-engine.py --only long-road` for [The Long Road](LONG-ROAD.md). Cache its dependencies first with `cargo fetch --locked --manifest-path games/long-road/Cargo.toml`. This stage runs core and renderer tests, then builds, extracts and exercises the local package including the twelve-player party check and twelve rendered checkpoints. The complete timed journey and interactive keyboard test are separate.

Each stage writes its status and duration to `target/engine-check/run.json`. A failed prerequisite blocks dependent checks. Independent stages still run. The exit code is nonzero if any check fails. A stage left running identifies an interrupted check. Each invocation also keeps a report in `target/engine-check/history/`. Capture files belong to the latest run. Run one check suite at a time.

The room replay runs an isolated executable from an empty directory, exercises a modified authored scene and checks images, save restoration, stale saves and divergent input. The testbed exercises procedural terrain data, an account-independent settings screen, two protocol builds and six class paths. Preview PNG hashes identify results for manual review. They are not a cross-GPU visual quality threshold.

## Engine APIs used by the tests

| API | Integration | What to check |
|---|---|---|
| `gamewright::actions::Actions` | Room movement, interaction, reset| Bind typed controls per context. Feed physical presses including repeat flags, release before modal dispatch, clear on focus loss and drain edges every tick. One action can have several controls. |
| `gw_scene::Rect::cast_disk` and `gw_scene::move_disk` | Room door leaves and partitions| Move a disk in the planar frame. Contact returns the first movement fraction and outward normal. Four sweeps retain tangent motion. Supply unit axes and positive radii. Height and walkability checks remain separate. |
| `world_viewer::labels::Labels` | Map and combat nameplates | Reserve HUD rectangles and enqueue logical anchors. World projection rejects points outside the frustum. Higher priority wins, with stable insertion order for ties. Projection cannot detect terrain occlusion. |
| `world_viewer::action_strip::Strip` | Field combat | Supply a millisecond clock and absolute deadlines in the same time domain. Hit testing rejects blocked slots. Draw tooltips from authoritative data. Keyboard order validation stays with the game. |
| `gw_replica::stream::Cursor` | Encounter stream | Start from a snapshot. Apply each contiguous sequence once, suspend on a gap and request a fresh snapshot. Keep the other subscriptions intact. |
| `gw_assets::fingerprint::Recipe` | Room save compatibility| Hash named sources, including relevant code, and include completed child recipes. Different import settings need distinct inputs or versions. A child ID is captured at inclusion time. Rebuild parents when children change. |

Recipe keys use canonical name order and length boundaries. A changed input alters the ID of recipes that include it. This is an invalidation key, with no disk cache eviction or automatic discovery of transitive source files. Version 4 room checkpoints use a subset of gameplay dependencies for compatibility. See [the room save policy](ROOM.md) for the two tested migration paths. Build and simulation IDs help diagnose changes. Neither authenticates a file.

## Scene and character checks

* See the [room prefab scene](ROOM.md#prefab-scenes). The runner checks identical pixels at tick 320 for flat and nested versions of the same room and again after moving a parent.
* `gw_scene::navigation::Navigator` plans bounded planar routes using A* and simplifies them with swept disk queries. Supply oriented rectangles and a terrain predicate. The start anchors the grid. Range and expansion limits apply separately. Narrow gaps may require smaller spacing. Check blocked, unreachable and budget failures separately. Replan after geometry changes. The route is advisory.
* `gw_scene::gait` advances stride in model space from actual horizontal displacement. Half-cycle crossings drive audio. Corrections and teleports must stay out of the displacement used for steps.
* `gw_assets::skin::Player` owns typed clip states. Load compatible GLB clips with `add`. Enter a state with `play`, advance in seconds, then submit `matrices` to the renderer. A fade starts at the displayed pose and blends local joint transforms before hierarchy composition. A one-shot holds the final frame.

## Diagnostics and presentation

A 1×1 render pass returns sky, ground or the visible model plus its batch, original instance, source identifier, position, transform and triangle count. It samples opaque geometry at the pixel centre and honors camera cutaways. UI, translucent effects and partial MSAA coverage are excluded. Call `Landscape::inspect_pixel` just after drawing with the same models and resolution. It waits for GPU readback.
* `Landscape::particles` accepts seeded bursts and continuous emitters. Advance the particle pool once per frame before ticking emitters. Inspect the admitted count, living count and dropped count for budget pressure. The renderer sorts translucent sprites and tests against opaque depth.
* Use `gw_assets::queue::Queue::budget` to cap running plus unclaimed imports. Poll once per frame, consume completed assets in any order and cancel obsolete requests. A retry delay temporarily releases the worker. The budget counts items, so callers still need size checks for large assets.
* Pointer and keyboard navigation share panel action IDs. Tab and Shift+Tab follow declaration order. Arrow keys use geometric neighbours except during globe navigation. The Linux joystick backend scans js0 through js7 for one accessible controller. The default mapping uses buttons 0 and 1 for accept and back, axes 0 and 1 for movement, 3 and 4 for camera and 6 and 7 for menu directions. Axis numbering depends on hardware. Menu tests use synthetic inputs. No physical pad was attached.
* `Spatial::unobstructed` checks a segment against a collision mask. `visibility::above_ground` samples grid edges and both triangulation diagonals. Neither changes server visibility.
* `gamewright::save::publish` writes a temporary sibling, flushes and syncs it, renames it into place and syncs the containing directory on Unix. A failed serialization must preserve the old slot. The [room](ROOM.md) includes a real version 2 checkpoint with a pending request. The checker compares all remaining ticks after migration.

## 3D physics

Run `cargo run --locked --offline -- physics verify games/room/physics.json`. The command rebuilds and replays a 60 Hz world twice and compares named states, active pairs and swept sphere hits at each checkpoint. Use `physics run` for a single run. Build the root workspace with cached Rapier dependencies or omit `--offline` for the first download. The [fixture](../games/room/physics.json) is a standalone simulation.

* Boxes take full side lengths, capsule height includes both ends, positions are centres in metres, Y is up and positive yaw turns +X toward +Z. The velocity field is metres per second for dynamic bodies. Fixed bodies are the default. Use `World::move_platform` before each step for positional kinematics.
* Sweep fractions range from zero at the start to one at the end. Sensors appear in pairs and never block sweeps. Queries between an edit and the next tick use a cached copy of collision state so inspection preserves pending simulation changes. Batch inserts before inspecting large worlds.
* Use `World::walk` with a feet position and one tick of displacement including gravity. The caller retains velocity. The capsule can climb small steps. It does not automatically apply impulses to dynamic objects.
* `cargo test --locked --offline -p gw-physics` covers 287 planar comparisons, capsule movement, fast drops, a rising platform, stack stability, invalid dimensions and inspection before stepping. The integration checker also requires the crate to cross a sensor on tick 30 and settle by tick 300. Cross-machine determinism, terrain seams and network correction remain unqualified.

## Streaming and sound

* Share a `gw_assets::queue::UploadBudget` between import queues. Reset it once at frame start. Use `Queue::claim` for a completed import. The budget counts full kits irrespective of byte size and includes error results that may require fallback uploads. A blocked result stays ready. Frame trace totals and peaks include `kits_uploaded`, `kit_deferrals` and `model_batches`. Deferral counts include repeated attempts.
* `gw_replica::interest::Interest` keeps a generation per announced lifetime and a revision per accepted position. Feed the revision into `motion::Track` to preserve corrections within the same millisecond. Far players use map markers.
The preview mixes voice over music at 48 kHz, stereo, and emits JSON levels. The suite checks speech attenuation, signal presence and headroom. Live sound device behavior needs separate listening checks.

## Rigid scenery imports

Run `cargo run --locked --offline -- cook target/cooked tools/world-viewer/src/bin/room/archive.glb`. Each source has a content ID, hit flag, vertex count and byte count. The engine writes position and RGB triangles in little-endian order and validates the checksum and finite values on read. Preserve source GLBs for skinning, sockets, normals and hierarchy. The versioned recipe covers only rigid geometry. Individual entries above 64 MiB skip caching. Failed writes leave runtime import usable and fail explicit offline preparation. There is no automatic eviction.

To compare costs use `cargo run --release --offline --locked -p gw-assets --example import -- target/bench FILE.glb` and compare the four warm trials. File reading of the source is outside both timings. Each comparison checks equal vertices.

## Asset updates

The version 1 plan maps logical names to importer kinds, files and child recipes. Paths resolve inside the plan directory. Input roles affect the fingerprint. The CLI reads each declared file once and retains its digest. The report lists changed outputs in build order and removed outputs separately. Keep the previous report until the scan and downstream imports succeed. Declared glTF and GLB sources also contribute their external buffer and image references. The command plans work without changing running game resources.

Call `gw_assets::queue::Demand::update` once per frame with all requested keys still missing from the application cache. Continue with an empty iterator when clearing the scene. Each call cancels stale work, shares an upload budget and returns up to one result. Exhausted retries suppress repeated errors until a key leaves demand and returns.

## Dynamic vertex buffers

The landscape renderer retains a destination per stream for HUD geometry, particles, model placements and shadow casters. Each grows to fit the largest observed draw. Matching vertex bytes skip an upload. Both the GPU buffer and last CPU copy live with the landscape. These counters exclude staging, textures, static geometry, uniforms and skinned meshes. Frame probes report allocations and bytes written after warmup. Live traces include cold frames. Use `python3 tools/frame-budget.py --max-stream-allocations 0 REPORT.json` to check for buffer growth in measured full, repeat and orbit passes. For live traces the cap applies separately to each group.

The watcher reports errors once per distinct message and validates every channel before replacing a material. The GPU test runs a malformed save, a corrected material and restoration on the same landscape. The local [gallery](../README.md#local-screenshot-gallery) supports interactive comparisons.

The first group of a window trace includes `first_draw`. The record starts at update and ends after the first presentation call. Its GPU timing arrives asynchronously. Later `frame_ms` values measure intervals between presentation calls. Neither measurement includes physical scanout. Integrated GPUs at 2560×1440 pixels or more by area default to three load-time draws. Other devices default to zero. Set `GW_WARM_SCENE=0` to disable or use `GW_WARM_SCENE=1` through `5` to experiment with full-size offscreen draws at load time. Watch startup cost separately.

## Session recovery and text fields

`gw_replica::recovery` accepts an explicit clock, a finite list of retry delays and one outstanding ticket per recovery. Keep tickets scoped to their recovery. A cancelled or superseded attempt cannot complete it.

`world_viewer::panel::edit::Edit` tracks selection independently of field storage. Single-line input supports pointer placement, Home, End, Shift selection, select all, deletion and replacement. Grapheme boundaries use Unicode segmentation. Clipboard integration and full visual arrow navigation across direction changes remain open. The offline inspector accepts fixed test data through `@sample`, with `@home`, `@end`, `@left`, `@right`, `@select-left`, `@select-right`, `@all`, `@delete` and `@backspace` on an editing field. The semantic report omits field contents.

## Fixed ticks

Use `gamewright::clock::Fixed::new(hz, max_steps)` with elapsed monotonic durations and call simulation once for each returned step. Use `step_seconds` for integration and `alpha` for interpolation between snapshots. `until_next` rounds up to the next nanosecond. Long stalls increment `discarded_intervals` on that frame. Simulation tick IDs advance only for executed steps. Use `primed()` for an immediate first step and `reset()` after changing sessions. Room allows nine steps per frame.

## Native input and window checks

Native input uses `panel::edit::compose::Composition` for temporary text. Switch the native field on focus changes, send `Ime` events to `receive`, then draw with `compose_line`. Route ordinary key edits only while no composition is active. Set the candidate area using the returned physical caret and the current window size. Passwords request the platform password purpose. The platform controls its own candidate window. Preedit remains separate from stored text and disappears on cancellation.

This optional check starts its own virtual display and empty application state. It compares pixels after keyboard input and resizing. The check uses ordinary keys. Native composition events are tested separately with simulated input. A driver that fails surface validation on startup gets one retry with primary graphics backends when automatic selection was enabled. Set `WGPU_BACKEND` to require a particular backend.

## Rig constraints and timed stops

Use `gw_assets::skin::Skin` with an animated palette from the same rig. `joint_position` evaluates a pivot in the pose. `bind_frame` constructs local axes from three authored landmarks. `reach` accepts three consecutive joint names, a target position, a bend guide point and a weight in 0–1. Inputs use model metres. The solver limits the tip to the reachable interval, preserves sampled segment lengths and rotates descendants. Call `orient` after reaching to adjust the final pivot and its children. These constraints target rigid joint rotations. They do not solve full-body collision or apply force.

`Asset::socket` finds a unique tagged meshwright socket. `Skin::mount` aligns that socket with a joint using a transform relative to the bind pivot in model axes. Call before GPU upload. The returned triangle range can drive `Batch::show_triangles` for a trailing prop. This limits a prefix of an indexed mesh across colour, shadows and inspection. The hidden triangles still occupy the bind buffer.

`Route::pause` returns elapsed and remaining seconds at an authored stop. `Pause::weight` smooths both ends. An independent seating case verifies an active seat surface and a return to standing. When server and local support elevations disagree outside the 25–55 cm seat range, the client assumes 43 cm above local support. The isolated test bench is a reference fixture.

## Paths and crowd spacing

`gw_assets::queue::Latest` starts one worker lazily for replaceable work. Submit a closure and replace the previous receiver with the new one. The closure can exit early when `Cancellation::cancelled()` is true. Submitting a replacement drops unstarted work and asks the previous job to stop. Discard the old receiver even after cancellation because it may already contain a result. Worker failure disconnects the receiver. Keep this for disposable computations.

`gw_scene::route::Sample::velocity` uses world units per second. For local presentation, reserve fixed seats and stops, use `formation::Spots` to space shared destinations, then call `formation::passing` with walkers in stable ID order. Return a clear path only after checking terrain and obstacles. The correction is limited to one spacing. Fixed people stay anchored. Blocked or densely crowded paths can still overlap. No routes or task deadlines are rewritten.

## Mixed-script text

`font::shaped::Line` maps logical graphemes to visual positions using OpenType shaping and Unicode bidirectional runs. The desktop viewer includes Noto Sans, Noto Sans Arabic, Noto Sans Hebrew and Noto Sans Devanagari. Test with `python3 tools/check-engine.py --only typography`. It captures the same names at two physical densities. The fallback family is used for the whole shaped line. Simple labels keep the selected style face. Selection uses logical indices and highlights each visual cell. Ligature advance is divided evenly among its graphemes. Right-to-left arrow navigation, platform candidate windows, system font fallback and languages outside these fonts still need testing or implementation. No translated game catalog is bundled.

## Asset diagnostics and preview sheets

From the project root, generate a transparent sheet without a window or GPU. The command creates its cache and replaces the output PNG only after all models have rendered. The output directory must exist.

```sh
cargo run --locked --offline -- preview target/preview-cache 256 target/models.png \
    tools/world-viewer/src/bin/room/archive.glb tools/world-viewer/examples/tide/wheel.glb
```

Each item in the JSON output names the source, the recipe ID, the cache result and its pixel rectangle in the sheet. The grid is row-major. Valid sides are 1 to 1024 pixels. Limit a batch to 4096 inputs and 16 megapixels. The CPU preview uses vertex colours and a fixed orthographic camera. It does not preview animated poses or texture materials.

`gw_assets::preview::load` caches RGBA8 pixels keyed by GLB bytes, size and an importer version. `gw_assets::cache::fixed` checks length and a checksum bound to the recipe. It retries a failed read by rebuilding from the source. Files are published by renaming a completed temporary file. The interactive caller can still render an uncached preview when the directory is unavailable. A strict offline scenery cook requires successful publication. Cache writes can race safely for deterministic output. They do not coalesce work or evict old versions.

Each changed asset in the `gw assets` report now has a `reasons` entry. Follow a child to its recipe for the file, input role or importer change. A prior report containing only IDs can show changed IDs without source attribution.

## Frame inspection

Set `GW_FRAME_TRACE` to a fresh path for each run, because the engine appends JSONL. Play for a few seconds and quit normally to flush the final group.

Publish a trace to the local gallery with `python3 tools/frame_report.py trace.jsonl NAME` and open its frame inspector. The publishing command also prints a JSON summary with the slowest interval, CPU stages and submitted work. Only publish captures intended for local viewing. The service exposes files with simple JSON filenames in `target/frame-profiles` to other processes on this machine. The publishing command filters the input to known measurement fields, counters, stages and mode names. Publishing the same name replaces the prior report. To remove it, delete the published JSON file. Raw traces stay at the path you provided.

A group covers up to 120 intervals with one resolution and mode. The chart uses one-based numbers. The JSON uses zero-based indices. The inspector opens the worst interval in the capture. Compare selects the same group number in another capture when mode, resolution and sample count match. Match scene, input, driver and machine load separately. The main GPU pass overlaps CPU activity. Missing GPU timestamps remain unavailable. The slowest CPU stage describes time spent and does not establish causation.

With `GW_FRAME_TIMELINE=1` the engine stores per-frame counters and stage durations. Default traces save summaries, the worst interval and context around intervals above 20 ms. These sparse charts skip gaps and retain original interval numbers. Only the worst interval has a full CPU breakdown in a sparse group. Tracing itself adds work, especially when a group is serialized. The virtual display and software Vulkan test checks collection and resizing only. Use a real target display for performance qualification.

### Camera obstruction

`CameraProbe::cast` sweeps an upright cylinder through one segment. Pass terrain heights in x/z coordinates. Returning `None` from the callback marks unloaded terrain. Solid contacts are continuous and ground checks sample at the configured spacing with eight bisections on first failure. Use shorter spacing for narrower terrain features. `SpringArm` maintains requested zoom through obstructions while compressing immediately and easing back out.

### Character transport

Run `cargo run --locked --offline -- physics verify games/room/ferry.json` or `python3 tools/check-engine.py --only passenger`. The latter expects the passenger to travel a metre over two platform moves, reach 0.85 m during the jump, reach x = 3.9 m on the pier by tick 60 and stop near x = 4.64 m. The report carries the current per-tick contacts, velocity, support ID and displacement due to support motion. A checkpoint can miss a brief contact.

A physics case may declare `characters` keyed by name. Each names a `walker`, initial `feet` and optional ordered `controls`. The horizontal `velocity` pair is x/z in metres per second and persists through subsequent ticks. A positive `jump` requests upward speed in metres per second on that tick only. Gravity is 9.81 m/s². Call `Character::advance` once per character immediately after each 60 Hz `World::step`. The character tracks the platform by its generation-aware rigid body handle, sweeps carried motion against other solids, applies steering and then resolves gravity. Characters query the scene independently. They do not push one another, impart impulses or inherit horizontal velocity in flight. Rotating platforms, crush resolution and replicated movement need separate checks.

### Trace integrity

Frame groups close on 120 intervals, a resize, a mode change, suspension or ordinary shutdown. A worker processes up to four queued groups plus one pending group. The game thread never waits for a free queue slot during presentation. On ordinary shutdown it drains the worker. An abrupt process kill can lose the tail. If a pending group gets displaced, the next surviving row records `lost_intervals_before`. The CLI budget check and gallery publisher reject those traces. Both display one-based frame numbers within each group. JSONL indices remain zero-based.

### GPU passes

Set `GW_FRAME_TRACE` to a JSONL file path before creating the renderer. On timestamp-capable adapters live timing starts automatically unless `GW_GPU_TRACE=0`. After presenting the frame, call `renderer.trace_gpu(trace)` before `trace.presented(...)`. The call polls for completed results. Reserve `finish_capture()` for synchronized offscreen measurements because it waits for the GPU. For an explicit opt-in from game code, use `FrameTrace::open(path, true)?` and `renderer.enable_live_timing()` before the first draw you want to measure. The renderer returns false if the device lacks timestamps. CPU measurements remain available.

The trace records each available duration on its original draw and reports
distributions for the group. Missing passes have null timings and contribute
no samples. The frame inspector shows the passes for the selected interval.
`tools/frame-budget.py` prints each pass's p95 and sample count.

| Field | Work measured |
| --- | --- |
| `gpu_reflection_ms` | Mirrored view, including its own shadow passes |
| `gpu_shadow_passes_skipped` | Count of main-view shadow passes saved by reusing the reflection's maps on this draw |
| `gpu_shadow_ms` | Primary sun shadow map for the main view |
| `gpu_cascades_ms` | Additional sun shadow maps combined |
| `gpu_local_shadows_ms` | All rendered local shadow cube faces combined |
| `gpu_main_ms` | Start of the main scene through the end of display scaling, including time between passes |
| `gpu_scene_ms` | Main scene including depth, terrain, models, sky, effects and multisample resolve |
| `gpu_post_ms` | Interval from scene completion to HUD start, including enabled post effects and any intervening work |
| `gpu_hud_ms` | Separate HUD pass when post-processing is active. Otherwise the scene includes the HUD. |
| `gpu_scale_ms` | Drawing the finished image into the swapchain |

When both views share shadow maps, the reflection includes their cost once.
Each reused shadow category contributes a 0 ms sample to the main view.
Disabled categories remain null. Each sun map and each local light cube
face counts as one pass in `detail.gpu_shadow_passes_skipped`.

The main interval excludes the preceding shadows and mirrored view.
GPU and CPU work can overlap. Compare pass times on the same slow frame
instead of adding independent percentiles.

Set `GW_FRAME_TIMELINE=1` alongside `GW_FRAME_TRACE` for details on every interval. The readback pool skips timing if all eight buffers are busy. A GPU sample arriving after a group closes can be absent. The frame inspector accepts links of the form `/frames#PROFILE/GROUP/INTERVAL`. If the target lacks details the viewer opens the group's slowest recorded interval. Old traces keep their original main GPU duration.

### External glTF resources

Run `cargo run --offline --locked -- bundle ROOT models/hall.gltf target/hall.glb` to publish a self-contained asset from a trusted local project. The input path is relative to ROOT. The output is relative to the current directory and its parent must exist. The command resolves files inside the project, combines binary buffers with four-byte alignment, rewrites core buffer views and embeds external PNG and JPEG images. It supports local percent-encoded filenames and data URIs. It rejects remote URLs, invalid buffer ranges, compressed meshopt views and output paths that overwrite the document or its references. Validation occurs before replacing the output. The bundle preserves source JSON such as node metadata and animation channels. Combining buffers replaces the original buffer declarations. Image type checks use file signatures. Packaging does not add textured model shading or validate every extension.

`gw assets` follows local glTF buffer and image URIs automatically and reports them under `discovered`. A model in the role `scene` can add `scene/buffers/0` and `scene/images/0`. Embedded resources change the hash of the document itself. Child recipes inherit those changes.

Run `python3 tools/check-engine.py --only bundle` for the meshwright archive test. It extracts the original binary chunk, supplies an external texture, tests selective invalidation and packages the model. It then removes the external inputs, compares node and animation metadata, verifies original binary contents and exercises recovery from a failed repack.

### Local sound sources

Use `Mixer::loop_at` for a persistent mono point source. Retain the returned voice ID to move it, blend occlusion or stop just that sound. Up to 16 independent point loops can coexist with 32 effects and the background layers. A full loop pool returns `None`. Crossfading ambience preserves independent loops. Stopping an entire bus also stops its spatial voices.

Use `Mixer::occlusion(id, amount, fade)` to ramp between direct sound and a low-pass response with 0.35 gain. Compute the amount outside the audio thread. Closed geometry and intervening ground muffle the sound. A step retains its initial obstruction for the duration of the clip. Reflections, wall material, diffraction and binaural rendering remain open.

## Offline network recovery

Run `cargo run --offline --locked -- network verify examples/network/recovery.json` to reproduce a missing row, duplicate, stale snapshot and reordered delivery. Use `network run` to inspect a modified trace before setting expectations. The engine check saves the timeline in `target/engine-check/network.json`. No login, credentials or remote traffic are involved.

Each packet supplies nondecreasing send time `at_ms`, a `frame` containing either a snapshot sequence or an event row sequence, and a delivery rule `via`. An ordered stream uses an independent numeric channel and delay. A datagram has a delay and an optional second delivery time `copy_ms`, both relative to send. The string `"drop"` discards a packet. Ties keep insertion order. These simulate application message arrival, including independent subscriptions and command replies. A single ordered WebSocket still preserves its wire order.

The report sets `through` to null while a coherent view is unavailable. Verification compares a batch drain with polling on each delivery and checks `expect_through` and `expect_gaps`. Gaps count transitions from a published sequence to a missing row. A still-incomplete replacement does not open a second gap.

## Material filtering

The engine builds albedo levels by reducing in linear light, preserves the average vector for normal maps, and averages squared perceptual roughness for GGX. A 16-bit intermediate avoids accumulating the rounding error of the stored 8-bit levels. Run `cargo test --manifest-path tools/world-viewer/Cargo.toml --lib materials::filter` to verify the checkerboard, constant inputs and mean light drift on nine real surfaces from two games. This tests reduction and decoding. It does not measure temporal shimmer or the display’s calibration.

## Controller input

For menu focus use `Controller::poll_menu`. Holding a direction starts repeat after 390 ms and repeats at most once per poll every 105 ms. No button repeats. For movement with simultaneous buttons use `poll_buttons` and `decoder.sticks`. Poll inactive contexts with the active flag cleared. The engine tracks releases and requires neutral sticks on reentry. Unmapped buttons carry Linux joystick indices. The physical layout varies by device.

Left and right select a walk reward. Confirm commits it separately. Inventory still checks whether the view is current and whether a request is pending. The current profiles support swapping confirm and back. Extra button indices are fixed. Physical device testing is still outstanding.

## Narrow passages and occupied goals

The local `gw_scene::navigation::passage::Passage` schedules one follower at a time. Callers own waiting positions outside the swept lane, queue IDs in stable arrival order, and supply a collision predicate and travel distance each simulation tick. Closing prevents new admissions. A newly blocked occupant keeps the lane until it can leave or the game removes it. Repeating a request cannot change its priority. This facility is for local simulation.

Run `cargo test -p gw-room --test passage` for twelve alternating trips through the authored entrance.

Use `Navigator::route` for exact destinations. Use `Navigator::approach` when an occupied marker allows a nearby endpoint. Up to sixteen rings share a single expansion budget. The search favours short routes and adds twice the remaining distance to the marker to candidate costs. It does not move an exact map pin. `cargo test -p gw-scene --test approach -- --nocapture` exercises a 400-obstacle river crossing and compares 90 indexed and exhaustive sweeps.

### Turning platforms

Run `cargo run --offline --locked -p gw -- physics verify games/room/turntable.json` or `python3 tools/check-engine.py --only turntable`. The example follows two riders on the same platform through a partial turn. Compare their support, blocked carry and penetration flags at ticks 3, 4 and 25. The platform translates and yaws about its center. Each rider follows a subdivided arc with a target chord error of 2 mm and a limit of 256 segments per step.

For a lift that must stop when a passenger would be trapped, use `protect_passengers` on the world before stepping it, or add `"protect_passengers":["lift"]` to the scenario. The preview tests the proposed movement against current solids. It cannot anticipate subsequent changes to those solids or independent rider input.

### Particle cues

Edit [arrival.json](../tools/world-viewer/effects/arrival.json) and run this command from the project root. Once built, `tools/world-viewer/target/debug/effect` accepts the same arguments directly.

```sh
cargo run --manifest-path tools/world-viewer/Cargo.toml --offline --locked --bin effect -- \
  tools/world-viewer/effects/arrival.json --ticks 26 --png target/arrival.png
```

Leave off `--png` to simulate without a graphics device. Set `--speed 1` to move the source at one metre per second along X. Try `--budget 8` to inspect overflow. The JSON report gives a conservative capacity estimate, peak and final live counts, dropped births and whether more particles can appear.

Version 1 supports up to 32 layers. Set a burst count, a rate in births per second, or both. Delay, optional duration and individual particle lifetime are in seconds. Duration limits the continuous stream. An omitted duration lets it run until the caller stops advancing that source. Offsets and radii are in metres, velocity and scatter in metres per second, acceleration in metres per second squared. Radius interpolates between the two endpoints. Colours are linear RGBA. Values above one are allowed for RGB.

Parse with `particles::cue::Cue::parse`, call `play` with an initial position and seed and retain the playback. Advance the shared pool once per frame before ticking each playback with its new position and elapsed seconds. A finished playback can be discarded immediately. Existing particles continue in world space. The renderer presents these in the perspective camera.

### Linux package and rollback

`python3 tools/check-engine.py --only packages` builds the Lantern Archive in a temporary install root. The test records a save, installs a content update, resumes the saved route, rolls back and resumes again. This runs on the build host. It does not establish compatibility with another Linux distribution.

For a separate local install, build the game and point the package tool at its binary.

```sh
cargo build --locked --offline --manifest-path tools/world-viewer/Cargo.toml --release --bin room
python3 tools/game_package.py build games/room/package.json tools/world-viewer/target/release/room target/room.zip
python3 tools/game_package.py install target/room.zip target/games/room
python3 tools/game_package.py verify target/games/room
```

Install a later package into the same root. `python3 tools/game_package.py rollback target/games/room` selects the previous verified release. Launch through `current/play`. Keep saves and user settings outside the release directory. Installing the same bytes again reuses the current release if it passes verification. Earlier releases are retained locally, so reserve disk space for them.

A project specifies its game ID, version and destination-to-source mappings. Source paths are relative to the specification. The builder adds the executable as `play` and records the build host's Linux architecture. Use native binaries built for that host. A new release is staged and checked against the SHA-256 manifest before the installer switches the current symlink. Only use trusted builds. The archive is unsigned and depends on the host graphics and audio stack. Font notices are included. A full dependency license audit and clean machine tests remain open.

### Alternate renderer

Add `--gl` to a full run or use `python3 tools/check-engine.py --gl --only opengl`. The five concurrent tests exercise resize, a mirrored sprite, material replacement, depth and canvas reuse. On wgpu 24, GLES can infer a cube map for square arrays with a multiple of six layers. It can also infer a plain 2D texture for a single sprite layer. The renderer reserves a spare layer in those cases. Headless primary rendering shares one graphics instance while individual renderers keep separate devices. The process samples primary backend options at first use.

The OpenGL check also draws rectangular lights and world prefabs, compares
trimmed and full shadow maps with planar reflection, runs the live GPU
trace and verifies that a volume disappears when stopped. Shadow filters
read the same depth views through comparison samplers and unfiltered float
bindings. The latter let GLSL fetch individual depth values. With OpenGL
4× MSAA, ambient occlusion, lens effects and volumes share a single
additional depth draw when needed. The check covers focus and camera cuts
at both sample counts and smoke visible through a painted cutout.

The [indirect light test](SHOWCASES.md#twin-gates-and-indirect-light)
uses an odd-sized frame, with and without MSAA. It moves an emissive
panel, changes its colour, blocks its light with a wall, switches quality
and checks that removing the panel leaves no bounce in temporal history.

### Save interruption

`python3 tools/check-engine.py --only save-interruption` starts a room session with a pending door action at tick 50. A helper begins overwriting a copy of its save in a temporary directory. After partial output reaches disk, the test terminates that helper and starts a fresh room process with the published slot. It compares every subsequent recording row, checks a replacement checkpoint at tick 51 and repeats the comparison. The test covers process death during serialization. It does not simulate power loss, disk failure or filesystem rollback.

Use `gamewright::save::Writer::new(max_pending, max_bytes_per_snapshot)` to move file writes, sync and publication to a single background thread. `submit` serializes the borrowed snapshot immediately. `poll` collects completed writes in order. A full queue reports `WouldBlock` without serializing. `flush` waits through the last accepted job and reports the first remaining failure. Dropping the writer joins its worker. Use an explicit flush to observe errors.

### 2D physics

Run `cargo run --locked --offline -- physics2d verify examples/station/dynamics.json`. The [scenario](../examples/station/dynamics.json) combines a scanner, a moving support, two dynamic bodies and a swept disk probe. Enable the `planar` feature of `gw-physics` for an engine client. The station check uses the same merged walls and boundaries as navigation and disk sliding. One tile is one metre. Positive Y points down and angles increase clockwise. Put the map filename relative to the scenario and use # for walls.

Open the station trace with the local gallery running. Click a contact to jump to the tick it started or ended. The path shows the selected body's last 50 ticks. Use the timeline arrows to advance individual ticks. To share another local trace with the viewer, run `gw physics2d trace path/to/scenario.json > target/physics-replays/example.json`. The viewer displays all bodies defined by the scenario and the map's fixed obstacles. It reads supplied traces, with no game process required.

The command accepts ordered impulses, platform poses, joint releases and removals. Commands precede the solver step at each numbered tick. Tick zero represents initial poses before contact detection. Verification repeats the simulation in the same process. Sensors report intersections sampled at fixed steps. Fast crossings between ticks can require an explicit sweep.

### Terrain material cache

Set `Renderer::material_cache` to a writable directory or use `GW_MATERIAL_CACHE`. An empty environment value disables storage. Each entry keys the three original inputs, dimensions and filter version. It stores the complete RGBA8 mip pyramid with a checksum. A missing or damaged entry is rebuilt independently. A read-only destination can still render. The cache has no automatic pruning.

### Standing on uneven ground

Use `gw_assets::skin::Skin::plant` after sampling a pose. Provide two consecutive hip, knee and ankle chains, model-space bend guides, support height relative to the nominal floor and a blend weight. Apply the returned vertical offset to the rendered instance. Missing support, excessive step height or unreachable feet leave the palette unchanged. Smooth slopes tilt the shoe. A sharp discontinuity keeps it level.

`Skin::posed_positions` evaluates four influences on the CPU for offline checks. Tests measure the lowest mesh vertex on each side of the body for two rigs at three headings. They cover a step and an inclined plane. Full walking contact and moving supports remain open.

### Running and jumping

`gw_scene::gait::Jump::advance` integrates the vertical arc against a supplied floor and optional ceiling in metres. Subtract the character height from the roof before supplying the ceiling. Horizontal collision still blocks low obstacles. Walking off a ledge without jumping still follows the ground.

### Incremental asset packages

From the root run

```sh
cargo run --locked --offline -- assets build PLAN.json target/pack
cargo run --locked --offline -- assets verify target/pack
```

The build scans the plan, hashes source bytes, discovers linked buffers and images, bundles glTF documents as GLBs and stores other inputs unchanged. It prints the generation, rebuilt, reused and removed nodes and number of objects written including the index. Verification checks every referenced file without requiring the original sources. Keep the complete output directory together. Use a trusted local destination.

`gw_assets::package::Package::open` pins the active index. Follow roles with `child` and fetch checked bytes with `load`. An update publishes the active pointer last. Existing readers can finish using their pinned version. Orphaned and earlier objects remain on disk. The builder currently holds source bytes in memory. It verifies content integrity, with no signing or semantic validation of arbitrary raw files.

### Camera tracks

Run `gw camera TRACK.json 0 900 1700` to validate a track and read its camera frames and cue times as JSON.

Use metres with Y up. Each key has an eye and a target plus its outgoing transition. Use `cut` to hold until the next key, `linear` for constant speed, `ease` for smooth starts and stops, or `curve` for continuous motion through adjoining curved segments. The engine exposes elapsed markers to the caller. Seeking suppresses crossed cues. The camera does not automatically avoid scenery along authored tracks.

### Walking on uneven ground

Use `gw_assets::skin::Skin::walk_cycle` for an alternating walk. Pass model-space cycle length, clearance, phase in radians, stride weight, local X/Z direction and the same support query as standing. A planted ankle tracks the world at full weight and constant heading. The lifted foot samples the floor under takeoff and landing. Both legs constrain pelvis height. Unreachable or missing support returns no adjustment and leaves the input palette intact. It limits lateral crossover during strafing, which allows lateral slip. The result only changes the rendered pose.

Compare swing and contact. The test `walking_contacts_hold_on_stairs_and_grades` checks both hero rigs at 72 intervals per stride. Across three scale, direction and yaw combinations and two surfaces, maximum planted ankle movement between samples was below 0.001 mm. Largest vertical change across a 16 cm step fell from 173.0 to 23.7 mm per sample. This measures ankle positions on a prescribed path. No equivalent bound is established for changing direction, contact under toes or starting and stopping.

Use `gw_scene::gait::Gait::advance_at` to align contact cues with the stride. Automated checks cover 30, 60 and 144 Hz, several contacts during a long tick, and a single contact on landing.

### Starter projects

The `gw new NAME` command creates a new standalone Rust project. Its Cargo manifest refers to this checkout via an absolute path. Set `GW_ENGINE_ROOT` to point a relocated CLI at an engine checkout. The generator refuses an existing folder.

Each new project carries `ENGINE.md`, a one-page reference to every engine call a small 2D game needs, so that an assistant or a person can build on the starter without reading engine source. It covers the `Game` trait, `Input::holding` for scripted runs, the drawing calls, design units against exact frame pixels (`ui.frame()`, `ui.pixel(point)`, `ui.pixel_size()`), `overlay::srgb(0xRRGGBB)` for exact colours, fonts, and `arcade::frame(&game, [width, height])` for a picture without a window. The starter's `--shot OUT.png [WIDTH HEIGHT]` uses that call. `cargo test --test resolution an_offscreen` checks that a rectangle placed on whole pixels has exact edges and the exact sRGB colour at three frame shapes.

Run `python3 tools/check-engine.py --only starter --window` for generation in a fresh directory, existing-file protection, offline build, the winning route, five renders and an intentional mismatch at tick 80. The window test requires Xvfb and the other Linux window tools. The test shares compiled viewer dependencies. It does not measure cold installation or build time. The first Cargo build resolves dependency versions and writes the generated project's lockfile.

From the checkout run `cargo run -- project PATH` to list starter controls, scenario assertions and file hashes. From the generated project run `cargo run -- --record flight.json` and close the window to finish. Use `cargo run -- --replay flight.json final.png` to replay every tick, check state and capture the first difference or final frame. Back in the checkout run `cargo run -- timeline PATH/flight.json /position/0` to list changes in the horizontal position. Two trailing tick numbers restrict the range.

Recording is opt-in for arcade projects. It stores game inputs and state in memory up to 100,000 entries. Replay accepts files up to 64 MiB. The recording omits window size and focus events. The X11 starter test exercises a real movement and restart, inspects the timeline and checks that changing one expected value reports the first divergence.

### Local lights and post-processing

`Landscape::lights` takes point lights and spotlights. Add area lights to `Landscape::rect_lights`. The renderer selects the 64 local lights whose reach comes closest to the player across these lists, world scenes and effects. They light terrain, models and characters by day and night.

For a warm strip three metres overhead, add one rectangle when setting up the scene.

```rust
use glam::{Vec2, Vec3};
use world_viewer::lights::RectLight;

scene.rect_lights.push(RectLight::new(
    Vec3::new(0., 3., 0.), Vec3::NEG_Y, Vec3::Z,
    Vec2::new(4., 1.), 8., Vec3::new(5., 4., 3.),
).shadowed());
```

The arguments are centre, emitting normal, up, full size in metres, range in metres and linear RGB radiance. Range falls off smoothly to zero from the nearest point on the panel. Larger panels illuminate more of a room at a given radiance. Use `.two_sided()` for a hanging sign or translucent partition. Degenerate panels are ignored in Rust and rejected by the [world scene loader](WORLD-SCENES.md#components).

Diffuse lighting integrates the part of the rectangle above the surface horizon. A roughness map gives polished surfaces a shaped highlight with an approximate glossy response. The [lighting study](SHOWCASES.md#rectangular-area-lights) shows how panel size and orientation read on three materials. The numerical reference in `tests/paint.rs` checks the diffuse response, including a partially visible panel.

**Many lights.** Each frame the chosen lights are sorted into a grid of 4 m cells covering 256 m of ground around the player, and a pixel weighs only the lights whose range touches its cell. A light costs frame time where it shines and almost nothing elsewhere, so a town of short-range lanterns is cheap and one light with a very long range is not. The grid changes no pixel: every lighting check picture is byte-identical with and without it.

**Shadows.** Call `.shadowed()` to let models and characters block a local light. The two highest-ranked marked lights cast shadows each frame. Other lights still illuminate surfaces. Each caster draws nearby models six times into a 512-texel depth cube, so keep its range to the room it lights. A panel uses one cube at its centre. Widening the panel changes its illumination and reflections while the shadow stays hard. Textures with an alpha cutoff cast shadows with their holes. As with the sun, the ground receives shadows and casts none.

**Flames.** `particles::Flame::new(at, height)` is a fire that keeps burning at a point: about 0.12 m high in a lantern, 0.4 on a torch, 0.9 in a hearth. Call `scene.particles.advance(dt)` once a frame and then `flame.tick(&mut scene.particles, dt)` on each flame. `flame.light(range, colour)` is a point light that flickers with it, and takes `.shadowed()` like any other. A flame keeps at most 16 particles alive, and the scene's pool holds 2,048. Set `flame.flicker = 0.` for a steady light, which is what a player who asked for reduced motion should get.

**A flame's colours.** A flame is a body, the tongues that rise and thin out, and a heart, the bright core low in it. The game sets both:

| Field | What it is | Default |
|---|---|---|
| `flame.color` | The body's colour, linear light | (1.9, 0.62, 0.13) |
| `flame.heart` | The heart's colour. `None` is the body's times (1.6, 3.5, 5.5). | `None`, which with the default body is (3.04, 2.17, 0.715) |
| `flame.heart_size` | The heart's width against the usual: 0.5 is half as wide, 0 is a flame with no heart | 1 |

The default heart is a yellow well above display white. Drawn plainly it clips to a warm yellow. Under a filmic tone curve with bloom it turns white, and a white core in soft blobs reads as steam. Darkening the body does not cure that, because the unset heart keeps three and a half times the body's green and five and a half times its blue. A fire that should stay orange-red wants a heart with little green and next to no blue, bright in red only. `Flame::new(at, height).embers()` is that fire ready-made: body (1.5, 0.26, 0.03), heart (2.2, 0.48, 0.05) at 0.7 of the usual width. A heart colour that is not a number or is below zero, and a size that is not a number, fall back to the usual.

`a_fire_keeps_the_colours_the_game_gives_it_under_a_grade` in `tools/world-viewer/tests/lighting.rs` burns a 0.9 m hearth in a dark hall under ACES at exposure 1.12 with bloom from 0.75 and saturation 1.3, and counts the pale pixels around it: 2,813 with the default flame, 1,539 with its body at half, none with `embers()`. Its frame, `hearth-fire.png`, joins the visual history. `the_game_sets_the_heart_and_the_body` in `particles/flame.rs` checks that only the colours and the heart's width move.

**Interiors.** Set `Landscape::interior = Some(Interior::new(background, ambient))` when the player enters a cave, hall or chamber, and `None` on the way out. `background` is drawn wherever no surface is. `ambient` is the light that reaches every surface: colour times strength. Both are linear RGB, and `Vec3::from(overlay::srgb(0x17141a))` converts a hex colour. `.with_fog(Fog::Density { color, per_metre })` is exponential fog, as Godot's density, and `Fog::Between { color, start, end }` runs from clear to solid between two distances from the eye. `interior.sun` lets a share of the outdoor sun and its shadows in, and starts at none. While an interior is set the sky, the time of day, the night shading, the weather and the rain are not drawn. Lamps, lights and flames work as outside. The background is not fogged, so give both the same colour for a room that fades into the dark.

A scene with no lights and no interior draws exactly as before: every earlier check picture without lights is byte-identical. The three lit night frames moved by one 8-bit level in one to three pixels, because the larger shader rounds differently.

`Renderer::enable_post(post::Settings)` gives 3D scenes a 16-bit float target, bloom, a tone curve (clamp, Reinhard or ACES), exposure, saturation, contrast and vignette. Call it before building the scene renderer. The HUD is drawn after the chain in its own pass, so text and panels neither bloom nor shift colour. Without the call nothing changes and no extra memory is used.

**Ambient occlusion.** Darkens corners, folds and places where objects meet the ground, computed from the scene's depth buffer (`R32Float` linear depth at half resolution up to 1.5 MP and integer-step downsampled to ~640 × 400 on larger frames) with an 8-sample 2×2 rotated disk using a 3D view-space range check and 22-texel screen cap, a two-pass 3-tap depth-aware blur and bilinear compositing inside the existing post pass before bloom and the tone curve. Call `Renderer::set_occlusion(Some(post::Occlusion::default()))` to turn it on and `set_occlusion(None)` to turn it off; `Renderer::occlusion()` reads the current setting. It can change per frame, defaults to `None`, and only takes effect while the post chain is enabled. Non-finite fields fall back to their defaults and finite values clamp to sane ranges (`radius` 0.05..=8, `strength` 0..=1, `reach` 1..=4000).

| Field | What it sets | Default |
|---|---|---|
| `radius` | How far around a point other surfaces shade it, in metres | 0.6 |
| `strength` | Share of colour taken at full occlusion (0 none, 1 darkest) | 0.6 |
| `reach` | Distance from the eye in metres by which occlusion has faded out | 80 |

With `None` no extra pass runs and every frame stays byte-identical. Open flat surfaces (including grazing ground and flat walls at 30–70 degrees or 40 m away), the sky, the HUD and geometry past `reach` are left alone, and the 3D range check prevents dark halos around near silhouettes. Limits: it is screen-space only, so nothing off screen or behind another surface can shade; see-through surfaces and particles write no depth and inherit the occlusion behind them, though bright HDR pixels (such as fire cores above 1.6 linear) roll off occlusion so flames are not visibly dimmed. On the OpenGL fallback (`WGPU_BACKEND=gl`) with 4× MSAA, an extra single-sampled depth-only pass of the solid scene is drawn (so the cost there is higher) and cutout foliage does not take part. Measured on AMD Radeon Graphics (RADV REMBRANDT, Radeon 680M) at 1920 × 1200 (`cargo test --release --test occlusion cost_of_occlusion -- --ignored --nocapture`, paired alternating rounds): 4× MSAA 7.05 ms off / 8.41 ms on (+1.78 ms paired delta; split: 0.59 ms depth extract, 0.35 ms AO, 0.24 ms blur, 0.60 ms composite) and 1× MSAA 5.98 ms off (+1.27 ms paired delta; split: 0.24 ms depth extract, 0.51 ms AO, 0.11 ms blur, 0.41 ms composite). `python3 tools/check-engine.py --only occlusion` runs ten pixel tests in `tools/world-viewer/tests/occlusion.rs` (Vulkan and `WGPU_BACKEND=gl`): holding still while the camera drifts a fifth of a pixel a frame (under 0.5% of shaded pixels change by more than 10 levels, and the total by under 1%), contacts and inner corners, open surfaces and flat walls at 0–70 degrees and 40 m with zero difference, no halo beside a near post, distance fade, byte-identical off and repeatable still frames, 1× and 4× MSAA, untouched HUD, fire and see-through in a corner, and the side-by-side preview `ambient-occlusion.png` (1920 × 600).

Run `python3 tools/check-engine.py --only lighting`. It checks on real pixels:

- A point light fades outward and stops at its range, a spot stays inside its cone, and a 65th light drops the farthest one.
- Behind a post the floor is exactly as dark as with no light, the open floor is exactly as bright as without shadows, a shadow follows its caster, two lights cast in one frame and a third does not until the player stands beside it.
- A room's background is the colour asked for to the digit, twice the ambient light is twice as bright, a green room shows no red or blue, and night, dusk, rain and the sun stay outside until `sun` lets a share in.
- Fog between two distances leaves near surfaces untouched and hides far ones completely, and fog by density thickens with distance.
- Each lantern carries a flame, and leaving the room gives the outdoor frame back exactly.
- Neutral post settings match the plain frame within two levels, a white HUD panel is unchanged by bloom and the chain survives a resize.

Nine frames join the visual history. `cargo test --test lighting` passes the same four tests on the OpenGL backend with `WGPU_BACKEND=gl`. `a_cutout_opens_the_surface_and_its_shadow` in `tests/paint.rs` covers a lamp's shadow through a texture with holes, and that a floor does not shade itself.

On the Radeon 680M with 4× MSAA the night courtyard test scene costs, per frame:

| Scene | 1920 × 1200 | 3440 × 1440 |
|---|---|---|
| No lights | 5.1 ms | 8.8 ms |
| Eight lights | 6.5 ms | 12.0 ms |
| Eight lights, two of them casting shadows | 8.5 ms | 14.0 ms |
| Sixty-four lights over the yard | 11.0 ms | 21.9 ms |
| Eight lights, as a room with fog | 7.0 ms | 13.5 ms |
| Eight lights through the neutral post chain | 7.4 ms | 13.9 ms |
| Eight lights with bloom and ACES | 9.2 ms | 16.3 ms |

Two shadow-casting lights cost about 2 ms here, with fourteen small models in range. The table was measured before the light grid, on a quiet machine. With the grid, measured in alternating rounds against the old loop while a game was running on the same GPU, sixty-four lights cost over the unlit frame:

| Sixty-four lights with an 8 m range | 1920 × 1200, before | with the grid | 3440 × 1440, before | with the grid |
|---|---|---|---|---|
| Packed 5 m apart in the yard | 12.8 ms | 4.9 ms | 23.7 ms | 7.2 ms |
| Spread 20 m apart, as lantern posts | 11.2 ms | 1.1 ms | 20.4 ms | 0.4 ms |

Eight lights cost the same as before within the noise of that run. These are wall times for offscreen frames of a small scene, from `cargo test --test lighting -- --ignored --nocapture`.

### Long views

Two fields on `Landscape` keep views out to a kilometre within the frame budget and free of far depth flicker. Their defaults preserve earlier frames to the byte.

| Field | What it sets | Default | Sensible game values |
|---|---|---|---|
| `near_distance` | Walk camera near plane in metres, clamped to `0.02..=2.0` (non-finite falls back to `0.06`). Overhead (`Sight::overhead`) and `Camera::Map` keep their own projections. | `0.06` | `0.25` to `0.5` m for third-person cameras |
| `cull_below_pixels` | Minimum bounding-sphere diameter in frame pixels (camera pass) and shadow-map texels (sun passes), clamped to `0..=64` (non-finite falls back to `0`). | `0.` (off) | `1.5` to `3` pixels |

**Depth precision.** The walk camera uses standard `[0, 1]` 32-bit float depth with a 1.08 rad vertical field of view. At distance `d` metres, one depth step spans about `d² / (near_distance × 16_777_216)` metres:

| `near_distance` | 240 m | 1 km | 1.5 km |
|---|---|---|---|
| `0.06` m (default) | 5.7 cm | 1.0 m | 2.2 m |
| `0.25` m | 1.4 cm | 24 cm | 54 cm |
| `0.5` m | 0.7 cm | 12 cm | 27 cm |

Two far surfaces closer than one step can round to the same depth and stripe against each other. Moving `near_distance` out clips anything closer than that plane to the eye (for example, a prop 0.3 m in front of the eye is clipped at `near_distance = 0.5`).

**What culling skips and never skips.** When `cull_below_pixels > 0`:

- Camera pass: skips an in-frustum bounded instance whose bounding sphere diameter `2 × r` covers fewer than `cull_below_pixels` vertical frame pixels at its Euclidean distance `d` from the eye (`2 × r × (height / 2) × proj.y_axis.y / d`). Using the rendered frame height and vertical projection scale keeps the pixel threshold consistent across resolutions, and using Euclidean distance to the eye prevents popping when the camera turns in place.
- Sun passes: skips an in-frustum bounded caster whose bounding sphere diameter `2 × r` is smaller than `cull_below_pixels` texels of that sun map (`48 / 2048 = 2.34 cm` in the near map; `(2 × half) / 2048` in each far cascade, or `9.6 cm` and `39.1 cm` at `shadow_reach = 400`). Each sun map tests on its own, so a small prop skipped in a far cascade still casts in any nearer cascade that contains it.
- Local-light shadow passes (`VisibleBatches::near`) are unchanged.
- Never skipped: any batch with `radius == None` (skinned `Animator` and `Crowd` batches), and any instance whose bounding sphere contains the eye (`d <= r`), in both camera and sun passes. At `0.`, no in-frustum instance is skipped.

**Stand-in models.** A batch can attach one or more simpler meshes to draw in place of its full mesh when an instance is small on screen:

- Call `batch.with_stand_in(stand_in, below_pixels)` (and `batch.stand_ins()` for the count). Call it again with a lower `below_pixels` to add a coarser level, coarsest last. A stand-in shares the parent batch's placements (its own are ignored) and may be another kind, such as a plain mesh standing in for a painted or smooth one.
- Thresholds clamp to `0..=4096`; `0` and non-finite values mean the stand-in is never used and are ignored. A later stand-in whose threshold is not lower than the previous one is ignored. Size uses the full-detail mesh's bounding sphere diameter in vertical frame pixels (`2 × r × (height / 2) × proj.y_axis.y / d`, the same formula as `cull_below_pixels`) at straight-line distance from the eye, so turning in place never switches a mesh.
- Walk camera pass: draws the full mesh, or the coarsest stand-in whose threshold the instance is under. `cull_below_pixels` still skips instances smaller than that.
- Sun shadow passes (near and far cascades): draw the same mesh the walk camera rule picks by eye distance (including casters behind the camera), so an object and its shadow switch together. The texel-size skip stays.
- Local-light shadow passes (`VisibleBatches::near`), overhead cameras (`Sight::overhead`) and `Camera::Map` always draw the full mesh. With no stand-in set, draw calls, buffers and pixels stay unchanged to the byte.
- Never uses a stand-in: any batch with `radius == None` (skinned `Animator` and `Crowd` batches), which also cannot be passed as a stand-in, and any instance whose bounding sphere contains the eye (`d <= r`).
- `Landscape::inspect_pixel` picks against the drawn stand-in mesh and still returns the parent batch, original instance index, source and transform.
- `Sample::stand_in_instances` and `Sample::sun_stand_in_instances` count instances drawn as stand-ins (and appear in `Landscape::probe` JSON); `visible_triangles` and `shadow_triangles` count the triangles of the mesh actually drawn.
- Measured on AMD Radeon Graphics (RADV REMBRANDT) at 1920 × 1200 with 4× MSAA, 6,000 trees of 1,496 triangles each over an 800 m view (`draw_distance = 850`, `shadow_reach = 400`, `cull_below_pixels = 2`, `near_distance = 0.25`) across six interleaved rounds (`cargo test --release --test detail cost_of_stand_ins -- --ignored --nocapture`):

| Stand-in | Median (p95) | Camera stand-ins | `visible_triangles` | Sun stand-ins | `shadow_triangles` |
|---|---|---|---|---|---|
| None | 51.8 ms (57.0 ms) | 0 / 6,000 | 8,976,000 | 0 / 4,067 | 6,084,232 |
| 24-triangle box at 80 px | 19.3 ms (20.9 ms) | 4,832 / 6,000 | 1,863,296 | 1,985 / 4,067 | 3,162,312 |

- `python3 tools/check-engine.py --only detail` runs nine pixel tests in `tools/world-viewer/tests/detail.rs` (Vulkan and `WGPU_BACKEND=gl`): unchanged defaults at `0` and `NaN` plus overhead full detail, red-to-blue switch distance matching `2 r × focal / d = 40`, two-step stand-ins, painted and smooth batches with plain stand-ins (and a plain batch with a painted stand-in), shadow shape changing with the stand-in (including casters behind the camera), `cull_below_pixels` winning and skinned batches left alone, turning in place without switching, `inspect_pixel` reporting the parent batch and instance, and `stand-ins.png` (1920 × 600) showing round-crowned trees out to 600 m with the stand-in band tinted on the right.

**Sample counters.** `Landscape::draw_sampled` takes `&mut landscape::Sample` and records `visible_instances`, `skipped_instances`, `stand_in_instances`, `sun_instances`, `skipped_sun_instances` and `sun_stand_in_instances` alongside the existing triangle and HUD fields (`Landscape::probe` includes the same six keys in its JSON runs). The `skipped_*` fields count only in-frustum instances omitted by `cull_below_pixels`; existing counters keep their meanings. `Landscape::inspect_pixel` applies the same near plane, pixel threshold and stand-in selection as the walk frame it inspects.

**Cost.** Measured on AMD Radeon Graphics (RADV REMBRANDT, Radeon 680M) at 1920 × 1200 with 4× MSAA, 30,000 faceted 30 cm stones (192 triangles each) and 600 houses over an 800 m view, `draw_distance = 850`, `shadow_reach = 400`, `near_distance = 0.25`, across six alternating rounds while another GPU workload was active (`cargo test --release --test distance cost_of_long_views -- --ignored --nocapture`):

| `cull_below_pixels` | Median (p95) | Camera drawn / skipped | Sun drawn / skipped | `shadow_triangles` |
|---|---|---|---|---|
| `0.0` (off) | 61.4 ms (68.7 ms) | 30,600 / 0 | 20,347 / 0 | 3,830,304 |
| `1.5` px | 25.3 ms (28.9 ms) | 6,466 / 24,134 | 4,884 / 15,463 | 861,408 |
| `3.0` px | 17.7 ms (18.7 ms) | 3,018 / 27,582 | 3,092 / 17,255 | 517,344 |

**Limits.** Both culling and stand-in switching are hard cutoffs with no alpha cross-fade: an instance switches mesh at its `below_pixels` threshold and disappears below `cull_below_pixels`. The game supplies each simpler stand-in mesh; the engine does not simplify meshes or build impostors.

**Check.** `python3 tools/check-engine.py --only distance` runs six pixel tests in `tools/world-viewer/tests/distance.rs` (Vulkan and `WGPU_BACKEND=gl`):

- `the_defaults_draw_what_they_always_drew`: untouched fields, explicit `0.06` / `0.`, `NaN`, and out-of-range clamps match to the byte, with zero skipped instances;
- `a_closer_near_plane_stops_far_surfaces_flickering`: two flat slabs 0.3 m apart at 900 m stripe at `0.06` and show only the front slab at `0.5`, while a 1 m prop draws and a 0.3 m prop clips;
- `things_too_small_to_see_are_skipped_and_nothing_else`: stones from 7 m to 800 m and houses at 600–800 m skip only far sub-2-pixel stones, keep every house, near stone, `radius: None` batch and eye-enclosing instance, match the near region byte for byte, and differ across the full frame by only isolated pixels;
- `small_casters_leave_far_shadow_maps_only`: at `shadow_reach = 400`, a 10 m stone still casts in the near map, a 200 m stone leaves the far cascade, and a 220 m house still casts;
- `culling_does_not_pop_as_the_camera_turns_or_moves`: walking toward a stone crosses `0 -> 1` once without flicker, and yawing in place around the threshold never pops;
- `preview_of_long_view_cost`: keeps `long-view.png` (1920 × 600), a wide village and 8,000 stones with culling off on the left and `2` pixels on the right, each captioned with the instances drawn and the instances sent to the sun's shadow maps.

### Sun shadows at a distance

By default the sun casts shadows from one 2048 × 2048 depth map covering a 48 m square around the player (24 m half-width, 2.3 cm per texel). Anything farther from the player casts no sun shadow.

A game with long views sets `Landscape::shadow_reach`, the horizontal half-width in metres. It clamps to 24..=1024; a non-finite number falls back to 24. `Landscape::shadow_cascades()` reports how many 2048 × 2048 sun maps are drawn each frame (1, 2 or 3).

**Cascade split.** Cascade 0 is always the 24 m map (2.3 cm per texel). Beyond 24 m the renderer draws one or two extra layers into a 2048 × 2048 two-layer depth array:

- Up to 24 m: 1 cascade (`24 m`).
- Above 24 m to 120 m: 2 cascades (`24 m`, `reach`). At 100 m cascade 1 has 9.8 cm texels; at 120 m, 11.7 cm.
- Above 120 m to 1024 m: 3 cascades (`24 m`, `sqrt(24 × reach)`, `reach`), so both steps share the same resolution ratio. At 400 m cascade 1 covers 98 m (9.6 cm texels) and cascade 2 covers 400 m (39.1 cm texels). At 1024 m cascade 1 covers 157 m (15.3 cm texels) and cascade 2 covers 1024 m (100 cm texels).

Each far cascade snaps its origin to whole texels in light space so shadow edges do not crawl as the player walks. Cascades blend smoothly across the outer fifth of each inner map, and far cascades use a 4-tap PCF filter with depth bias (1.5 texels) and normal offset (2.6 texels) scaled to each cascade's texel size.

**Default unchanged.** At `shadow_reach == 24` no extra shadow passes run, the shader takes its original near-shadow path, and every existing check picture stays byte-identical. With far cascades enabled, pixels well inside the near 24 m map keep the exact same shading as the default.

**Cost.** Measured on AMD Radeon Graphics (RADV REMBRANDT, Radeon 680M) at 1920 × 1200 with 4× MSAA and 625 casters across 720 m (`cargo test --release --test shadows cost_of_far_shadows -- --ignored --nocapture`):

| `shadow_reach` | Cascades | Median frame time |
|---|---|---|
| 24 m (default) | 1 | 14.2 ms |
| 100 m | 2 | 14.7 ms |
| 400 m | 3 | 16.1 ms |

The two-layer 2048 × 2048 depth texture takes 32 MB on the GPU, whether or not the game asks for far shadows.

**Limits.** Enable `Landscape::terrain_shadows` to cast from terrain across the sun cascades. It defaults to off. Models still cast independently. Shadow sharpness falls with distance as each cascade covers a wider square. An `Interior` skips all sun cascades unless `sun > 0`.

**Check.** `python3 tools/check-engine.py --only shadows` runs eight pixel tests in `tools/world-viewer/tests/shadows.rs` (Vulkan and `WGPU_BACKEND=gl`):

- `terrain_ridge_casts_near_and_across_cascades` checks a ridge near the player and at 53 m.
- `far_things_cast_shadows_when_the_game_asks`: posts at 60 m and 300 m cast only when `shadow_reach` covers them, a cutout panel at 60 m opens its shadow, and interiors obey `sun`;
- `the_default_is_untouched`: reach 24, NaN and values below 24 are byte-identical to an untouched scene, and pixels well inside 24 m stay byte-identical at reach 400;
- `a_far_shadow_stays_put_when_the_player_walks`: stepping the player by 0.37 m keeps shadow edges at 65 m and 250 m steady within 1 pixel;
- `no_stripes_on_far_lit_ground_and_walls`: no self-shadowing stripes on far lit ground or square and angled walls at 60 m and 300 m, and post shadows meet their feet within 0.5 m at 60 m and 2 m at 300 m;
- `a_box_does_not_shade_its_own_lit_faces_at_any_sun`: a box at 60 m and one at 300 m under six suns, from 3 degrees above the horizon to overhead and one that only grazes a wall. Every sunlit face, seen from in front, is as bright with far shadows as without;
- `cascades_join_without_a_seam`: a continuous wall shadow crosses 0→1 and 1→2 without a lit gap or doubled band;
- `preview_of_far_shadows`: keeps `far-shadows.png` (1920 × 600), a village under a low sun with default 24 m shadows on the left and 400 m cascades on the right.

### Large HUD picture sets

When `Landscape::set_art` (or `set_icons`, or `Canvas::new`) is given a picture set that fits in one texture array on the device (`count <= max_texture_array_layers`, including the extra layer `materials::array_layers` adds on OpenGL for single-layer and square multiple-of-six arrays), it stores one picture per layer as before. The texture, the overlay vertices and the rendered pixels stay identical to the byte.

When the set passes the array-layer limit, the renderer tiles several pictures into each layer in a compact `cols × rows` grid. Picture `i` lives in layer `i / (cols * rows)` at cell `(i % (cols * rows)) % cols`, `(i % (cols * rows)) / cols`. The game changes nothing: it still calls `Landscape::set_art` with its `&[RgbaImage]` slice and still draws pictures by index through `Overlay::icon` (including `widgets::guide::Guide::draw`) and `Overlay::draw_sprite` (`sprites::Region::layer`, `Region::cell` and `Clip`). `Landscape` and `Canvas` pass the grid to `Overlay` each frame, and `Overlay` maps each picture's `0..1` coordinates into its cell on the CPU.

**Capacity.** Each layer holds `(max_texture_dimension_2d / width) × (max_texture_dimension_2d / height)` pictures across `max_texture_array_layers` layers. For `64 × 64` pictures on a device with `256` array layers and `8192` texels a side, one layer holds `128 × 128 = 16,384` pictures and the array holds `16,384 × 256 = 4,194,304` pictures. A set of 650 `64 × 64` pictures within `256` layers uses a `2 × 2` grid (`128 × 128` texels a side) across `163` layers.

**Half-texel inset.** Tiled sampling clamps coordinates to a half-texel inset inside the picture's cell (`0.5` to `width - 0.5` and `0.5` to `height - 0.5` texels of that cell) so the linear filter never reads a neighbouring picture across a cell seam. At native size on whole pixels, every pixel centre already lands on a texel centre, so tiled and untiled frames are byte-identical. At the outer edge of an upscaled picture, screen pixels closer than half a texel to the quad edge hold the picture's outermost texel colour instead of blending into the neighbour, matching `ClampToEdge` on an untiled texture.

**Querying, capping and failure.**

- `Landscape::art_capacity(r, width, height) -> usize` returns how many `width × height` pictures the device can hold (`0` when a side is zero or exceeds `max_texture_dimension_2d`), so a game can check first.
- `Landscape::set_art_within(&mut self, r, layers, banner, max_layers)` is `set_art` with `max_layers` (clamped to the device's `max_texture_array_layers`) used as the array-layer limit. `set_art` calls it with the device's limit. Use `set_art_within` for tests on 2048-layer machines and for cautious games that cap layer count.
- If a set cannot fit even tiled, `set_art` and `set_art_within` panic with a plain message naming the picture count, the picture size and the two limits: `"{count} HUD pictures of {width}x{height} do not fit within {max_layers} texture layers of up to {max_side}x{max_side} texels"`.

**Check.** Run `python3 tools/check-engine.py --only art`. It runs six real-pixel tests in `tools/world-viewer/tests/art.rs`: `a_set_that_fits_is_drawn_as_before`, `a_set_too_big_for_one_array_draws_every_picture`, `tiled_and_untiled_agree`, `too_many_pictures_fail_with_a_plain_message`, `widgets_that_draw_pictures_follow` and `preview_of_a_large_picture_set` (which archives `art-set.png` at `960 × 600`). In `--lib`, `landscape::art_grid_keeps_one_array_when_possible_and_respects_gl_padding` checks grid choice, capacity and OpenGL padding.

### Ability effects: beams, trails, sprite sheets and arcs

`Landscape::effects` (`world_viewer::effects::Effects`) draws four kinds of bounded, deterministic world-space effects: camera-facing beams, moving ribbon trails, sprite-sheet flipbooks or ground rings, and travelling parabolic arcs. `Landscape::advance(dt)` advances them next to `Landscape::particles`.

```rust
let beam = scene.effects.beam(Beam { from: caster, to: target, ..Default::default() });
let swing = scene.effects.trail(Trail::default(), blade_tip);
let burst = scene.effects.sprite(Sprite { at: target, life: 0.4, ..Default::default() });
let heal = scene.effects.arc(Arc { from: caster, to: ally, rise: 2.0, ..Default::default() });
```

**Kinds.**

- `Beam`: a camera-facing strip between `from` and `to`. Its width axis stays perpendicular to both the beam direction and the direction to the eye; looking straight down a beam draws nothing.
- `Trail`: a camera-facing ribbon of up to 64 sampled points. Feed its head with `trail_to(id, pos)` each frame and stop feeding with `end_trail(id)` so existing points fade out over `point_life` and free the slot.
- `Sprite`: a square quad that either faces the camera (`Facing::Camera`, rotated around the view axis) or lies flat on the ground (`Facing::Up`, rotated around `+Y`).
- `Arc`: a head travelling from `from` to `to` over `travel` seconds along a parabola raised by `rise` metres at its midpoint, leaving a ribbon and optionally drawing a `head` sprite while in flight.

**Fields and defaults.**

`Ramp { from, to }` holds linear RGBA at the two ends; colour channels may exceed `1.0` for bloom. Default is `Vec4::ONE` to `Vec4::ONE`.

| `Beam` field | Meaning | Default |
|---|---|---|
| `from`, `to` | Endpoints in world metres | `Vec3::ZERO`, `Vec3::Z` |
| `width` | Strip width in metres at `from` and `to` | `[0.25, 0.25]` |
| `along` | Linear RGBA ramp from `from` to `to` | `ONE` → `ONE` |
| `over_life` | Multiplier over life, birth to death | `ONE` → `(1, 1, 1, 0)` |
| `life` | Seconds alive (must be finite and `> 0`) | `0.4` |
| `fill` | `Fill::Soft` or `Fill::Sheet` | `Fill::Soft` |
| `blend` | `Blend::Add` or `Blend::Alpha` | `Blend::Add` |

| `Trail` field | Meaning | Default |
|---|---|---|
| `point_life` | Seconds each sampled point lives (`> 0`) | `0.35` |
| `width` | Ribbon width in metres from head to tail | `[0.3, 0.0]` |
| `along` | Linear RGBA ramp from head to tail by point age | `ONE` → `(1, 1, 1, 0)` |
| `fill` | `Fill::Soft` or `Fill::Sheet` | `Fill::Soft` |
| `blend` | `Blend::Add` or `Blend::Alpha` | `Blend::Add` |

| `Sprite` field | Meaning | Default |
|---|---|---|
| `at` | World position (ignored for `Arc::head`) | `Vec3::ZERO` |
| `size` | Side length in metres at birth and death | `[1.0, 1.0]` |
| `rotation`, `spin` | Starting angle (radians) and turn rate (rad/s) | `0.0`, `0.0` |
| `over_life` | Linear RGBA ramp from birth to death | `ONE` → `(1, 1, 1, 0)` |
| `life` | Seconds alive (`> 0`) | `0.5` |
| `fill` | `Fill::Soft` or `Fill::Sheet` | `Fill::Soft` |
| `blend` | `Blend::Add` or `Blend::Alpha` | `Blend::Alpha` |
| `facing` | `Facing::Camera` or `Facing::Up` | `Facing::Camera` |

| `Arc` field | Meaning | Default |
|---|---|---|
| `from`, `to` | Start and target positions in world metres | `Vec3::ZERO`, `(0, 0, 4)` |
| `rise` | Midpoint height in metres above the straight line | `1.5` |
| `travel` | Flight time in seconds (`> 0`) | `0.6` |
| `trail` | Ribbon settings for the arc's wake | `Trail::default()` |
| `head` | Optional `Sprite` drawn at the head while travelling | `None` |

**`Fill`, `Blend` and `Facing`.** `Fill::Soft` draws a strip full in the middle and fading smoothly to nothing at its edges (or a soft radial disc on sprites). `Fill::Sheet { layer, cols, rows, frames, scroll }` indexes a `cols × rows` cell grid on `layer`: sprites play `floor(age / life * frames)` clamped to `frames - 1`, and strips stretch cell `0` (or the animated cell) along their length and scroll `scroll` lengths a second. `Blend::Alpha` blends normally and sorts back-to-front by distance from the eye among alpha effects; `Blend::Add` adds `rgb × alpha` and draws after all alpha effects. `Facing::Camera` faces the view plane; `Facing::Up` lies flat in the XZ plane for ground rings.

**IDs and moving live effects.** Every spawn returns `Option<Id>` carrying a private slot index and generation. `set_beam(id, from, to)`, `trail_to(id, at)`, `end_trail(id)`, `set_sprite(id, at)` and `set_arc_end(id, to)` update a live effect and return `false` if the id is stale (dead, cleared, reused or the wrong kind) or any input is non-finite. `set_arc_end` rebases the remaining linear segment from the head's current position so retargeting mid-flight never jumps the head. `arc_head(id)` returns the current head position while in flight and `None` once arrived so the game can spawn an impact burst.

**Ending an effect early.** `effects.end(id, fade)` ends a live effect before its time: a channel that was interrupted, an aura that was dispelled, a heal that was cancelled. A beam or a sprite fades out over `fade` seconds from how it looks at that moment (0 removes it at once), then its slot is free. A trail stops being fed and its points fade over their own `point_life`, as with `end_trail`. An arc's head stops where it is, `arc_head` returns `None`, and its ribbon fades the same way. Ending twice does not restart the fade. It returns `false` for a stale id or a `fade` that is not a number.

**Pools and validation.** Fixed pool limits: 256 beams, 64 trails (up to 64 sampled points each), 256 sprites and 64 arcs. Spawning past a pool's cap returns `None` and increments `dropped()`. Non-finite inputs, negative widths or sizes, zero grid dimensions, and zero or negative lifetimes are refused (`None` or `false`) and never reach the GPU. `alive()` reports total live effects and `clear()` frees all slots and invalidates every outstanding `Id`.

**Determinism.** Effects use no randomness. Beam, sprite and arc state depends on elapsed age rather than step count, and trails and arcs record ribbon points on a fixed time grid (`max(point_life / 56, 1/60)` s), so advancing one second in 1, 7 or 60 steps produces identical frames.

**In the world.** Effects draw after the solid scene, sky, see-through models and particles, depth-tested (`Less`) against the scene without writing depth, in the HDR target before the post chain. They never alter the depth buffer, so ambient occlusion (`Renderer::set_occlusion`) leaves surfaces beneath an effect unshaded. Distance haze and weather fog fade both alpha effects (toward the horizon or room fog colour) and additive effects (by atmospheric transmission). Linear HDR colours above the bloom threshold glow beyond their geometric edges when bloom is on. When `alive() == 0`, no effect buffer is uploaded and no draw runs, keeping default frames byte-identical.

**Reduced motion.** When `Landscape::access.reduced_motion` is true, effects still draw so combat cues remain readable, but `Fill::Sheet` scrolling and sprite `spin` stop.

**Effect sheets.** Call `Landscape::set_effect_sheets(r, sheets)` with sRGB straight-alpha `image::RgbaImage` layers of identical non-zero size. Exceeding the device's `max_texture_array_layers` limit panics with a plain message. Passing an empty slice (or never setting sheets, or naming a layer out of range) draws `Fill::Sheet` as `Fill::Soft`.

**Cost.** Measured on AMD Radeon Graphics (RADV REMBRANDT) at 1920 × 1200 with 4× MSAA, ACES and bloom (`cargo test --release --test effects cost_of_effects -- --ignored --nocapture`, 12 alternating rounds) with 16 beams, 16 trails of 64 points, 64 sprites and 8 arcs alive and animating: 18.29 ms off, 18.65 ms on, paired delta +0.54 ms.

**Limits.** Effects have no collision against terrain or props, cast no light on the scene (add a `Light` separately if needed), and do not soft-fade where a strip intersects solid geometry unless authored into the geometry or sheet.

Run `python3 tools/check-engine.py --only ability-effects` for nineteen
pixel tests in `tools/world-viewer/tests/effects.rs`. Add `--gl --only opengl`
to repeat selected tests on OpenGL, including [decal materials](VFX.md#decal-materials).
The material test compares raised and recessed relief, individual ORM
channels, emission, fade and cancellation on terrain and both plain and
painted props. The painted decal test checks that transparent pixels
remain untouched even when the mark emits light. The [texture map](VFX.md#texture-maps)
test rotates a tangent normal through half a turn, compares a linear ORM
texture with its numeric equivalent, checks both stacking orders with an
older colour stamp and replaces maps while the effect is playing.

- `nothing_alive_changes_nothing`: byte-identical frames before spawn, after `clear()` and after all four kinds expire;
- `a_beam_joins_two_points_and_faces_the_eye`: projected width and `along` ramp from side, overhead and slant views, `over_life` fade, no stray pixels when looking straight down the beam, `set_beam`, and reduced-motion scroll stop;
- `a_trail_follows_a_moving_point_and_fades_at_the_tail`: circular sweep widest and brightest at the head, faded past `point_life`, shortened and freed after `end_trail`;
- `a_sprite_plays_its_sheet`: 4 × 2 colour-coded flipbook frames in order, size growth, rotation and spin with reduced-motion stop, and `Facing::Up` square from above / sliver from the side;
- `an_arc_travels_from_caster_to_ally`: head and ribbon follow the raised parabola, `set_arc_end` bends mid-flight without jumping, `arc_head` returns `None` on arrival and the ribbon fades out;
- `ending_early_fades_out_and_frees_the_slot`: `end` leaves a beam and a sprite about half as bright halfway through the fade and gone after it, a cancelled arc does not run on to its target, the ids go stale and the frame returns to the empty one byte for byte;
- `effects_sit_in_the_world`: wall occlusion in front and behind, zero AO shading on ground beneath an open-air effect, and distance haze on both additive and alpha beams;
- `additive_and_alpha_blend_as_named`: additive brightening and alpha darkening over a mid-grey wall, plus back-to-front sorting of overlapping alpha sprites independent of spawn order;
- `stepping_does_not_change_the_result`: byte-identical frames for beam, sprite, arc and identically fed trail across 1, 7 and 60 steps;
- `pools_are_bounded_and_ids_go_stale`: 257th beam returns `None` and counts in `dropped()`, stale ids are refused by every setter after slot reuse, and `set_effect_sheets` panics past the device layer limit;
- `bloom_picks_up_bright_effects`: an HDR beam (`4.0`) glows beyond its geometric edge with bloom on and stays crisp with bloom off;
- `preview_of_ability_effects`: keeps `ability-effects.png` (1920 × 600), three dusk panels showing a channelled beam with impact flipbook and ground ring, a weapon-swing ribbon trail with slash flipbook, and a mid-flight heal arc with head orb and ally ring.
### Seeing the hero inside buildings

`Landscape::window` (`Option<landscape::Window>`) and `Landscape::roof_cut` (`Option<landscape::RoofCut>`) open walls and roofs around the `player` position passed to `Landscape::draw` (the hero's feet). Both default to `None`. While both are `None`, no cut uniforms are set, the shader skips the cut path, no instance is skipped, and frames stay byte-identical.

`Window` removes model fragments nearer the camera than the hero's centre (`player + 1 m`) by more than `keep_m` along the camera's view direction, inside a circle of radius `outer` around the hero's screen position. Radius and soft-edge width are shares of the rendered frame height, so the opening stays a circle at any aspect ratio or target size. Everything lower than `keep_below_m` above the hero's feet is kept: the foot of a cut wall stays standing, and so does the room's own floor in front of the hero, so the opening never shows what lies under or outside the building (in a scene with `interior` set and no ground, that would be the flat `background` colour).

| `Window` field | What it sets | Default | Clamped range (non-finite uses default) |
|---|---|---|---|
| `outer` | Circle radius around the hero on screen, in frame heights | `0.45` | `0.0..=4.0` |
| `soft` | Soft-edge width inside `outer`, in frame heights | `0.15` | `0.0..=4.0`, capped at `outer` |
| `keep_m` | Distance in front of `player + 1 m` kept uncut, in metres | `0.4` | `0.0..=64.0` |
| `keep_below_m` | Height above the hero's feet (`player.y`) under which the window cuts nothing, in metres; `0` for no foot | `0.3` | `0.0..=64.0` |
| `amount` | How far the cut has grown in (`0` none, `1` full) | `1.0` | `0.0..=1.0` |

`RoofCut` removes model fragments higher than `player.y + from_m` inside an upright horizontal cylinder of radius `radius` around `(player.x, player.z)` whose view-space depth is less than the hero's centre depth plus `past_m`. Walls, furniture and characters below `from_m` stay.

| `RoofCut` field | What it sets | Default | Clamped range (non-finite uses default) |
|---|---|---|---|
| `radius` | Horizontal cylinder radius around the hero, in metres | `7.0` | `0.0..=256.0` |
| `soft` | Soft-edge width inside `radius`, in metres | `2.5` | `0.0..=256.0`, capped at `radius` |
| `from_m` | Height above `player.y` from which fragments are cut, in metres | `2.4` | `0.0..=128.0` |
| `past_m` | View-space distance behind `player + 1 m` where the cut stops, in metres | `7.0` | `0.0..=256.0` |
| `amount` | How far the cut has grown in (`0` none, `1` full) | `1.0` | `0.0..=1.0` |

**Combining cuts.** `Window`, `RoofCut` and `Landscape::cutaway` can be used alone or together. `cutaway` still discards inside its tapered eye-to-hero tube; `Window` and `RoofCut` take the larger of their two strengths (`fade * amount`) at each pixel.

**Passes and what is never cut.** Both cuts run for `Camera::Walk` only (`Camera::Map` ignores them). They run in the model depth prepass (`fs_depth`, `fs_painted_depth`), the direct model colour passes when the prepass is off (`fs_prop`, `fs_painted`, `fs_rounded`), see-through model surfaces (`fs_painted_blend`, `fs_rounded_blend`, so glass panes in a cut wall open with the wall) and `Landscape::inspect_pixel` (`fs_probe` when `v.id > 1`, using the physical pixel reconstructed from `probe_pixel`). They never run in sun or local-light shadow passes. Terrain and water (`fs`, and `v.id == 1` in `fs_probe`), sky (`fs_sky`), particles (`fs_particle`) and the HUD are never cut; particles behind a cut wall become visible because cut wall fragments write no depth.

**Dithered edge and `amount`.** Soft bands (`outer - soft` to `outer`, `radius - soft` to `radius`) and `amount` discard against a fixed 4×4 Bayer pattern `(k + 0.5) / 16` indexed by integer screen pixel position, without alpha blending. A fragment is discarded when `bayer4(pixel) < fade * amount`. At `amount = 0` (or `outer = 0` / `radius = 0`) the cut stays off and frames match `None` to the byte; stepping `amount` from `0` to `1` strictly adds cut pixels and never puts one back. Depth prepass, direct colour, 4× MSAA and `inspect_pixel` use the same pattern and agree pixel for pixel.

**Shadows and indoor light.** Shadow maps draw the whole uncut building. Outdoor sun and lamp shadows do not change when a wall or roof is cut, and the revealed interior stays shaded as if the roof and upper walls were still in place.

**Cost.** Measured on AMD Radeon Graphics (`RADV REMBRANDT`) at `1920 × 1200` with `4× MSAA` across a village of 200 multi-part houses in 16 interleaved paired rounds (`cargo test --release --test cuts cost_of_building_cuts -- --ignored --nocapture`): `5.31 ms` per frame with both cuts off, `5.38 ms` with both on, paired median delta `+0.09 ms`.

**Limits.** Cuts discard fragments and do not cap sliced wall cross-sections. The 4×4 dither pattern is visible as stippling inside soft bands and at intermediate `amount` values. The game decides when to turn cuts on and how to ramp `amount`. On OpenGL with 4× MSAA, SSAO's single-sample `ao_depth` fallback pass draws solid geometry without fragment discards.

**Check.** Run `python3 tools/check-engine.py --only cuts`. It runs ten pixel tests in `tools/world-viewer/tests/cuts.rs` (Vulkan and `WGPU_BACKEND=gl`): `unset_changes_nothing`, `the_window_opens_the_wall_in_front_of_the_hero`, `the_window_keeps_the_foot_of_the_wall`, `the_window_is_a_circle_at_any_shape_of_frame`, `the_roof_cut_removes_what_is_above_and_keeps_what_is_below`, `soft_edges_are_dithered_and_steady`, `depth_colour_and_pick_agree`, `shadows_keep_the_whole_building`, `the_amount_grows_the_cut_in` and `preview_of_building_cuts` (which archives `building-cuts.png` at `1920 × 600`). In `--lib`, `landscape::cuts::tests::defaults_and_non_finite_fallbacks_clamp_cleanly` covers defaults, clamping and `NaN` / infinity fallback.

### Button states

Clickable overlay controls share four states in `world_viewer::widgets::State`: `Normal`, `Hover`, `Pressed` and `Disabled`. `State::of(bounds, cursor, pressed, enabled)` returns `Disabled` when `enabled` is false, `Pressed` when the pointer is inside `bounds` and `pressed` is true, `Hover` when the pointer is inside, and `Normal` otherwise.

A `widgets::Buttons` value holds one `Face` per state (`normal`, `hover`, `pressed`, `disabled`). Set `scene.buttons = Some(..)` once or per frame on `Landscape`, and update `scene.pressed` from the primary mouse button. `Landscape::draw` copies both into `Overlay::buttons` and `Overlay::pressed` before calling the game's paint closure. `Buttons::from_theme(&theme)` builds a complete four-state set from a `Theme`: `surface` fill with `border` frame and `text` for normal, `raised` fill with `accent` frame and `accent` text for hover, a darker fill with `accent` frame and the label shifted 1 design unit lower for pressed, and `surface` fill at lower opacity with `border` frame and `muted` text for disabled.

```rust
let mut buttons = Buttons::from_theme(&theme);
buttons.hover.image = Some(art.image(0, 6., 6.));
scene.buttons = Some(buttons);
scene.pressed = mouse_left_down;
```

For custom buttons, `buttons.draw(ui, bounds, state)` draws the face, `buttons.label(ui, bounds, text, font, state)` draws centred text (1 unit lower when `Pressed`), and `buttons.button(ui, bounds, text, font, state)` draws both.

| Field | What it sets |
|---|---|
| `fill` | Background colour in linear RGB |
| `opacity` | Fill alpha from 0 to 1 |
| `border` | Frame colour in linear RGB |
| `border_width` | Frame thickness in design units, or 0 for no frame |
| `text` | Label and foreground mark colour in linear RGB |
| `image` | Optional `Image { uv, slice, margin }` from `ArtBook::image(index, slice, margin)`, drawn nine-slice over the fill and under the frame |

**Controls covered.** When `Overlay::buttons` is `Some(style)`, these controls draw their background, frame and foreground text colour from the face for their state while keeping their layout, hit testing and extra marks:

- `Theme::key` and both buttons of `widgets::confirmation::Dialog::draw`
- `Theme::tab` (keeping the key cap and selected underline; a selected unhovered tab uses the `Hover` face, as before)
- `Theme::prompt` and the language and close buttons of `widgets::guide::Guide::draw` (keeping the key cap; non-clickable shortcut rows in the guide stay key caps)
- `Theme::check_button` (keeping the check mark)
- `action_strip::Strip::draw_in` (`Normal`, `Hover`, `Pressed`, and `Disabled` when `!slot.enabled` or cooling down, keeping the key label, cooldown timer and tooltip)
- `widgets::stats::Table::draw` rows (keeping the selected bar and progress bar; a selected unhovered row uses the `Hover` face, as before)

`widgets::collection::Collection` holds pagination and hit-testing data only and does not draw. For software-drawn `panel::Panel` menus, which use 8-bit `Ink` pixels rather than `Overlay`, `panel::ButtonFeedback::paint_hover(&mut panel, accent)` tints and frames the hovered zone while no button is held, alongside `ButtonFeedback::paint` for pressed feedback.

**Default when unset.** `Overlay::buttons` and `Landscape::buttons` default to `None`, and `pressed` defaults to `false`. While `buttons` is `None`, `pressed` is ignored and every control runs its original drawing branch, emitting the exact same overlay vertices and pixels to the byte.

**Check.** Run `python3 tools/check-engine.py --only buttons`. It runs five tests on real pixels in `tools/world-viewer/tests/buttons.rs`: `the_default_look_is_unchanged`, `each_state_has_its_own_look`, `every_engine_control_shows_hover_and_pressed`, `a_face_can_carry_an_image` and `preview_of_button_states` (which archives `button-states.png` at 960 × 600). In `--lib`, `widgets::default_vertex_baseline::default_controls_emit_unchanged_overlay_vertices` checks pre-change vertex counts and byte checksums across 24 control states, and `panel::feedback_toggle_preserves_clicks` covers `ButtonFeedback::paint_hover`.

### Sky, sun and haze colours

The colours of the open air are the game's to set: `Landscape::palette`, a `world_viewer::palette::Palette`. Its default is the look the engine always had, and with it every check picture is the same to the byte. Colours are linear light, where 1 is display white before post-processing, and may go above 1.

| Field | What it colours | Default |
|---|---|---|
| `ground_sun`, `model_sun` | Sunlight on terrain, and on models and characters. `with_sun(c)` sets both. | (1.45, 1.31, 1.11) and 1.45 grey |
| `ground_fill`, `model_fill` | The light on what the sun does not reach: `above` on surfaces that face the sky, `below` on those that face the ground, mixed in between. `with_fill(above, below)` sets both. | (0.63, 0.72, 0.84) and 0.59 grey, the same from above and below |
| `zenith`, `night_zenith` | The sky overhead by day and at night | (0.11, 0.34, 0.61), (0.009, 0.017, 0.06) |
| `horizon`, `dusk`, `night_horizon` | The sky at eye level by day, at dusk and at night. Distant ground fades to it. | (0.66, 0.77, 0.81), (0.80, 0.37, 0.21), (0.035, 0.071, 0.13) |
| `dusk_zenith` | The sky overhead at dusk, for a band of one colour low and another above it. `None` fades straight from day to night. | `None` |
| `night_tint` | What night multiplies the lit scene by | (0.18, 0.29, 0.50) |
| `night_tint_amount` | How much of that tint night applies: 1 is all of it, 0 leaves the scene's own colours | 1 |
| `haze` | How distant ground and models fade to the horizon's colour. See below. | 15 m to 108 m, all of it, from the player |
| `air`, `night_air` | Fog, cloud and rain haze. Set `air` to `horizon` for fog that takes the sky's colour. | (0.59, 0.66, 0.72), (0.023, 0.038, 0.061) |
| `cloud_mute`, `rain_mute` | The share of the scene's light that full cloud and full rain take away | 0.29, 0.21 |
| `fog_density`, `cloud_density` | How fast full fog and full cloud hide what is behind them, per metre. See below. | 0.115, 0.003 |
| `water_sky` | The sky that still water mirrors | (0.18, 0.42, 0.68) |

**Time of day.** The sky and haze move from their day colours through dusk to night as `Landscape::twilight` goes from 0 to 1, on the curve they always had. Sun and fill hold one colour. A game that wants an orange evening sun sets the palette as its clock moves: the field can change every frame at no cost, and `day.mix(&evening, t)` blends two whole palettes.

```rust
scene.palette = Palette {
    zenith: Vec3::new(0.06, 0.3, 0.75),
    horizon: Vec3::new(0.55, 0.75, 0.95),
    dusk: Vec3::new(1.0, 0.62, 0.2),
    dusk_zenith: Some(Vec3::new(0.62, 0.3, 0.46)),
    ..Palette::default()
}
.with_sun(Vec3::new(1.75, 1.5, 1.1))
.with_fill(Vec3::new(0.52, 0.7, 0.95), Vec3::new(0.62, 0.52, 0.4));
```

A colour that is not a number or is below zero falls back to the default's.

**How far the haze reaches.** Distant ground and models fade to the horizon's colour. With the default that starts 15 m from the player and is complete at 108 m, which suits a close camera and hides the end of a small world: a dark roof 45 m away is already a quarter of the way to pale blue-grey, and at 90 m nine tenths. A game with long views sets `palette.haze`:

```rust
scene.palette.haze = Haze {
    near: 150.,                 // no haze up to here, in metres
    far: 1500.,                 // from here on it is at its strength
    strength: 0.8,              // the share of the horizon's colour at `far` and beyond
    curve: Curve::Smooth,       // or Linear, or Exponential
    origin: Origin::Camera,     // or Player
};
scene.draw_distance = 1600.;
```

- `curve` is how the haze thickens between the two distances. `Smooth` is slow at both ends and is what the engine always did. `Linear` is even. `Exponential` is fast at first and levels off: over half of it by a quarter of the way. All three are nothing at `near` and the full `strength` at `far`. `haze.at(metres)` gives the share at a distance, as the shader works it out.
- `origin` is where the distance is from. `Player` measures along the ground from the player, so what stands by the player is clear however far back the camera is, and what is near a pulled-back camera can be hazed. `Camera` measures in a straight line from the eye.
- `strength` below 1 stops the fade short of the horizon's colour, so the far ground keeps some of its own.
- Distances that are not numbers or not in order fall back to the default's pair. `mix` moves the distances and the strength with the rest of the palette, and changes curve and origin at the half-way point.

`Landscape::draw_distance` is how far the walk camera draws in the open air: 240 m unless the game says otherwise, between 10 m and 16 km. Past it nothing is drawn, so it belongs a little beyond `haze.far`, or the world ends in a hard edge. With the default 0.06 m near plane, depth is exact to about 6 cm at 240 m, 1 m at 1 km and 2.2 m at 1.5 km, so two far surfaces closer together than that can flicker; raise `Landscape::near_distance` for finer separation at distance (see [Long views](#long-views)). The engine draws everything it is given unless `Landscape::cull_below_pixels` skips small far instances: what is loaded and placed out to that distance is the game's to decide.

Fog, cloud and rain are separate from this haze and come on top of it, always from the eye. They thicken with distance without a limit: after `d` metres `e^(-density × d)` of a colour is left and the rest is `air`. The density is `fog² × palette.fog_density + cloud × palette.cloud_density`, with 0.115 and 0.003 a metre as the defaults, and rain counts as fog. So full cloud alone takes a fifth of the colour at 75 m and nearly all of it past 1 km, which greys out a long view. A game that draws to 800 m and wants an overcast day to leave half the colour there sets `cloud_density` to 0.00087, which is ln 2 / 800. A density that is not a number or is below zero falls back to the default.

**Not settable.** The dark world drawn with `Landscape::night` keeps its own sky, aurora and blue cast. The small grey glint of the sun on terrain does not take the sun's colour. A room's light is the `Interior`'s. The overhead map view is unchanged.

**Check.** `the_game_sets_how_far_the_haze_reaches_and_how_far_it_draws` in the same file looks at a dark-brown wall: pale at 45 m with the default and its own colour with the haze pushed out, half-way to the horizon's colour at half strength, the three curves in order a quarter of the way along and each within 0.05 of `haze.at`, clear or hazed by player or camera when the camera stands 60 m back, night's tint at all, half and none, a wall 100 m off under full cloud and in half fog at the usual and at lower densities, each within 0.03 of the formula, and a wall 600 m off that appears once the draw distance passes it. `preview_of_the_haze_distances` keeps `haze.png`, a village on a plain with the default and with 150 m to 1500 m.

`python3 tools/check-engine.py --only lighting` runs `the_game_sets_the_colours_of_sun_fill_sky_and_haze` in `tools/world-viewer/tests/lighting.rs`. It sets each colour to a pure one and reads it back from the pixels it should reach and no others: sun and fill on a wall, a top and an underside, sun and fill on terrain, the sky low and high by day, at dusk and at night, the night tint, fog, what cloud mutes, and the sky in still water. `preview_of_a_brighter_palette` adds one sheet to the visual history: noon, dusk and night with the default palette above and a brighter one below.

### Textured models

Models can draw the materials their GLB embeds: a base-colour image, a normal map, a roughness and metalness map, an occlusion map, an alpha cutoff, see-through blending, the light a surface gives off and the unlit flag. A model can also be shaded by its own normals, so rounded forms lose their facets.

**Import.** `gw_assets::rigid::import_painted` returns the same mesh as `import` plus a texture coordinate per vertex, the materials, their PNG or JPEG images still encoded, and sections: runs of vertices with the material that paints each. A material needs no image: one that only glows or is only see-through counts, on a mesh with or without texture coordinates. `normals` holds a normal per vertex when the model was authored with rounded shading and is empty when every triangle is faceted. `rigid::load_painted(dir, bytes)` is the same through a checked disk cache, and `gw cook` writes that cache. `Skin::append`, `attach` and `mount` keep the same for characters in `uvs`, `sections`, `materials` and `textures`.

**Meshwright tiled buildings.** Use the usual `rigid::import_painted` or `load_painted` and `Batch::painted`. Base colour, ORM and normal maps use repeating UV0 with trilinear mipmaps. Linear vertex colours multiply the base. The importer resolves `material.extras.meshwright.overlay.texture` through the GLB texture table. Its clamped UV1 sample decodes from sRGB before the linear `multiply_2x` blend. Neutral is about 188/255 in the image. Meshwright already compensates its vertex colour headroom. The overlay's `lit` selects dynamic lighting. When `includes_occlusion` is true, the shader skips duplicate macro AO. Otherwise the UV1 occlusion map's red channel modulates ambient light at the glTF strength.

When extracting triangles, copy `model.uv1` alongside `model.uv` if nonempty. Keep vertex order and section assignments. For custom uploads use `Batch::paint_uvs(r, &model.uv, &model.uv1, &sections)` or `Progressive::painted_uvs(model.uv, model.uv1, &model.sections)`. The painted cache key changed to v3 so older single-UV cooks rebuild from source.

**Draw.** One call each:

- Rigid model: `Batch::painted(r, &model)` in place of `Batch::new`.
- Character: `batch.paint_skin(r, &skin)` on the batch from `Animator::new`.
- Crowd: `Rig::load(..)?.textured()?` before `upload`. Without that call a crowd draws flat as before.
- Height-revealed building: `Progressive::prepare(mesh, levels)?.painted(uv, &sections)?.upload_painted(r, &surfaces)?`.

**Rounded shading** is asked for, never assumed, so a model keeps the faceted look it had until the game changes it:

- Rigid model: `Batch::painted(r, &model)?.smooth(r, &model.normals)?`. With no normals the batch is left as it is. `Batch::new(r, &mesh).smooth(r, &normals)` does the same for a mesh without materials.
- Character: `Animator::smooth(r, &skin)` in place of `Animator::new`. The normals follow the pose. `skin.rounded()` tells whether the skin was authored that way.
- Crowd: `Rig::load(..)?.smooth()` before `upload`.
- Height-revealed building: `.smooth(model.normals)` before `upload` or `upload_painted`.

The first two decode and upload on the calling thread. To decode on a loading thread, call `paint::decode_all(&model.textures)` there, then `paint::surfaces(r, &model.materials, &model.textures, &images)` and `landscape::sections(&model.sections, &surfaces)` on the render thread. `paint::Look` and `Surface::new` build a surface by hand.

**What each part does.**

- Base colour is sRGB, with mipmaps averaged in linear light, the GLB's wrap mode and 4× anisotropic filtering. It is multiplied with the base-colour factor and vertex colour.
- Alpha cutout: where the image's alpha is below the cutoff nothing is drawn and no shadow is cast.
- See-through (`Look::blend`, glTF's `BLEND`): the surface is mixed over what is behind it by the image's alpha times `alpha`, the base-colour factor's alpha. These surfaces are drawn after everything solid and the sky, the farthest model first, and write no depth. They are sorted by where each model stands, so two that pass through each other, or the near and far sides of one model, can mix in the wrong order. A see-through surface casts a shadow where its alpha is a half or more.
- Glow (`Look::glow_color` and `glow`, glTF's emissive factor, strength and image) adds light after shading. Fog dims it and bloom can spread it. Enable [screen-space indirect light](SHOWCASES.md#twin-gates-and-indirect-light) to colour nearby surfaces or place a `lights::Light` for illumination that persists outside the view.
- A normal map tilts the light. Models need no tangents.
- A roughness and metalness map adds highlights from the sun and local lights. Metal takes its ambient colour from the environment. Without this map the roughness and metalness factors are ignored and the surface is matte.
- Occlusion darkens ambient light only.
- Unlit shows the colour without light or shadow.

A surface with a base colour alone shades exactly as an untextured model does. Painted and plain batches mix freely, and a scene without painted batches draws exactly as before.

**Sun shadows on leaning surfaces.** A model's surface that leans away from the sun used to be striped by its own shadow, because the shadow map's 23 mm texels cross more depth there than the fixed margin allows. The shadow is now looked up to 5 cm off such a surface. Surfaces that face the sun squarely, the ground and everything in shadow are unchanged.

**Not done.** Refraction, glass that sorts per triangle, texture transforms and compressed GPU formats. Vertex-colour alpha is not read. An image that is not an embedded PNG or JPEG leaves its map out without an error.

**Cost.** Measured on the Radeon 680M with the High Moor's 33 props (175,292 triangles, 32 images of 1024 × 1024), four of each on screen, 4× MSAA:

| | Flat colour | Textured |
|---|---|---|
| 1920 × 1200 | 16.3 ms | 15.7 ms |
| 3440 × 1440 | 22.7 ms | 23.0 ms |

The difference is within run-to-run noise. The images take 179 MB on the GPU with mipmaps, 5.6 MB each. Rounded shading on the 26 of those props that were authored rounded, measured later in alternating rounds against the faceted frame while a game ran on the same GPU: 8.2 ms against 7.7 ms at 1920 × 1200 and 11.6 ms against 11.7 ms at 3440 × 1440, so half a millisecond at most. It adds 12 bytes a vertex, about 6 MB for these props. Loading all 33: 108 ms to import, 59 ms from the cache, 466 ms to decode the JPEGs and 140 to 220 ms to upload and build mipmaps. Decoding dominates and can run on a loading thread. Reproduce with `GW_PAINT_MODELS=DIR cargo test --release --test paint cost_of -- --ignored --nocapture`.

**Check.** `python3 tools/check-engine.py --only painted` runs fifteen tests on real pixels. The tiled test covers wrapping, linear colour, the unique overlay, AO strength, cache reload and atlas output.

- a rigid and a skinned GLB show their image the right way round, with and without the depth prepass and MSAA;
- textured and flat sections mix in one batch, and bad coordinates, sections and material indices are refused;
- a distant striped texture averages to the same grey as an even one;
- a cutout opens the surface and its shadow;
- a normal map brightens and darkens the square in the four directions it leans, also seen from behind;
- a smooth surface gathers the sun into a highlight and a metal tints it;
- occlusion darkens by its strength and an unlit surface keeps its colour at night;
- a GLB's cutout and normal map arrive through both one-call paths;
- crowds and height steps keep their textures;
- a glow adds its colour at night and by day, a glow map says where, a map with no colour changes no bit, and a GLB's emissive factor and strength arrive on rigid and skinned models without any image;
- a see-through pane mixes half and half with the wall behind it, an alpha of zero leaves the wall as it was, two panes mix from the far one to the near one however they are listed, thin glass casts no shadow and thick glass does, and a GLB's `BLEND` material arrives rigid and skinned;
- rounded shading with the face's own normal matches faceted shading under scale, turn and shear and from behind, normals that lean change the light, a posed skin carries its normals, and height steps share them.

Three frames join the visual history: the planks, and a faceted and a rounded ball beside a glowing lantern and two panes of glass, by day and by night.

### Shape keys

A skinned model can carry shape keys (glTF morph targets): named changes to its shape that a game mixes by weight, for a person's build and face.

**Import.** `Skin::append` reads every key of a part into `skin.morphs`, named by the mesh's `extras.targetNames` and kept in that order. A key holds only the vertices it moves. A sparse accessor is read entry by entry, so a nose key on a whole person costs what the nose costs. A part appended later adds to the key of the same name, so hair, a beard and clothes that carry the body's keys follow the body. A key that brings no normals gets them worked out from the shape it makes.

A key can also move joints, for longer legs or a wider jaw. The mesh's `extras.joint_offsets` gives, for a key's name, an `[x, y, z]` for each joint's name: how far the joint moves in the model's bind space when the key is fully on.

```json
"extras": {
  "targetNames": ["tall", "nose_long"],
  "joint_offsets": {"tall": {"Hips": [0, 0.08, 0], "Head": [0, 0.11, 0]}}
}
```

A list in the order of the keys is read too, each entry by joint name or as one offset for every joint of the skin. Parts on one skeleton may repeat an offset and may not disagree on it.

**Use.**

- `skin.reshape(&weights)` gives the skin the build the weights describe, `weights[i]` for `skin.morphs[i]`, and `skin.morph("nose_long")` finds a key's number. Every call starts from the shape at rest. `skin.vertices` become the new shape, normals included, the joints take their new places, and what `mount` or `attach` hung on a joint goes with it. `matrices`, the foot and reach helpers and `mount` then work on the build.
- A palette from a `Clip` or a `Player` is still for the rig at rest. `skin.fit(&mut palette)` moves it onto the build, so each joint turns about where it now is. Call it once on every sampled palette, before the foot helpers and before drawing. It does nothing for a build that moves no joint. `skin.fitting()` hands the same out for a caller that drops the skin.
- `animator.reshape(r, &skin.vertices)` puts a changed build on the GPU for a character that is already drawn. The next `update` poses it, so a weight that moves this frame shows this frame.
- `skin.settle()` keeps the build and drops the keys and the shape at rest, for someone whose build is fixed.
- `Rig::shaped(&weights)` gives a whole crowd one build. People who each have their own build each need their own skin and animator.

A character creator, each frame a slider moves:

```rust
skin.reshape(&weights);
animator.reshape(r, &skin.vertices);
let mut palette = player.matrices();
skin.fit(&mut palette);
animator.update(r, &palette);
```

A resident, once: `skin.reshape(&weights); skin.settle();`, then `Animator::smooth(r, &skin)` and `skin.fit` on each palette as above.

**Cost.** Measured on a figure of 20,100 vertices with 120 keys, 117 of them moving 300 vertices each and three moving much of the body, on the Radeon 680M at 1920 × 1200 while a game ran on the same machine. Three runs agreed within the ranges given.

| | |
|---|---|
| Reading the file, keys and all | 23 to 31 ms, once |
| `reshape` with all 120 weights on | 0.6 to 0.8 ms |
| Handing the new vertices to the GPU | 0.05 ms |
| One person's frame, weights still | 1.7 to 1.9 ms |
| The same with one weight changing every frame | 2.5 to 2.7 ms |
| Sixty residents with their own builds, each from a copy of one read file | 165 to 173 ms for all, 2.9 ms each |
| Their frame, against sixty at rest | 17.0 to 17.3 ms against 16.7 to 16.9 ms |

So a slider costs under a millisecond a frame while it moves, and a fixed build costs nothing once the person stands there. What a build does cost is sharing: sixty people of one shape can be one crowd with one set of vertices, and sixty builds are sixty skins and animators, 1.6 MB of bind vertices each here. Read a body once and `clone` it for each person; reading it sixty times would take about 1.7 seconds.

Three later runs on a quiet machine put the sixty at 13.2 ms with builds, 12.9 ms at rest and 11.9 ms when shaded face by face with `Animator::new`. So rounded shading on sixty animated people of 20,100 vertices each costs about a millisecond a frame.

**Not done.** Weights mix on the CPU, so thousands of people changing shape every frame would need the mixing moved to the GPU. Keys do not animate from a clip's weight tracks, tangents are not read, and a rigid import takes a model with keys at rest.

**Check.** `python3 tools/check-engine.py --only shapes` runs these tests on real pixels in `tools/world-viewer/tests/shape.rs`, with the one for hide masks below. A figure grows stouter by the expected number of pixels on the frame after one weight changes, draws the same frame as a skin loaded in that shape, and is lit like a figure that was modelled stout. A key that lengthens the legs keeps the upper body on them when a clip leans the waist, for one character and for a crowd, and comes apart without `fit`. One frame joins the visual history: four builds of one figure. `gw-assets` checks the import, the mixing, the offsets and mounted items in `shape_keys_are_read_sparse_by_name_and_move_positions_and_normals` and `a_shape_key_that_moves_a_joint_takes_the_skeleton_and_its_load_along`.

### Hide masks

A helmet made for a head at rest does not fit a head a shape key has widened, and the skin shows through. A worn part can say which triangles of the body it covers, and those are then not drawn on the figure that wears it.

**In the part's file.** The mesh's `extras.hides`, beside `targetNames`:

```json
"extras": {"hides": {"mesh": "body", "triangles": [1840, 1841, 1902]}}
```

`mesh` is the name of the glTF mesh the triangles belong to, in whichever file it came from. Triangles count from zero through that mesh's primitives in the order of the file, three indices each. A list of such masks is read too, for a part that covers more than one mesh.

**In the engine.** `Skin::append` applies a part's masks to the skin it is appended to, whichever of the part and the body comes first. A figure is its own skin, so one in a helm and one bare-headed can come from the same body file. In `skin.indices` a hidden triangle becomes three times the same corner: it draws nothing and casts no shadow, and `sections` and every other triangle keep their places. An `Animator` made from the skin afterwards draws it that way, so a change of outfit means putting the skin together again and making its animator again.

- `skin.hide(&Hide { mesh, triangles })` does the same by hand, for a part that is drawn as its own skin. `gw_assets::skin::hides(bytes)` reads a part's masks without appending it.
- `skin.show_all()` brings every triangle back, `skin.hidden()` counts the hidden ones, and `skin.mesh("body")` gives the run of triangles an appended mesh brought.

A triangle number past the end of the mesh, a mask without a mesh name, and a name that two appended meshes share are refused with a message. A mask for a mesh that never arrives is kept and does nothing.

**Check.** `a_worn_part_hides_the_body_under_it` in `tools/world-viewer/tests/shape.rs` widens a figure's head with a shape key under a helm: without the mask skin shows at the helm's sides, with it not one pixel of skin is left around the helm, and the body below is the same. Its frame joins the visual history. `a_worn_part_hides_the_triangles_it_covers` in `gw-assets` checks both orders of appending, the hand calls and what is refused.

### Placing model instances

A `landscape::Batch` is one mesh drawn any number of times. Three calls say where, and each replaces the batch's earlier placements:

- `place(r, &[[x, y, z, scale, yaw]])` for an even scale and a turn around up.
- `place_scaled(r, &[[x, y, z, sx, sy, sz, yaw]])` stretches along the model's own axes first and turns afterwards.
- `place_affine(r, &[glam::Affine3A])` takes any transform: the matrix's columns are where the model's x, y and z axes go, as in a glTF node or a Godot `Transform3D`. Use it for a turn inside a stretch, a lean, a mirror image or a tilt off upright. A transform with a non-finite number, or one that flattens the model to nothing, is left out.

`Batch::placements()` gives every instance back as an `Affine3A`, and `PixelHit::Model.transform` is one too. Light follows the transformed shape for flat-shaded and textured models, in the sun's shadow pass and in picking. The first two calls draw exactly the pixels they drew before the third existed.

`an_instance_stretches_along_its_own_axes_before_it_turns` in `tools/world-viewer/tests/resolution.rs` leans a square over and checks which pixels it covers, places a turn inside a stretch, and checks that unusable transforms are dropped. `cull_uses_scaled_bounds_and_webgpu_near_plane` covers the view test of a sheared instance.

### Navigation mesh

`gw_scene::navmesh::Navmesh::bake` turns triangles into walkable floor for one body size: radius, height, step height and steepest slope. It handles several storeys, ramps, stairs and low ceilings. `path` returns the corners of a short route, `sample` gives ground points along it, `clear` tests a straight walk and `nearest` snaps a click onto the floor. A box of floor can be given an area id, and `path` takes the ids that are shut, so a closed door reroutes without a new bake.

Floor keeps a body radius from every edge, rounded up to whole cells, so a gap narrower than the body plus two cells can close. Solid boxes must be declared (`Soup::block` and `Soup::wall` do it) or a tall box keeps unreachable floor inside it. For imported meshes set `Soup::seeds` to keep only the floor connected to known points. Moving obstacles, crowd avoidance, jump links and partial rebakes are not built.

`cargo run -- navmesh games/room/navmesh.json --image out.png` bakes a level described as JSON, answers its route questions and draws the floor from above. `python3 tools/check-engine.py --only navmesh` runs it on a two-storey sample and checks four answers: through a door and up a ramp, the detour when that door is shut, up a flight of stairs, and a refusal for a pillar top. The unit tests compare 60 routes with a brute-force search over the floor cells for reachability and length, and measure the true clearance of every floor cell at four body sizes.

Release build on a laptop, one thread: a 120 m square with 140 pillars at 0.3 m cells bakes in 31 ms into 866 rectangles, and 200 routes averaging 74 m take 0.16 ms at the median and 1.0 ms at worst. A 500 m square with 2,400 pillars at 0.25 m cells bakes in 0.8 s into 14,954 rectangles. Its routes average 321 m and take 3.5 ms at the median and 37 ms at worst, which is too slow to run inside a 20 ms frame. Over 450 routes the result is on average 5% shorter than the best route on eight grid directions and at worst 2.4% longer.

### Windows build

Sound on Windows and macOS goes through the device's shared stream (`cpal`), resampled from the mixer's 48 kHz. Linux still uses PulseAudio directly. The resampler has unit tests. `cargo zigbuild --release --target x86_64-pc-windows-gnu` links `gw.exe` and the viewer's `room.exe` and `effect.exe` from a Linux host. It also generated a fresh 2D project and checked five images. Desktop input, real sound output and a visible window remain separate checks.

## Moving obstacles

Run `cargo test --locked -p gw-scene navigation::avoidance`. The crossing
test catches collisions between safe endpoints. Two head-on walkers also
have to pass each other without contact over 100 updates.

Use `gw_scene::navigation::avoidance::steer` after path following. Give the
agent its desired velocity and nearby disks their observed velocities in
metres per second. Use the same snapshot for everyone, a horizon in seconds
at least as long as the step, and a callback that checks the whole segment
against walls and terrain. Apply the returned velocity for one step, then
recompute. Zero means wait. None means no sampled option was safe, so
resolve contact or replan. Keep collision sweeps for unexpected motion.
The search samples up to 48 headings at four speeds against each neighbor.
Cull distant disks first and separate storeys before calling.

## Layered VFX

See [VFX](VFX.md) for spell recipes, GPU fields, the capture tool, replay checks and the CPU stress case. The effects suite also checks that layered casts restore the background on cancellation.

## Relative UI placement

Use the same resolved rectangles for painting and input. All values here are
in design units. For mouse input call `renderer::pointer_scaled` with the
window size and the same scale as the canvas or landscape.

```rust
use glam::vec2;
use world_viewer::widgets::{Anchor::*, Dock, Movable, Place};

let corner = Place::new(TopRight, vec2(-16., 16.));
let panels = corner.stack(ui.layout(), &[vec2(320., 180.), vec2(270., 120.)], 8.);
let close = Place::new(TopRight, vec2(-6., 6.)).inside(panels[0], vec2(24., 24.));
let beside = Dock::new(TopRight, TopLeft, vec2(8., 0.));
let popup = beside.rect(ui.layout(), close, vec2(240., 150.));
let mut panel = Movable::new(corner);
panel.dock(beside, panels[0]); // once
```

Call `panel.set_parent(current_parent_rect)` after every layout and after
restoring a saved panel. Use the existing `rect`, `press`, `drag`, `release`
and `cancel` methods. Movement undocks, a click retains docking, and cancel
restores it. Save the whole Movable for a docked panel and keep the target
ID in the game. Parent geometry and transient capture are skipped by serde.
Stacks preserve spacing even if their total height exceeds the screen.
Use `Anchors { min, max, offset_min, offset_max }.rect(parent)` for stretching.
`Panel::scaled` expects its cursor in design units like `Panel::fitted`.

From tools/world-viewer run `cargo test --locked --lib widgets::layout`
and `cargo test --locked --test buttons`. The pixel fixtures set their
design grid explicitly so button borders land on the sampled pixels.
