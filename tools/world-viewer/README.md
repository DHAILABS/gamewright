# The renderer and its scene viewer

This folder holds Gamewright's renderer, its example programs and `world-viewer`, a small tool that plays back a captured scene and measures it. The tool has no simulation or game UI. Use a fresh output directory per run.

For the playable binary sharing this renderer, see [The Lantern Archive](../../docs/ROOM.md).

## Build and run

Supply a v1 scene folder and a new result directory. No captured scene comes with the source. Run from the repository root.

```sh
cargo build --release --locked --manifest-path tools/world-viewer/Cargo.toml --bin world-viewer
tools/world-viewer/target/release/world-viewer --scene "$SCENE" --replay --output "$OUTPUT"
```

With `--replay`, the camera stays at the first key during loading. The viewer
waits for all referenced instances and drains the GPU queue once. It then
plays the route once using elapsed seconds, renders the exact last pose, saves
the results and exits. A single key gives one fully loaded frame. Position,
vertical FOV and clipping distances interpolate linearly. Orientation uses
quaternion interpolation along the shorter arc.

Omit `--replay` for free flight from the first pose. Use WASD to fly, Q/E to
descend or climb, arrows to turn and left Shift for speed. Escape or closing
the window saves the current frame and metrics. An interrupted replay has
`replay_completed: false`. Force-killing the process can lose the results.

## Capture v1

The directory contains `scene.json` and relative file paths inside that
directory. Extra JSON fields are ignored. This example has one untextured
surface and one camera pose.

```json
{
  "version": 1,
  "meshes": [
    {"id": 0, "vertices": "0.vtx", "indices": "0.idx", "color": [1,1,1,1], "texture": ""}
  ],
  "instances": [
    {"mesh": 0, "transform": [1,0,0,0, 0,1,0,0, 0,0,1,0], "kind": "terrain"}
  ],
  "camera": [
    {"t": 0, "transform": [1,0,0,0, 0,1,0,0, 0,0,1,3], "fov_y": 70, "near": 0.1, "far": 1000}
  ]
}
```

- Each unique u32 mesh ID represents one triangle surface. Each vertex is
  eight little-endian f32 values, position XYZ, normal XYZ and UV. Each
  triangle is three little-endian u32 indices. Both files are headerless.
  Export counterclockwise front faces. The renderer culls back faces.
- The world uses coordinates in metres, right-handed with Y up and
  forward along −Z. Both transforms are row-major 3×4 local-to-world matrices.
  Camera poses need a rigid basis and strictly increasing timestamps in seconds.
  FOV is vertical in degrees. The route clock starts at the first timestamp.
- Color is linear RGBA. PNG albedo is sRGB with linear filtering and repeat.
  Empty texture means white. The fragment shader discards alpha below 0.5.
  It multiplies albedo by 0.35 ambient plus 0.65 diffuse from the normalized
  direction (0.4, 0.8, 0.3). The clear color is linear RGB (0.45, 0.65, 0.9).

## Loading and drawing

The viewer indexes the manifest up front. One worker reads mesh files and
decodes textures in order of distance to the centres of 32 m XZ cells. It
uses instance origins to assign cells, prioritizes terrain within each cell
and reorders pending cells when the camera crosses a cell boundary. Two
decoded batches can wait in the queue. Each input file is limited to 128 MiB
and PNG dimensions to 8192 per side.

The renderer uploads at most 64 batches and 8 MiB of scene data per frame.
Larger uploads span frames. Mesh IDs and texture paths share GPU resources.
Each draw batches up to 4096 instances of one surface and kind in a cell.
The renderer tests transformed batch bounds against all six frustum planes.
A depth buffer handles overlap. The scene and recorded frame samples stay in
memory until exit. There is no eviction.

## Reading the results

The viewer renders at 1008 × 630 and scales linearly into a requested 1440 × 900
physical window. It prefers Immediate presentation, then Mailbox, then FIFO.
The compositor can still throttle presentation. Check the actual dimensions,
mode, backend, driver, device type and build flags in `metrics.json`. Check the
same capture and camera endpoint in each renderer before comparing numbers.

