# The Shattered Kingdom

First built with Gamewright 0.1.0-alpha.3 · 15 December 2026

Fire spreads down two rows of market stalls. Learn the rain charm at the fountain and decide where to cast first. A saved stall can stop the fire reaching the next one. The route stays playable even after the market burns. Beyond the walls, ride Juniper, ring four bells, rescue two caravans, descend into the vault and restore the wards.

[Watch the 30-second reel](media/shattered-kingdom.mp4) · 897 KB with audio. Twelve excerpts show the market, mounted travel, spell effects, rescue route and ending.

For the later source changes, see the [desktop results](DESKTOP.md). The measurements and package hashes here refer to the original build.

## Play or inspect the route

In a writable directory, launch `play` or `play.exe` from the matching native ZIP. From the repository or extracted SDK run

```sh
cargo run --locked --manifest-path games/kingdom/Cargo.toml --bin shattered-kingdom
```

Walk north with W and press E at the keeper. Use 1 for rain and 2 for bells. I opens the satchel, L switches language, F2 names the keeper and F5 and F9 save and load. The [controls and party setup](../games/kingdom/SHATTERED.md) include gamepad and touch mappings. Solo progress lives in `valley-save.json` in the working directory. [The Living Kingdom](KINGDOM.md) keeps its own slot and remains the default binary of the shared Rust package.

Run these from the checkout to build both games in the same directory and exercise the new one without a window.

```sh
export CARGO_TARGET_DIR="$PWD/tools/world-viewer/target"
cargo build --locked --manifest-path games/kingdom/Cargo.toml --bins
game="$CARGO_TARGET_DIR/debug/shattered-kingdom"
"$game" --check
"$game" --debug charter 1
"$game" --inspect buy '{"coins":9}' 2
"$game" --network-check
```

The [guided player](../games/kingdom/src/game.rs) steers toward 53 objectives using the normal movement and interaction rules. It completes at tick 53,991 at 30 Hz, after 5,735 metres and 1,799.7 simulated seconds. The reference run saves one of eight stalls, trades four times and ends with 33 crowns. A player can change that outcome. The graphics test continues through tick 54,000.

## Edit a quest while playing

Copy `guild.json` and `siege.json` together. Keep the copies with any saves made under those rules.

```sh
rules=$(mktemp -d)
cp games/kingdom/guild.json games/kingdom/siege.json "$rules/"
echo "$rules"
GW_KINGDOM_RULES="$rules" "$game" --quality low
```

Before meeting Vera, change the first `set` in the copied `guild.json` from `["coins",9]` to `["coins",13]`. Wait for the update notice, then talk to her. Changing the grant back after receiving it would make the current inventory inconsistent, so the game keeps the last working rules. A syntax error or a dependency version mismatch also leaves play intact. Errors go to stderr.

The [file watcher](../crates/gamewright/src/script/sources.rs) compiles both files on a worker. The [game](../games/kingdom/src/app.rs) checks the linked events against the route and current inventory before accepting a revision. Reload applies to interactive solo play. Party sessions and scripted replays use the embedded rules. Pass the same directory to `--inspect` to debug a copy on disk. With the built-in purchase above, execution pauses before instruction 2 with six coins, just before adding oil. The trace lists the state changes at each instruction.

## What game code can reuse

| Need | Starting point and scope |
|---|---|
| Evacuate a neighbourhood | [Fire propagation](../crates/scene/src/hazard.rs) and [herd motion](../crates/scene/src/herd.rs) drive a settlement with 32 residents and 28 grazers. The game saves its damage and town state. |
| Load data during a party | [Pending uploads](../tools/world-viewer/src/upload/pending.rs) reserve CPU and GPU bytes, prepare data on a worker and issue bounded writes on the render thread. Keep the returned resident object alive with the buffer. The [client](../games/kingdom/src/app.rs) pumps the connection while graphics start up. |
| Reuse character motion | [Humanoid](../crates/scene/src/gait/rig/humanoid.rs) maps 15 roles across differing bind axes, proportions and helper bones. Test the transferred pose and contact targets on the destination skeleton. |
| Animate faces and properties | [GLB shapes](../crates/assets/src/morph.rs) sample weights for rigid geometry. Bind [scalar tracks](../crates/assets/src/animation/tracks.rs) to the host's named properties. |
| Hang a banner | [Fabric](../crates/physics/src/fabric.rs) supports rope and cloth, pins, cuts, floor and sphere contacts. The game renders a moving banner. |
| Tune a vehicle | [Wheel steering](../crates/physics/src/vehicle.rs) turns the inside wheel farther and exposes separate front drive and brake bias. The simulator has tests independent of the mounted travel in this game. |
| Build a 2D interface | [Camera and picking](../tools/world-viewer/src/sprites/camera.rs), [lit cells](../crates/tiles/src/lamps.rs) and [2D bodies](../crates/physics/src/planar.rs) support parallax and the satchel. The [catalogue](../games/kingdom/ui/kingdom.csv) covers English and Norwegian objectives and dialogue. The [name field](../tools/world-viewer/src/widgets/field.rs) uses left-to-right editing and a game-local clipboard. |
| Play a compressed cue | Decode short WAV, MP3, FLAC or Vorbis clips with [gw-media](../crates/media/src/lib.rs) before mixing. Set a frame limit. Long streams still use the existing media path. [Microphone capture](../crates/audio/src/input.rs) requires explicit opt-in. Tests cover sample handling, bounded queues and disconnects. No physical microphone was recorded. |

