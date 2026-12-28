# The Long Road

Carry the last ember from Goldfinch to the Vault of Noon. A complete guided run takes 10 minutes and 20.45 seconds. The road winds through ten districts, from a village to a flooded forest, over a snowy pass and into a buried temple.

## Play

Unpack the native build and launch `play` or `play.exe` from that directory. From the checkout or extracted SDK, run the game with Cargo.

```sh
cd games/long-road
cargo run --locked
```

Use W and S along the road, A and D to reach the lights and Shift to run. Look around with the arrow keys. Follow the prompt for E, 1 (Ember) or 2 (Frost). Board the cart with E. It drives automatically. W swims and climbs when the terrain changes. There are 14 required encounters and 37 optional lights. The journey follows a corridor. Travel between districts and into the temple is continuous.

Press F5 to save, Escape to quit and F9 after relaunching to restore the game. R starts a new journey. The save uses the current directory unless `GW_ROAD_SAVE` points elsewhere. A checkpoint records the world clock, road position, encounter progress, lights, the wetness and snow of each district and the number of cart steps. Restoring during the ride reconstructs the suspension by replaying the cart. A test compares every remaining tick against an uninterrupted journey.

Edit [road.json](../games/long-road/road.json) during play. The game checks every half second. Try `camera` between 3 and 7, `light` between 0.2 and 3, `wind` between 0 and 3 and `fog_distance` between 22 and 95. Invalid data leaves the last valid settings in place. [Tuning](../crates/gamewright/src/tuning.rs) accepts typed JSON up to 64 KiB. Rust code changes still require a rebuild.

## Reuse the systems

| Area | Start here | Behaviour and limits |
|---|---|---|
| Travel | [Travel](../crates/assets/src/travel.rs) and [page construction](../games/long-road/src/pages.rs) | Two workers build 40 m pages. The game retains two behind, the current page and three ahead, and prefetches in the direction of travel. The previous view stays visible until the replacement set is ready. Starting or jumping a long distance can wait for the first complete set. |
| Rendering | [Scatter](../tools/world-viewer/src/landscape/scatter.rs) | A compute pass rejects offscreen foliage, selects one of two meshes and bends plants around the traveller. Two indirect draws consume the lists without a CPU count readback. A CPU path handles adapters without the required features. Ground cover omits picking and shadow casting. Buildings and trees use ordinary batches. |
| Movement | [Motion library](../crates/scene/src/gait/matching.rs) and [actors](../games/long-road/src/cast.rs) | The matcher considers velocity, anticipated motion, foot positions, contacts and continuity. The traveller uses generated samples, support-relative foot locks, two-bone reaches, swim strokes and climbing poses. The fox uses skeletal animation. |
| Weather and effects | [Scene](../games/long-road/src/view.rs), [district state](../games/long-road/src/game.rs) and [debris](../tools/world-viewer/src/vfx/debris.rs) | Sun and sky follow game time. Rain, wet ground and snow continue to evolve in unloaded districts. Spells trigger volumes, sparks, lights, shards and scripted collapses. Progress preserves cleared gates and rubble. Transient particles restart on restore. GPU fragments sweep against up to eight axis-aligned boxes. |
| Physics | [Vehicle](../crates/physics/src/vehicle.rs) and [joint example](../examples/joints.json) | Apply drive before the fixed physics step. The cart uses four suspension rays. Separate tests exercise displacement forces and torque, continuous collision against a thin floor and joint constraints. The swimming avatar follows a procedural stroke. |
| Networking | [Party server](../games/long-road/src/network.rs) and [prediction history](../crates/replica/src/prediction.rs) | Run `./play --serve`, then `GW_ROAD_SERVER=127.0.0.1:38750 ./play` in each client terminal. Clients submit inputs and replay pending controls after corrections. The server filters peers by 18 m of road distance. Up to 16 trusted loopback clients have independent progress. Online accounts, internet transport and shared quest persistence are outside this example. |

