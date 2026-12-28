# The Living Kingdom

**First built with Gamewright 0.1.0-alpha.2 · 15 December 2026**

Ride out of the guildhall at dawn. Trade for lantern oil, take a message across a flooded valley, break four seals and ring the bells before returning to town. The guided route covers 3.66 km in a simulated day. The market, guildhall, inn, orchard, river, ridge and harbour share a continuous space.

## Play and reproduce

From the repository root or an extracted SDK, run the following commands separately.

```sh
cargo run --locked --manifest-path games/kingdom/Cargo.toml -- --quality low
cargo run --locked --manifest-path games/kingdom/Cargo.toml -- --check
cargo run --locked --manifest-path games/kingdom/Cargo.toml -- --network-check
cargo run --locked --manifest-path games/kingdom/Cargo.toml -- --debug charter 1
```

Use WASD to walk, the arrow keys to turn, Shift to run, E to interact and 1 and 2 to cast. Follow the compass and distance. The water and slope change the gait automatically. I opens the satchel and L switches some labels to Norwegian. F5 saves a solo game and F9 resumes it. See the [game instructions](../games/kingdom/README.md) for controller, touch, private parties and score export.

The automated courier uses the same movement, proximity, trade and spell rules as a player. The route takes 35,968 ticks at 30 Hz across 34 stops. It ends with 25 coins, four opened seals, four shop visits and four bells. The save test takes a checkpoint after tick 18,112, compares every subsequent player state with the uninterrupted run and rejects a modified inventory. After a reload the residents resume their schedule from their spawn points. Their exact positions and transient particles are outside the save.

The game uses an original low-poly kit shared with [The Long Road](LONG-ROAD.md). The horse, stag, sailboats and market pieces are procedural models. Some props are decorative. Swimming and climbing follow the terrain. The bells and dialogue form a scripted quest.

## What to reuse

| Area | Implementation and evidence | Current limit |
|---|---|---|
| Preparation | [Preparation, Progress and Budget](../crates/gamewright/src/loading.rs) give a worker cancellation points, a service callback and shared byte reservations. [Desktop startup](../tools/world-viewer/src/desktop/prepared.rs) creates the window, presents a splash, prepares the game on a worker and draws once to warm pipelines. | Display creation occurs on the main thread. The game must keep device APIs that require that thread out of the worker. Budget counters cover explicitly reserved payloads. |
| Rendering | [Lighting tests](../tools/world-viewer/tests/lighting.rs) and [shadow tests](../tools/world-viewer/tests/shadows.rs) exercise screen-space bounce, fog, reflections, exposure and local lights. The grading hook accepts trusted WGSL, rejects invalid code and retains the prior pipeline. | Bounce and reflections miss offscreen detail. Reprojection has limited motion coverage. The grade hook is for trusted code. |
| Animation | [Rig helpers](../crates/scene/src/gait/rig.rs) remap rest-relative poses, evaluate a blend graph, constrain several joints and mix a physical pose back into animation. A fixture checks pinned feet during recovery. | The demo uses procedural gaits. The rig fixture is a small skeleton. Production humanoid retargeting and general ragdoll recovery still need content tests. |
| Navigation | [Streets](../crates/scene/src/crowd.rs) shares routes, invalidates them when cells change and separates neighbours. The town switches between two prepared layouts every 15 seconds. Thirty-two residents change destinations every minute. | Closures are discrete. The 28 stags follow timed paths outside town. There is no general wildlife planner. |
| Scenes | [District](../crates/scene/src/district.rs) composes nested double-precision poses, rotations and nonuniform scales. The test reapplies edits and rebases far from zero. [The town](../games/kingdom/src/view.rs) uses an origin at one billion units. The roof opens as the courier enters. | Visible props are culled from resident records. [Terrain pages](../games/kingdom/src/country.rs) stream separately. The older physics binding retains yaw and uniform scale restrictions. |
| Multiplayer | A [dedicated server](../games/kingdom/src/network.rs) accepts inputs, limits simulation advance, tracks progress per player and returns up to 16 nearby peers within 32 m. The client predicts and reconciles. | The 48-client exercise uses separate local processes and simulated faults. The shared-key protocol assumes trusted participants. Public matchmaking, encryption and persistent accounts are outside this preview. |
| Interface | The [dialogue](../games/kingdom/ui/dialogue.ui.json) and [satchel](../games/kingdom/ui/satchel.ui.json) templates work with default assets. The [test](../games/kingdom/tests/interface.rs) covers focus speech, disabled choices, translated counts, scrolling and hit testing at four sizes. | The running game uses its own compact HUD. Story text is English. Word emphasis is limited to left-to-right runs. Locale selection includes a subset of integer plural rules. |
| Audio | [Sound](../games/kingdom/src/sound.rs) plays a mono IMA ADPCM chime, listener-relative ambience with Doppler, occlusion through barriers and stereo room effects. Offline score export works without a sound device. | Native compressed effects use a 48 kHz mono profile. General stream decoding still uses ffmpeg. Hosted Windows and Mac playback was not heard. |
| 2D | [Layers](../crates/tiles/src/lamps.rs) combines stacked solid and opaque tiles, radial lights, occlusion and a bouncing disk. Open the satchel to see the light move across the map. | Cell shadows and simple contact response. No normal-mapped 2D renderer or general rigid body solver. |
| Input | [Controllers](../crates/devices/src/lib.rs) polls up to eight controllers through optional SDL2. Two virtual pads attached and detached on Linux. [Touch](../tools/world-viewer/src/desktop/touch.rs) tracks each contact, pressure, altitude when available and cancellation. | The game uses the first controller. Rumble, touch and pen hardware need physical tests. |
| Scripting | [Module and Program](../crates/gamewright/src/script.rs) validate dependency versions and link bounded inventory and dialogue instructions. A failed event leaves state intact. The charter debug command stops before the message with nine coins. | The instruction set is intentionally small. No native script debugger or extension marketplace. |
| Distribution | The [packager](../tools/road_package.py) and [installer](../tools/preview_install.py) test isolated builds, extracted routes, changed-file updates and rollback. | Packages are unsigned. |

