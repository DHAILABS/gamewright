# Play and record Gamewright

Build from the repository root. The City and Observatory generate their own
assets. For the Wilderness, [build the four Meshwright recipes first](../examples/wilderness/README.md).

```sh
cd tools/world-viewer
cargo build --locked --bin city --bin observatory --bin wilderness --example score
target/debug/city --quality high
target/debug/observatory --quality low
target/debug/wilderness --quality low
```

Walk with WASD, hold left Shift to run and turn with the arrow keys. Escape quits.
Low draws at 640 × 400, high at 1280 × 800 with bloom and softer shadows.
The [runner](../tools/world-viewer/src/bin/common/mod.rs) handles window,
focus loss, resize, benchmarking and offline capture. On Linux use a working
Wayland session or X11 with libxkbcommon-x11. Use `--smoke-window` to acquire
and present three desktop frames then exit. The window requests hidden mode,
which some compositors may ignore.

## The Last Ward

[Watch the battle](media/last-ward.mp4) or [run the 32-fighter replay](LAST-WARD.md).
This separate example uses Gamewright's desktop runner, the CC0 ground pictures in `examples/ground`
and procedurally built armour and scenery. The camera follows the choreography.

## The Living City

[Market source](../tools/world-viewer/src/bin/city/main.rs) builds 18 shops,
two clock towers and 36 residents with four clothing colours. Press E near
a resident to stop for a short exchange. Press again or walk away to leave.
Use Z and X to move the sun and change work hours. Residents begin leaving
at 18:30 and return from 07:00. A daily schedule and staggered shifts distribute
path requests. The navigator checks a direct path and a shop entrance before
searching a grid. Pedestrians can pass through one another. Buildings and
counters block the player. The camera takes a street approach, leaves a shop
and follows the evening departures. High quality adds bloom on lanterns.

## The Arcane Observatory

[Orrery source](../tools/world-viewer/src/bin/observatory/main.rs) animates
three tilted brass rings around a crystal with a metallic roughness map and
a pulsing material instance. Press Space to send twelve arcs into a stone seal.
At impact the supports fail, releasing 72 pieces and a limited number of debris
bursts. R rebuilds the seal. The collision boundary follows the seal state,
with loose blocks treated as visual debris. The film moves from a close look
at the mechanism to the collapse and a crane shot. High adds a light shaft
and temporal filtering. The rings, architecture and figures use the same
[procedural mesh helpers](../tools/world-viewer/src/bin/common/architecture.rs).