The terrain loader reports payload sizes. The 2 MiB residency cap includes room for a second visible set and one speculative page. Two concurrent builds increase the reported bound to 2,419,790 bytes. Allocator overhead, transient assembly buffers, GPU allocations and game-wide assets are separate.

## Verify a build

From the repository root, run the packaging and verification commands below. The native package contains the locked game's executable, settings, instructions, notices, dependency inventory and hashes. The builder compares two ZIPs made from the same inputs, extracts one into a fresh directory and exercises it.

```sh
python3 -B tools/road_package.py --render
```

Use `--window` with the native builder on a desktop to present three frames. On Linux with Xvfb, xauth, xdotool and a working software Vulkan driver, run `tools/road-window.sh /absolute/path/to/play` for the keyboard and restart check. The script creates a private display and a new save directory. On machines with multiple Vulkan drivers select the software ICD with `VK_DRIVER_FILES` for that check.

In the unpacked game directory, run the following. The metrics script is in the engine checkout. Give it the path to the resulting trace.

```sh
./play --check
./play --network-check
./play --quality low --benchmark --fps 60 --frames 37440 --trace road.jsonl
python3 /path/to/gamewright/tools/road_metrics.py road.jsonl
```

To reproduce the 30-second highlights with the game score, run `tools/road-reel.sh /absolute/path/to/play` from the checkout with Bash and FFmpeg including libx264. It writes a 1280 × 800 master and two smaller MP4s to `captures/road/`. Each shot preserves normal game speed. The production run used 720 rendered frames, stereo sound at 48 kHz and twelve cuts.

The network check starts a separate UDP server and 12 clients in two groups. It suppresses, duplicates and reorders outgoing batches and injects a prediction error. The server must acknowledge all 360 inputs per client, correct the divergence and expose exactly five neighbours per client. The metrics check rejects gaps in the tick sequence, missed page transitions, an exceeded residency budget or an incomplete route. It reports timings without imposing a hardware-independent threshold.

## Evidence on 15 December 2026

Runtime and game revisions `1287fb6` and `a02f67d`. The native package run and local SDK use `ac711d4`. The Linux, Windows and arm64 Mac builds completed the 37,227-tick CPU route, local party test and twelve rendered checkpoints. The Linux package also presented on a Radeon. A keyboard run on llvmpipe walked to the keeper, spoke, saved at 12 m, exited, relaunched, resumed and reset.

The Windows runner used the Microsoft Basic Render Driver with Direct3D 12. Its compact lighting path simplifies material shading. Set `GW_COMPACT_LIGHTING=1` to exercise that path elsewhere. The arm64 Mac runner used the Apple Paravirtual device with Metal. Physical Windows and Apple Silicon GPU measurements, desktop input and sound on those machines remain open.

The full low-quality trace used an integrated AMD Radeon Rembrandt, Mesa 26.0.8 and Vulkan at 640 × 400. It sampled 624 seconds of game time with GPU timing and no frame-rate cap. The first frame took 16.88 ms after setup. The remaining 37,439 frames included 51 above 16.67 ms.

| Frames | Median | p95 | p99 | Slowest |
|---|---:|---:|---:|---:|
| After the first | 6.62 ms | 8.88 ms | 11.78 ms | 24.18 ms |
| 46 changes of terrain page | 10.35 ms | 13.65 ms | 14.22 ms | 14.22 ms |

The nine district entries after Goldfinch took 5.36–8.78 ms each. The slowest frame occurred at tick 23,950 in High White between page changes. Peak resident terrain payload was 2,091,596 bytes. Process peak resident memory was 112,760 KiB. These figures include synchronized drawing and exclude PNG encoding, window presentation and input latency.

In three separate low-quality launches, process start to the first headless frame report took 3.78–4.37 seconds on the same machine. This includes renderer and game setup. The next hardware checks should measure launch to first usable input and distinguish that cost from time spent rendering an individual frame.

The source preview contains 1,847 indexed API entries and 298 distinct third-party package versions across its three targets. The build is unsigned. See the [licence](../LICENSE.md) and the [notice sources](../tools/notices/README.md).