## Private party boundaries

The [party server](../games/kingdom/src/network.rs) checks movement and quest commands, tracks serials and session generations, limits traffic per player and reports up to 16 nearby players within 32 metres. Pair two nearby casts of 2 within five seconds and twelve metres for ten seconds of shared speed. The server holds progress per player and permits reconnection for two minutes. Town damage and quests are individual. Shutting down the server ends the session.

The [private channel](../crates/replica/src/private.rs) uses a shared key and direction-specific authenticated encryption. Limit it to trusted groups. Any key holder can impersonate a participant. There is no public identity service. The [loopback test](../games/kingdom/src/network.rs) starts a separate server with 100 simulated clients including 25 late arrivals. It exercises prediction, correction, reordering, duplicates, loss, reconnect and a two-player cast. This measures protocol behaviour on a single host. Internet latency and 100 graphical clients have separate costs.

## Frame time and terrain

The reference system uses AMD Radeon Graphics (RADV Rembrandt), Mesa 26.0.8 and Vulkan on Linux x86-64. Low renders at 1280 × 720 with `GW_KINGDOM_HD=1`. Each benchmark covers 108,001 frames at 60 rendered frames per simulated second. The table measures wall time after startup, including the wait for rendering. It excludes display pacing and input latency.

| Run | Median | p95 | p99 | Slowest | Over 16.67 ms | Over 50 ms |
|---|---:|---:|---:|---:|---:|---:|
| Initial route | 9.02 ms | 16.00 ms | 27.19 ms | 69.44 ms | 4,902 | 3 |
| After renderer changes, before camera fix | 8.90 ms | 11.72 ms | 13.22 ms | 43.66 ms | 217 | 0 |
| Packaged Linux build with other checks | 8.99 ms | 12.21 ms | 17.64 ms | 59.79 ms | 1,378 | 1 |
| Packaged Linux repeat | 8.80 ms | 12.08 ms | 16.75 ms | 48.12 ms | 1,108 | 0 |
| Terrain publications in repeat | 9.94 ms | 12.62 ms | 18.04 ms | 24.67 ms | 3 | 0 |

After the cold frame, the target is p95 at or below 1/60 s and zero frames above 50 ms. The initial run exceeded 50 ms three times. The renderer now prepares the water pipelines up front, limits reflection work, selects nearby lights and reuses terrain grids. The third run overlapped other validation, including decoding video. Frame 2,192 took 59.79 ms. Workloads differed across the runs, so the numbers cannot isolate the effect of a single change.

The final repeat met both timing targets. Its cold first frame took 53.57 ms. The benchmark ran alongside the paced endurance process, with our other build and video jobs paused. It recorded 175 terrain publications after startup, 98,436 KiB peak reported resident memory, up to 69,772 visible triangles and 570 instances. Tracked terrain allocations peaked at 4,049,776 CPU bytes and 3,036,900 GPU bytes against allowances of 6 MiB and 5 MiB. These counters cover the reserved terrain payload only.

## Endurance and recovery

Each run covers four half-hour journeys at 30 simulation ticks per second and five renders per second at 640 × 400 on Low. It checks 216,000 simulation ticks, 36,000 frames, 24 disk saves and restores, and equality of ending state after each restart. The test compares the settlement and the player's inventory on every restore. Both tests completed four routes with 173 terrain changes per route.

| Binary | Test | Wall time | Peak sampled RSS | Resident KiB at each route end |
|---|---|---:|---:|---|
| Early siege build | Paced | 7,200.02 s | 90,152 KiB | 75744, 66112, 66248, 64296 |
| Packaged Linux game | Accelerated | 311.65 s | 108,800 KiB | 99332, 101028, 97416, 97748 |

The paced soak started before the camera, party and rendering changes. The accelerated run used the exact executable in the final ZIP. Its simulation time spans two hours. Only the earlier binary has two hours of continuous wall-clock evidence. The resident figures are minute samples. Concurrent compilation and rendering make these runs useful for stability checks only.

## Repeat the checks