### Keeping a live connection during preparation

When a graphics object must stay on the render thread, pass only owned CPU data into `Preparation::spawn`. Call `Progress::checkpoint` between batches and stop when it returns false. Display `Status::phase` and `Status::percent` in the foreground. Each poll can service the connection. On quit, dropping the preparation signals cancellation. Workers need to reach a checkpoint before they can stop.

After a CPU result arrives, upload bounded batches on the render thread and service the connection between batches. If a single graphics call can outlast the keepalive interval, the connection needs its own worker throughout startup. The game's `run_prepared` example transfers its renderer to a worker and requires a transferable game type.

## Full-day measurements

Run the following against the local native package from the checkout. Substitute the actual path to the extracted executable for `./play`.

```sh
./play --quality low --benchmark --fps 30 --frames 36001 --trace day.jsonl
python3 -B tools/kingdom_metrics.py day.jsonl
```

Linux x86-64, AMD Radeon Graphics (RADV Rembrandt), Vulkan, Mesa 26.0.8, Low at 640 × 400. Each run renders one frame per simulated tick without display pacing, including tick zero. The table covers 36,000 subsequent frames. These are offscreen work times. They do not measure display refresh rate, input latency or memory for the whole GPU.

| Run | Median | p95 | p99 | Slowest | Over 16.67 ms | Over 33.33 ms |
|---|---:|---:|---:|---:|---:|---:|
| Before preparing both street layouts | 5.70 ms | 7.32 ms | 9.47 ms | 71.23 ms | 112 | 60 |
| After, with concurrent work | 5.86 ms | 8.22 ms | 15.29 ms | 29.84 ms | 207 | 0 |
| Extracted Linux build, isolated repeat | 5.77 ms | 7.47 ms | 8.21 ms | 23.58 ms | 6 | 0 |

The first frame of the repeat took 46.50 ms. The 80 scheduled street changes went from a median 55.66 ms and a maximum 71.23 ms to a median 5.76 ms and a maximum 8.85 ms. Terrain published 115 times including startup. The slowest subsequent publication took 13.41 ms. Peak reported resident memory in the per-frame trace was 102,640 KiB. The terrain reservations peaked at 4,049,776 CPU bytes and 3,036,900 GPU bytes against 6 MiB and 5 MiB limits. The heaviest frame counts were 71,584 triangles and 407 instances.

The trace includes 8,207 mounted frames, 990 swimming, 908 climbing and 705 indoors. The [metrics script](../tools/kingdom_metrics.py) checks the clock, complete route, resident counts, traversal modes and both terrain budgets. The full-day repeat used `90b4e10`. The follow-up `6834cdb` adds reusable UI examples, package checks and Windows handling for oversized UDP packets. The final renderer change in `bf516b4` targets the High preset's extra reflection texture. Low does not request this texture.

### First water reflection on High

Two 30-second market runs at 1280 × 800 showed a repeatable spike at frame 229 as planar reflections came into range. The renderer was rebuilding the lens and indirect pipelines. It now keeps those pipelines and adds the mirror texture to the existing pass. The [regression test](../tools/world-viewer/src/lens.rs) checks pipeline identity, mirror reuse, history reset and invalidation on resize.