- `screenshot.png` is the last 1008 × 630 color buffer before scaling. Readback,
  PNG encoding and report writing happen after measurement.
- `first_terrain_draw_ms` runs from before opening the manifest through the
  first present call with an in-frustum batch of kind `terrain`. It is null
  when there is none. This is a proxy for ground arrival. It cannot establish
  pixel coverage, collision or playability. `ready_ms` includes startup, loading
  and the final queue drain. File and driver caches may already be warm.
- `loading` and `steady` each report frame count, FPS, interval percentiles,
  worst frame and counts above 50 and 100 ms. `frames` holds the individual
  samples. `wall_ms` measures successive present calls, starting at renderer
  setup completion and resetting after the drain. `acquire_ms` measures
  waiting for a surface image. `cpu_submit_ms` measures elapsed time from
  acquisition through submission, including camera work, uploads and driver
  waits. It excludes the decoder thread.
- `gpu_ms` measures the world and scaling passes with asynchronous GPU
  timestamps. It excludes uploads before the first pass and display scanout.
  Unsupported, busy or failed queries leave nulls. Check the sample count.
- Compare `scene` against `loaded_instances`, `loaded_kinds` and
  `allocated_meshes`. Unreferenced surfaces stay on disk. Per-frame `visible`
  counts submitted batches, instances and triangles. Some can be occluded
  or clipped. `uploaded_bytes` counts scene payload. Linux `peak_rss_kib`
  reports the process high-water mark before writing output. GPU residency
  is not measured.

The comparison covers static captured surfaces only. It omits animation,
shadows, fog, material-specific shaders, blended transparency, mipmaps, LOD
changes and post-processing. Mirrored winding needs correction at export.
Overdraw can differ between renderers. Report these differences and exporter omissions
alongside performance. A monitor refresh cap, a software adapter or an incomplete
scene can invalidate a comparison.

## Offscreen check

`cargo test --locked --manifest-path tools/world-viewer/Cargo.toml renderer::captured_surface_offscreen -- --exact`
loads a temporary capture and checks the submitted instances and a rendered
pixel. It needs a wgpu adapter. Software Vulkan works without a window.

For a still image without opening a window, use `--offscreen --scene DIR --output NEW_DIR`. This uses the first recorded camera pose and waits for the scene to load. The output contains a screenshot and visible draw counts. This mode does not benchmark frame timing.

### Find a frame regression

Call `Landscape::probe` with a frozen camera, the real overlay callback and physical render sizes. The report includes the adapter, sample count, terrain and instance triangles, submitted camera and shadow triangles, glyphs and HUD vertices. Each case drops three warmup frames. Fixed views measure 21 frames. Walk cameras also run a 240-frame orbit around the player in 1.5° steps at the original pitch. This isolates changes in visibility and draw cost with the same scene and HUD. Version 2 reports include a per-run sample count and the slowest measured frame with its visible triangle counts. For an orbit, multiply the zero-based slowest frame index by 1.5° to reproduce its rotation around positive Y. The other triangle counters describe the final frame. Compare full and repeat first to spot clock or load changes. The controls remove the HUD, reuse the first warmup shadow map with a fixed scene (frozen_shadow), replace model lighting and haze with vertex color while keeping cutaway and depth (flat_models), or remove all model draws including shadows (no_models). Only the last control changes ground visibility.

The probe waits for the queue after every frame. Its wall times include CPU work and the remaining queue wait. The wait alone cannot measure GPU execution. Measurements exclude game updates, surface presentation, readback and PNG encoding. Use `FrameTrace` at presentation to sample actual intervals without forcing a wait. Each JSONL record summarizes up to 120 intervals and reports how many exceeded 20 ms.