The seal breaks at frame 22 of the 48-frame high-quality check. Moving
effect compilation and [pipeline preparation](VFX.md#presets-for-game-code)
into loading reduced submission time on Linux AMD Rembrandt from 19.9 to
6.2 ms on Vulkan and 21.0 to 7.0 ms on OpenGL in paired runs on 15 December.
The whole frame took 27.0 and 27.8 ms respectively, down from 40.5 and
42.4 ms. Separate captures of frames 0–29 matched byte for byte before
and after the change on each backend. Load time is outside these timings.

## Rectangular area lights

The [lighting study](../tools/world-viewer/examples/area_lights.rs) builds a
studio with polished metal, copper and a rough teal finish. Render it
headlessly from `tools/world-viewer`. All geometry and materials are generated
in memory.

```sh
mkdir -p ../../captures/runtime
cargo build --locked --example area_lights
for rig in studio moonlit_window hearth portal; do
    target/debug/examples/area_lights --rig "$rig" --frames 32 \
        --output "../../captures/runtime/area-$rig.png"
done
```

| Prefab | What to look for |
| --- | --- |
| `studio` | Warm and cool side lights, an overhead strip and a narrow front reflection |
| `moonlit_window` | Two panes separated by a dark bar on polished metal, merging on copper |
| `hearth` | Amber light from below with a cool rim overhead |
| `portal` | Two-sided violet and teal panels and an upward-facing threshold |

Edit the [world file](../examples/world/lighting.world.json) between runs or
pass a copy with `--library path/to/lights.world.json`. The example reads
it at startup. Use `--panels 1` to isolate the first panel or `--panels 0`
for ambient alone. See the [light API](ENGINE-CHECKS.md#local-lights-and-post-processing)
and [prefab example](WORLD-SCENES.md#components).

At 1280 × 800, `--frames` reports the median wall time per frame and the
GPU scene pass in milliseconds when timestamp queries are available. It
omits the first frame and PNG readback. Four panels overlap most of the
frame, so this measures a demanding case. Keep panel ranges local in games.

On the Linux RADV Rembrandt host on 15 December, two runs of 32 measured
frames in opposite panel order gave these medians for `studio`. These are
offscreen measurements with a queue wait, taken on a shared machine.

| Panels | GPU scene pass | Whole frame |
| --- | --- | --- |
| 0 | 3.01–3.17 ms | 6.30–6.32 ms |
| 1 | 7.31–7.33 ms | 10.75–10.83 ms |
| 4 | 18.69–18.75 ms | 22.37–22.47 ms |

## Twin gates and indirect light

The [twin gates example](../tools/world-viewer/examples/indirect.rs)
shows how an emissive surface colours the floor, columns and cornice
in the same frame. Both discs are painted with an emissive texture.
The hall has a dim sun and fill. Local lights and bloom are off.
Run from `tools/world-viewer`.

```sh
out=../../captures/runtime
mkdir -p "$out"
cargo build --locked --example indirect
target/debug/examples/indirect --strength 0 --output "$out/gates-off.png"
target/debug/examples/indirect --quarter --output "$out/gates-quarter.png"
target/debug/examples/indirect --output "$out/gates-half.png"
```

Enable HDR post-processing on the renderer before constructing the
landscape. For a perspective walk camera, add indirect light to the
existing lens. This preserves the scene's other lens settings.

```rust
use world_viewer::lens::{Indirect, IndirectResolution, Lens};

scene.lens.get_or_insert_with(Lens::default).indirect = Some(Indirect {
    resolution: IndirectResolution::Quarter,
    radius: 4.0,
    strength: 1.0,
    max_radiance: 4.0,
});
```

An enabled pass reconstructs normals from depth, samples 24 directions
on a spiral and checks three points for obstructions along each accepted
segment. A spatial filter respects changes in depth and normal. The
renderer adds the result after temporal resolve and before water, mist,
blur, bloom, tone mapping and the HUD. The bounce never enters history.
Changing between half and quarter resolution resizes three RGBA16F
textures and keeps the pipelines. At 1280 × 800 these textures use about
5.86 MiB at half or 1.46 MiB at quarter, excluding driver overhead.

The default lens leaves indirect lighting off. `Indirect::default()` uses
half resolution, 3 m reach, gain 0.65 and an HDR ceiling of 4. Positive
values clamp to 0.05–16 m, gain up to 2 and ceiling up to 64. Any
nonpositive or nonfinite setting bypasses the effect. Lower the ceiling
to tame hot highlights. Set `indirect` to `None` to disable it.

Only visible colour and depth are available. Receiver colour is estimated
from the shaded image. Thin barriers, transparent objects and screen edges
can give incomplete or misplaced light. Use local lights for a spell that
must illuminate a room after it leaves the frame. Directional probes can
still supply indirect light from outside the view.

On 15 December 2026 two passes through the quality settings in opposite
orders gave these median times in milliseconds on Linux AMD Rembrandt.
Each run measured 32 synchronized frames at 1280 × 800 after one warmup.
The GPU interval includes all post-processing between the scene and HUD.
Shader setup and PNG readback are outside the measurement.

| Backend | Bounce | GPU post-processing | Whole frame |
| --- | --- | ---: | ---: |
| Vulkan | Off | 1.90–2.04 | 5.69–5.91 |
| Vulkan | Quarter | 5.21–5.24 | 9.94–10.20 |
| Vulkan | Half | 10.19–10.28 | 16.56–16.71 |
| OpenGL | Off | 2.28–2.32 | 6.09–6.29 |
| OpenGL | Quarter | 6.39–6.51 | 11.17–12.72 |
| OpenGL | Half | 12.97–13.02 | 18.08 |

## Export a film

In tools/world-viewer, substitute city, observatory or wilderness for the name.
Use a fresh output folder and render from frame zero for history, particles
and simulation. The score is generated offline. Interactive builds are silent.

```sh
name=observatory
out=../../captures/runtime
target/debug/$name --record "$out/$name-film" --frames 288 --fps 24
target/debug/examples/score "$name" "$out/$name.wav"
ffmpeg -framerate 24 -i "$out/$name-film/%05d.png" -i "$out/$name.wav" \
  -c:v libx264 -pix_fmt yuv420p -crf 16 -c:a aac -b:a 192k -movflags +faststart "$out/$name.mp4"
```

Once all three films and original WAV scores are in the same folder, run
`python3 tools/showcase-reel.py captures/runtime` from the repository root.
This checks each film, joins the video without recompressing it and encodes
the sound from the source scores. It checks 864 frames, 36 seconds and
48 kHz stereo, then decodes the full result before replacing `gamewright.mp4`.

## Native graphics checks

From a clean checkout with Python 3, Git and Rust, run one of these from
the repository root. The [runner](../tools/qualify_renderer.py) builds the
locked development targets and uses Cargo's reported executable paths.
It works with a separate `CARGO_TARGET_DIR`. It needs no generated assets.

```sh
python3 tools/qualify_renderer.py --backend metal --window
python3 tools/qualify_renderer.py --backend vulkan --window
python3 tools/qualify_renderer.py --backend gl --window
python3 tools/qualify_renderer.py --backend dx12 --window
```

Omit `--window` on a machine without an interactive desktop. That switch
adds three low-quality City frames on a real surface. The other checks
run offscreen. Eight tests cover area light shading and prefab changes,
indirect lighting, [projected texture maps](VFX.md#texture-maps), shadow
coverage, lens history, volume depth with and without MSAA, and live GPU
tracing. The runner then renders the studio with 0, 1 and 4
panels for 32 measured frames each, followed by 48 frames each of City
and Observatory on high at four simulation steps per second. Frame times
include a queue wait. The first frame is excluded from each median.

The printed directory under `captures/runtime` contains `report.json`,
`tests.log`, three studio PNGs and two frame traces. To choose a fresh
directory, pass `--output PATH`. The report records the revision, system,
compiler, actual adapter and backend. A run fails if the selected backend
differs from the reported one or two panel counts give identical images.
Independent checks continue after a failed test. Look at `failures` and
the test log before using any partial results. Missing GPU counters and
unavailable memory readings are null. Compare PNG hashes only on the same
hardware, backend and driver.

### First Metal run

On 15 December 2026 an Intel i7-8850H Mac with 16 GB of RAM, macOS 14.5,
Rust 1.92.0 and a Radeon Pro 560X ran the same workloads at `1cb197b`.
The first build exposed a missing `bytemuck` feature for the GPU query
arrays. The tester added `--features bytemuck/min_const_generics` to the
Cargo commands. Revision `e76f318` declares this dependency directly.

All six tests passed. City presented three frames through Metal at
2240 × 1400 with FIFO presentation. GPU timestamps were unavailable
and memory readings were null. The table gives synchronized wall times
in milliseconds. A background disk scan was active during this run.

| Workload | Median | p95 | Slowest after warmup |
| --- | ---: | ---: | ---: |
| Studio, 0 panels | 9.52 | — | — |
| Studio, 1 panel | 13.00 | — | — |
| Studio, 4 panels | 20.97 | — | — |
| City, high | 10.32 | 11.35 | 11.75 |
| Observatory, high | 22.62 | 33.52 | 353.78 |

### Metal follow-up

On 15 December the same Intel Mac ran `5950361` without extra Cargo flags.
All six tests in that revision passed. City again presented three frames at
2240 × 1400. The studio medians for 0, 1 and 4 panels were 9.67, 13.04
and 20.86 ms. GPU timestamps remained unavailable. The following wall
times in milliseconds exclude frame 0.

| Workload | Median | p95 | Slowest frame | Total | Submit | Wait |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| City, high | 9.550 | 10.030 | 11 | 10.346 | 4.207 | 6.139 |
| Observatory, high | 23.353 | 29.540 | 22 | 42.396 | 13.077 | 29.318 |

Frame 22, when the Observatory seal breaks, was the only frame above
100 ms after warmup in the original trace. It took 353.776 ms, including
323.631 ms to submit and 30.145 ms waiting. With pipelines prepared
during loading, almost all of the improvement came from submission.
The seal break remained the slowest frame. The median changed little.

## Regressions and endurance

From the root run `python3 tools/showcase-check.py --output captures/first.json`.
Repeat on the same GPU, driver, build profile and workload with
`python3 tools/showcase-check.py --baseline captures/first.json`. Keep other GPU
jobs idle. Exact hashes cover the first three low frames in two fresh processes.
The benchmark samples both qualities at four frames per simulated second for
12 seconds. Input mode drives movement, turning, weather and actions for
1,200 low frames at 24 simulation steps per second. Increase `--soak` for
longer runs. This synthetic input is separate from the desktop surface test.

The report counts synchronized frames over 16.67 ms after the first frame.
The default relative tolerance is 30% on median, p95 and peak resident memory.
Linux also checks a 64 MiB limit on peak growth after the first quarter of
the input run. A null memory reading means unavailable. These checks measure
process high water, exclude GPU allocations and cannot rule out slower leaks.
Use `--trace run.jsonl` on each executable for individual timings.

### Diagnosing a slow frame

The JSON report keeps the slowest frame after warmup in `worst_frame`.
Each entry in `timings` lists the sample count, median, p95, maximum and
frame of that maximum. All durations are milliseconds. For a full trace
from the viewer directory, run

```sh
target/debug/wilderness --quality low --fps 4 --frames 48 --trace /tmp/wilderness.jsonl
```

* `submit_ms` measures elapsed time from the start of the game frame through
  submission, including any loading stalls. `wait_ms` covers the remaining
  queue wait and timestamp readback. Together they give the frame wall time.
* Wilderness reports terrain streaming and forest placement inside submission,
  plus the cumulative terrain upload count and resident CPU patch bytes.
  Scripted shots warm the next region in the background. Free movement
  keeps the current region visible until the new one is ready.
* On timestamp-capable devices, `gpu` reports the near sun map in
  `shadow_ms`, the sum of the far maps in `cascades_ms` and all local
  shadow faces in `local_shadows_ms`. A planar reflection has a separate
  `reflection_ms` including its own shadow passes. When the main view
  reuses those maps, its corresponding shadow times are 0 ms and
  `shadow_passes_skipped` counts the saved sun maps and local cube faces.
  Sums exclude gaps between passes. Earlier compute work falls outside
  these measurements.
* `scene_ms` includes the HUD when drawn together. A separate HUD reports
  `hud_ms` and the interval from scene end to HUD start in `post_ms`.
  The interval includes post effects and any gaps. GPU work overlaps
  CPU work. Adding these times to wall time double counts it.

An unavailable pass is null. Use `GW_GPU_TRACE=0` to disable timestamp
queries while retaining wall times. Collect a fresh baseline with the same
timestamp setting before comparing reports.

### Local measurements

These observations are from debug builds on AMD Rembrandt using Vulkan
and synchronous completion. They include frame preparation and GPU work.
They exclude capture encoding. They are useful for locating hitches and
depend on system load.

| 288-frame high-quality film | Median ms | p95 ms | p99 ms |
|---|---:|---:|---:|
| Wilderness | 52.21 | 63.11 | 98.59 |
| Living City | 12.27 | 56.57 | 58.34 |
| Arcane Observatory | 19.36 | 25.48 | 34.61 |

A separate 48-frame Wilderness traversal at four samples per second took
14.78 ms median and 43.65 ms p95 on low. The same traversal on high took
50.26 ms median and 86.64 ms p95. After reusing per-cell triangle ranges
the low p95 was down from 80.59 ms on one earlier run. Repeat before
attributing the entire change to the optimization. All three games showed
zero growth in Linux process peak resident memory from the first quarter
to the end of the 1,800-frame input check before that last terrain change.

### 15 December 2026 terrain cut

The 48-frame debug traversal above crosses a region boundary at frame 16.
These Vulkan runs on Rembrandt used timestamps at both qualities, excluded
frame zero from p95 and omitted PNG recording. The columns pair low / high
in milliseconds. Submit includes terrain, vegetation and render preparation.

| Configuration | Frame 16 submit | Frame 16 terrain | Whole traversal p95 |
|---|---:|---:|---:|
| Before streaming changes | 107.2 / 115.1 | Unavailable | 46.1 / 85.7 |
| Shared terrain indices and reduced sampling | 84.9 / 90.8 | 65.7 / 59.5 | 27.0 / 67.3 |
| Plus lookahead, three workers | 60.4 / 66.2 | 39.6 / 35.2 | 28.4 / 66.2 |
| Adaptive workers, concurrent build | 34.6 / 41.1 | 11.9 / 5.5 | 63.1 / 108.9 |
| Repeat during build | 34.8 / 41.9 | 12.7 / 6.4 | 65.6 / 117.3 |

The final configuration allows up to eight workers on this 12-thread host.
The cut took less preparation time in both loaded runs. Overall p95 rose
under load. The median low-quality primary shadow pass ranged from 9.7 ms
to 19.4 ms across the runs. Profile that pass separately before drawing
conclusions about sustained frame rate.

A separate PNG comparison against the original traversal matched all 48
low frames and 46 high frames byte for byte. High frames 45 and 46 in rain
differed in six and five colour channels respectively, with maximum channel
changes of 7 and 38 out of 255. The differences varied on repeat capture.
Their cause remains unresolved.

### Sun shadows and camera cuts

In scenes with alpha cutouts, the engine projects all eight corners of
the current camera frustum into each directional shadow map. A scissor
rectangle limits the draw. Depth triangles cover the remaining area outside
the projected silhouette so the GPU can skip hidden leaf texture reads.
A 12-texel margin covers the shadow filter and normal bias. The light still
sees off-camera trees that cast shadows into the image. Opaque-only scenes
skip the extra draw. Set `Landscape::trim_sun_shadows` to false before
building a map intended for reuse with another view.

After a camera cut or an origin change, call `Renderer::reset_history()`.
The next frame ignores prior colour and motion while retaining compatible
lens pipelines and textures. Resizing and changing sample count still
rebuild the required attachments.

For a pixel check with the generated tree assets, run from tools/world-viewer

```sh
cargo test --test lighting wind_moves_branches -- --ignored
cargo test --test lighting trimmed_sun_maps
```

The second check needs no Wilderness assets. It compares full and trimmed
maps with alpha cutouts, three cascades, two local shadow lights and a
planar reflection, then removes the optional passes to check the trace.

#### Wilderness before and after

Paired local runs on Linux, RADV Rembrandt, Mesa 26.0.8 and Vulkan,
15 December 2026. The reference was `52b8ec8` including terrain lookahead.
Both debug binaries traced the same 48-frame route at four simulation
steps per second without PNG recording. Timings in milliseconds exclude
the first frame and include synchronous GPU completion. Low is 640 × 400
and high is 1280 × 800. Shadow time is the near sun pass only.

| Quality and build | Median frame | p95 frame | Median shadow | Frame 16 at the cut |
|---|---:|---:|---:|---:|
| Low, reference | 15.32 | 29.88 | 9.96 | 43.11 |
| Low, trimmed and lens reset in place | 9.24 | 17.49 | 2.88 | 15.15 |
| High, reference | 50.86 | 64.88 | 19.49 | 64.88 |
| High, trimmed and lens reset in place | 33.86 | 50.26 | 6.52 | 41.94 |

Seven of the 47 measured low frames and every high frame exceeded
16.67 ms. Near shadows still cost 18.67 ms at p95 on high. Median high
costs for the distant map, main scene and post interval were 5.66, 10.78
and 6.37 ms. In a separate showcase check the new build measured 9.0 and
38.3 ms median for low and high. These are observations on one shared
machine. Recheck on target hardware before setting a frame budget.

The shadow-only change matched all 96 PNGs against the reference. The
capture including lens reuse matched all low frames and 46 high frames.
The two rain frames with known variability differed in three pixels
total, with maximum channel changes of 7 and 2 respectively.