| High run | Frame 229 | Median | p95 | Slowest after startup | Over 16.67 ms | Over 33.33 ms |
|---|---:|---:|---:|---:|---:|---:|
| Before | 68.88 ms | 16.26 ms | 24.00 ms | 68.88 ms | 352 | 1 |
| Repeat before | 69.63 ms | 16.34 ms | 24.03 ms | 69.63 ms | 392 | 1 |
| After | 22.06 ms | 16.29 ms | 24.00 ms | 25.45 ms | 355 | 0 |

Use `--quality high --benchmark --fps 30 --frames 901` to repeat this sample. It covers the market, the guildhall and the first trade. Sustained 60 Hz on High remains open. The two presets use different resolutions and features.

A separate 41-image High comparison covered the whole day at 30-second intervals. All state details matched between `6834cdb` and `bf516b4`. Of the PNGs, 37 matched byte for byte. The other four differed by one pixel each, with a maximum channel difference of 14 out of 255.

## Native qualification

The hosted workflow and the local build use `bf516b4`. Each package runs the full CPU route and a separate 48-client loopback test. Twelve players join late, one resumes, and all 48 reconcile after wrong predictions. The test injects drops, duplicates and reordering. It checks convergence through tick 210. The graphics check captures 21 distinct images, one per simulated minute. Only Linux has a full frame-by-frame timed run.

| Platform | Adapter and API | Files reused | Patch size | Route, party and rollback |
|---|---|---:|---:|---|
| Linux x86-64 | AMD Radeon Graphics (RADV REMBRANDT) · Vulkan | 416 | 12,752 bytes | Passed |
| Windows x64 | Microsoft Basic Render Driver · Direct3D 12 | 406 | 11,883 bytes | Passed |
| macOS arm64 | Apple Paravirtual device · Metal | 369 | 11,422 bytes | Passed |

The Windows checkpoints matched the previous build byte for byte. On macOS, 20 images matched and the remaining image differed at one of 256,000 pixels. The local engine check passed all five stages. A separate pass over eleven renderer suites reported 136 passes and 13 ignored cases, including optional timing runs and tests needing generated assets.

The [machine-readable results](kingdom-results.json) include archive SHA-256 digests, rollout checks, the loading test and the timing summaries.

The Linux X11 keyboard run walked, toggled the satchel and language, saved, quit, relaunched, restored the position and reset. The Radeon window test presented three frames. During one launch the [join test](../tools/kingdom_join.py) relayed 85 authenticated requests and replies to a real loopback server over 3.6 seconds. On the final build with other builds and tests running, it relayed 94 pairs in a 5.9-second startup. The first request came 1.85 seconds after launching the process. This covers the loading interval. It does not exercise an external network.

```sh
python3 -B tools/road_package.py --kingdom --render --window
python3 -B tools/kingdom_join.py tools/world-viewer/target/debug/living-kingdom
tools/kingdom-window.sh
tools/kingdom-reel.sh
```

The window script uses Xvfb and xdotool on Linux. The reel uses FFmpeg with libx264 and the game's stereo score. It cuts twelve 2.5-second excerpts from high-quality play. The 448 × 280 and 960 × 600 versions live in `captures/kingdom`. The small file is 891,657 bytes.

## Install and recover

Use Python 3.11 or later. Keep a private, writable installation directory for each product. Obtain the archive hash from a trusted build report. The installer checks the outer digest, member paths and hashes, target, product and release line. A hash alone cannot establish who produced the archive.

```sh
python3 -B tools/preview_install.py --root "$HOME/Games/Kingdom" install "$ZIP" --sha256 "$SHA256"
python3 -B tools/preview_install.py --root "$HOME/Games/Kingdom" verify
python3 -B tools/preview_install.py --root "$HOME/Games/Kingdom" run -- --quality low
```

Build a patch with `python3 -B tools/preview_install.py delta old.zip new.zip patch.zip`. Pass the patch and its trusted digest to the same install command. A patch requires its exact base manifest. The installer copies unchanged members into a separate version, checks the result and atomically switches `current.json`. Use `rollback` after an update to select the previous verified version. Saves stay in the installation root. Retained versions use additional disk space. Only run one installer at a time. For the source SDK, work from a writable copy outside the verified version directory.

The [tests](../tools/test_preview_install.py) interrupt selection, corrupt installed files, omit a changed member and reject incompatible metadata, wrong hashes, unsafe names and duplicate paths. The package check uses a temporary README change, verifies the route before and after applying the delta and again after rollback. This tests file-level updates using an unchanged binary. A changed executable is transferred in full.

A second test applied the actual SDK changes from `6834cdb` to `bf516b4`. A 51,893-byte patch replaced two renderer source files and the preview metadata. The installer reused 954 files. All 957 members matched the full 6,029,608-byte SDK, and rollback restored the earlier verified manifest.