Use a fresh trace filename for each session. Live traces append. The checker exits 1 when a complete scene or live p95 exceeds the budget. Specify `--budget` in ms to change it. Set `GW_MSAA=1` for a separate single-sample run. Use `GW_MSAA=4` to compare 4× MSAA. `Display::synced` gives FIFO presentation. Use `GW_PRESENT_MODE=immediate` to compare uncapped presentation where supported. The benchmark viewer defaults to uncapped and accepts `GW_PRESENT_MODE=fifo` for comparison. Check adapter, background load, scene and resolution before comparing reports across runs.

On Linux with Weston 14 and a GPU-backed headless GL renderer, `tools/trace-window.sh /tmp/test.jsonl path/to/game` launches a private 1920 × 1200 virtual display, collects five reports, checks the budget and terminates the test process. The compositor runs at 60 Hz with a 16 ms repaint window. Check the adapter printed at startup. Virtual presentation times depend on that compositor and can differ from a physical screen.

### Camera motion

Use `GW_CAMERA_SWEEP=1 tools/trace-window.sh /tmp/orbit.jsonl path/to/game` for a repeatable orbit . The camera turns 1.5° per frame and tilts up and down once per revolution. The sweep uses the same rotation math as mouse input and leaves the hero stationary. A slow frame slows the sweep, so every run samples the same views.

For a manual test, set only `GW_FRAME_TRACE` and drag the mouse during play. The trace records the time from the latest camera input handled by the client to the CPU call that presents that frame. For a sweep, timing starts at the synthetic camera step. Neither measurement includes hardware input delivery, GPU queuing or monitor scanout. Compare `frame_ms`, `acquire_ms`, `draw_ms` and `present_ms` to locate stalls.


For presentation comparisons, `GW_FRAME_LATENCY=1` requests a one-frame queue where supported. The Vulkan surface may require more swapchain images. `GW_PRESENT_MODE=mailbox` requests mailbox mode if available. `GW_NOTIFY_PRESENT=1` enables winit pre-presentation notifications. Change one variable at a time and repeat the baseline under comparable CPU and GPU load.

### Model depth prepass

Landscape rendering first draws visible model depth, including player cutaway. A second draw shades samples matching that depth. The shadow map still includes all casters in the light volume. This trades a second vertex pass for less shading of hidden surfaces. Use `GW_DEPTH_PREPASS=0` to compare the previous path. Use `Landscape::configured` to select both prepass and multisampling explicitly in a test. The resolution test compares pixels with two overlapping models, with and without camera cutaway at 1× and 4×. Coincident surfaces can still produce different winners on depth ties. Avoid duplicate coplanar geometry.

Use `GW_TRACE_SIZE=3440x1440 GW_CAMERA_SWEEP=1 tools/trace-window.sh /tmp/wide.jsonl path/to/game` for a sized live run. The script checks the actual render extent. The output contains one `slowest` object per interval with exact frame index, CPU stages, acquisition, drawing, presentation and the gap between frames. Call `FrameTrace::begin` before update and `stage` at named boundaries. Use static labels and keep credentials and gameplay data out of traces.

### Diagnosing a missed frame

Use `python3 tools/frame-budget.py --hitches --max-frame 20 --max-uploads 1 captures/orbit.jsonl` on a live trace. Each 120-interval group retains the three preceding intervals and one following interval around each interval above 20 ms within that group. Overlapping windows merge. The first presentation starts the clock. Draw IDs let delayed GPU results follow the correct frame. A dash means unavailable. The engine discards results that arrive after publication. It never waits for a free timing slot.

On timestamp-capable adapters `gpu_main_ms` covers the main scene through the final scaler. Earlier reflection and shadow passes have separate timings. With post-processing active, the trace also separates the HUD and the work between the scene and HUD. See [GPU passes](../../docs/ENGINE-CHECKS.md#gpu-passes) for fields and integration. The CPU may present a frame while older submissions are running. Avoid attributing a presentation stall to the GPU time in that row alone. Compare with `GW_GPU_TRACE=0` to check overhead. Set `--gpu-budget 16` to require a main GPU p95 of at most 16 ms in each group. Use `GW_WARM_SCENE=1` to exercise the graphics pipelines offscreen once during loading. The additional loading wait is measured independently and warmup remains disabled by default.