Run from the source checkout using the two binaries built above. Use a writable directory and unset `GW_KINGDOM_SERVER`, `GW_KINGDOM_RULES`, `GW_KINGDOM_HD` and `GW_KINGDOM_RATE` in the parent environment. Build dependencies must be available before offline checks.

```sh
python3 -B tools/check-engine.py --only shattered
GW_KINGDOM_HD=1 "$game" --quality low --benchmark --fps 60 --frames 108001 --trace journey.jsonl
python3 -B tools/shattered_metrics.py --route journey.jsonl --gate
"$game" --endurance > fast.jsonl
"$game" --soak > paced.jsonl
python3 -B tools/shattered_metrics.py --accelerated fast.jsonl --soak paced.jsonl
```

For a live window use a desktop or Xvfb. The keyboard exercise requires Xvfb and xdotool. It creates a temporary home for its saves and edits.

```sh
python3 -B tools/kingdom_join.py --shattered "$game"
bash tools/kingdom-window.sh "$game" --shattered
bash tools/kingdom-reel.sh --shattered "$game"
```

The [reel script](../tools/kingdom-reel.sh) uses FFmpeg to assemble twelve 2.5-second cuts from the guided run. Each cut renders at High quality, with game audio from the corresponding ticks. Look in `captures/shattered` for three MP4 sizes. The [SDK walkthrough](../tools/sdk/README.md) covers packaging a starter.

## Builds and recovery

The [machine-readable results](shattered-results.json) identify archives by SHA-256. The SDK and native packages use revision `bedbea3`. A hosted run produced the Windows x64 and Apple Silicon ZIPs. Linux x64 used the local machine. The Linux executable in the ZIP has the same SHA-256 as the benchmark binary.

| Packaged game | Graphics device | Distinct images | Final quest tick | Party clients | Update and rollback |
|---|---|---:|---:|---:|---|
| Linux x64 | Vulkan, AMD Rembrandt | 31 | 53,991 | 100 | Passed |
| Windows x64 | DX12, Microsoft Basic Render Driver | 31 | 53,991 | 100 | Passed |
| macOS arm64 | Metal, Apple Paravirtual device | 31 | 53,991 | 100 | Passed |

The sampled images span the full journey at one-minute intervals. Windows software rendering uses [simplified lighting and terrain](../tools/world-viewer/src/landscape.wgsl) and lacks the shadows visible in the other two runs. The CI runs establish compatibility on those devices. Only use timings for the recorded device and workload.

Every native package completed the simulated party exercise through command 210. The Linux run injected 2,262 drops, 1,361 duplicates and 1,208 reordered messages. It recorded 102 corrections, two linked players and a successful reconnect. Each native install also accepted a changed-file update and rolled back. The native installer test changes the instructions, replays the game and verifies that a separate save fixture survives the rollback.

A second update test reconstructed the Windows and Apple Silicon packages from the earlier `b335f81` archives using file deltas. Each rebuilt file matched the new package by SHA-256. Linux rejected attempts to activate either foreign build. The Mac delta was 14,266,825 bytes and the Windows delta 9,986,397 bytes. Replacing a compiled executable requires transferring the entire changed file.

The 6,171,231-byte source SDK contains 1,000 hashed files and an index of 2,021 API entries. The update from the Alpha 2 SDK reused 911 files, carried 89 files in a 538,983-byte ZIP, matched the full installation byte for byte and rolled back to a verified Alpha 2. The [installer](../tools/preview_install.py) expects a trusted SHA-256. Keep distinct products in separate roots.

A clean extraction with `GW_ENGINE_ROOT` unset passed the workspace tests and ran all three example journeys. The SDK test of that release generated two projects, changed the 2D palette and the 3D fox's transition duration, checked that the source hashes changed, then built, installed and replayed the edited games. All five 2D and eight 3D checkpoints rendered. The test used cached Rust dependencies.

The Linux workspace test with all features enabled passed 259 tests with three ignored. The renderer lighting suite passed 24 with two ignored. The separate VFX crowd exercise passed. In an isolated X11 desktop on software Vulkan the siege client exchanged 292 requests and replies while opening a window and presenting three frames. The [keyboard test](../tools/kingdom-window.sh) walked, opened the satchel, changed language, typed and corrected the keeper name, saved, quit, reloaded and reset. It also changed the starting grant to thirteen coins during play, damaged the dependent module and verified the player still received thirteen. The game rejected a later change that would invalidate the inventory.

Reviewing the reel uncovered a sight line through a tower on the approach to Lark Hollow. The game now aligns refuge gates with the road and shortens the camera arm around towers and piers. [Camera](../games/kingdom/src/view.rs) and [refuge layout](../games/kingdom/src/siege.rs) tests cover this case. The reel check excludes the HUD and measures luminance variation in every frame. It rejected frame 447 in the original cut. The corrected master passed all 720 frames.

The builds are unsigned.
