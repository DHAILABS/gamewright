# World rendering and character motion

Gamewright uses the Cinema renderer from Lowline and The Second Moon in projects created with `gw new --world`. The Signal House has simple geometry so that edits, comparisons and replay failures are easy to isolate.

## Run a project

Build the CLI from the repository root and put the resulting binary on your PATH. With the default Cargo target directory on Linux the commands are

```sh
cargo build --locked -p gw
export PATH="$PWD/target/debug:$PATH"
gw new --world crossing
cd crossing
gw check
gw run
gw profile
gw record
gw export
```

Use WASD, hold Shift to walk, and press E near the keeper to hear the guide. Pick up the crate to the south and turn through 180 degrees before putting it down. Saving with F5 and loading with F9 during the turn exercises the animated state. Q and Z orbit the camera. See the [project guide](../crates/gw/templates/world/README.md) for editing and packaging.

For projects created with Alpha 2, enable the `cinema` feature on the `gw-play` dependency, run `gw bind` with Alpha 3, and add the `cinema` field from [world.json](../crates/gw/templates/world/world.json). Copy the render settings, material recipe, actor files, motion library, motion notice and voice from a fresh project. Bind the character and surface names to your own world IDs. Declare the files in `gamewright.json` and allow room in the scene page budget for imported normals, vertex colours and UVs. `gw inspect` checks declared dependencies and the largest active set of pages. Projects without the field retain the CPU renderer. The agent's deterministic picking camera also stays on the CPU.

## Authoring and rendering

* [render.json](../crates/gw/templates/world/render.json) controls the camera, output, quality, exposure, sky and sun colours, bloom, fog, point lights and bindings. Set `surfaces.ground` to `stone` or change the foreground colour of `graphs.soil.nodes.tone` in [surfaces.json](../crates/gw/templates/world/surfaces.json). A worker watches the files and prewarms shaders. A candidate must still match the on-disk hashes and pass scene validation at publication. Invalid material or character edits leave the last working scene active.
* The project uses the existing Cinema MaterialX graph compiler and instanced world renderer. Rigid GLBs retain authored normals, UVs and vertex colour. Assign a project material by prop ID. Embedded glTF shader networks require explicit material authoring. List external graph and texture files under `assets` as well as in project sources.
* The permanent mesh prefix holds shared actor LODs and world objects. Page changes update the scenery portion of the vertex and index buffers. The world graph drives visibility, placements, local lights, room probes and weather. A per-light bit mask limits local shadow rays to nearby blockers. The current packet has room for 16 lights and 32 shadow proxy boxes. Pickups and beacons also use light slots.
* The desktop presents directly to the surface. Captures use the same render code with explicit pixel readback. The seven profiled passes are shadow, mirror, opaque, weather, temporal, glare and grade. Current and previous joint palettes and face deltas follow each actor independently. Page changes, rebasing, camera cuts and time discontinuities reset temporal history.
* Live scaling uses a pool of three asynchronous GPU timestamp readbacks when supported. Four over-budget readings lower the linear scale by 0.10. Recovery takes 45 under-budget readings per 0.05 increase. The world clamps scale between 0.40 and the authored maximum. Removing `target_ms` fixes the scale. The HUD and output dimensions stay fixed. Profiles and recordings always use the authored scale for repeatability.

The rendering decisions draw on [Godot's visibility and instancing guidance](https://docs.godotengine.org/en/stable/tutorials/performance/optimizing_3d_performance.html), [Unity's render graph optimization guidance](https://docs.unity3d.com/6000.0/Documentation/Manual/urp/render-graph-optimize.html) and [wgpu queue submission](https://docs.rs/wgpu/latest/wgpu/struct.Queue.html). These informed the separation between resident geometry, streamed geometry and asynchronous timing.

## Character pipeline

Motion runs at 60 Hz, independent of draw rate. The bundled library contains rest and two forward cycles, 76 walking samples and 48 running samples. The sampled pose search follows the feature design in [Learned Motion Matching, section 3](https://theorangeduck.com/media/uploads/other_stuff/Learned_Motion_Matching.pdf) and draws on [Unreal's pose search update controls](https://dev.epicgames.com/documentation/unreal-engine/API/Plugins/PoseSearch/PoseSearch/UPoseSearchLibrary/UpdateMotionMatchingState?application_version=5.5). It uses direct search over the samples with no neural inference.

1. Build variance weights and cache actor-local foot velocities and displacements at 0.2, 0.4 and 0.6 seconds. Query with desired travel, the outgoing foot positions and velocities and contact state. Continue the current take between searches. Sudden speed changes force a search ahead of the normal 10 Hz schedule.
2. Advance the take at a fractional rate, warp forward strides onto actual travel and damp position and velocity errors across transitions. Retarget the pelvis, spine, feet and hands onto the receiving skeleton. Use support-relative contact anchors and sample the slope under the sole. Short corrective steps cover slow patrols and pivots. Teleports invalidate anchors. The core solver accepts moving supports. The starter map uses a flat floor.
3. Solve reach using the limb lengths, a bend direction and target constraints, as in [two-bone IK](https://docs.unity3d.com/Packages/com.unity.animation.rigging@1.2/manual/constraints/TwoBoneIKConstraint.html). Fit a carried box to the intersection of both arm reaches, then constrain the fingers to its sides. Preserve heading and start the drop at the hands. The model covers boxes aligned with the carrier. Irregular grips, dedicated turning captures and a general skeleton importer remain outside this implementation.
4. Each rig owns its gaze, blink, expression, speech and impact response. A signed mono 16 kHz PCM file drives playback, recording and the mouth curves. The keeper's line was synthesized locally with eSpeak NG. The design takes inspiration from [Epic's audio-driven animation workflow](https://dev.epicgames.com/documentation/en-us/metahuman/audio-driven-animation). This is a signal-based jaw and lip approximation. It does not recover a complete facial performance from speech.
5. Garment panels use [XPBD](https://mmacklin.com/xpbd.pdf) with separate structural, shear and bend compliance, body capsules, wind and particle separation. Hair and accessories use secondary motion. Particle separation can miss crossings between triangles. It does not provide continuous cloth collision.

### Rebuilding the inputs

The two actors are Liv and Hakon from the existing Meshwright tavern atlas. The baker extracts only referenced vertices, three index ranges, rig metadata and face deltas. Actor data is zlib-compressed and validated at load. The adapter understands the 56-joint Meshwright layout and the 86-slot variant with secondary motion. The shipped rigs have 15 stored expression channels each. The runtime mixes a subset for expression, blink and speech.

For the following optional rebuild, install NumPy and SciPy. Use the cooked tavern directory containing `rigs.json`, `production.json`, vertex and index buffers and the actor face files. Place `data/characters/humanoid3d.txt`, `data/motions/humanoid3d_walk.txt`, `data/motions/humanoid3d_run.txt` and `LICENSE` from [this DeepMimic revision](https://github.com/xbpeng/DeepMimic/tree/1f915c52fcd4b95b5f5f15b759ae91bd81e9a801) together in a local directory named `takes`. Keep the [motion notice](../crates/gw/templates/world/motion-license.txt) in exports.

```sh
world=crates/gw/templates/world
python3 tools/bake_actor.py captures/tavern liv "$world/traveller.actor"
python3 tools/bake_actor.py captures/tavern hakon "$world/keeper.actor"
python3 tools/bake_stride.py takes "$world"
```

## Evidence from 17 December 2026

The test machine ran Linux on AMD Radeon integrated graphics with RADV Rembrandt and Vulkan. The table uses the optimized development profile at 1280×720 output, 12 warmup frames, 755 simulation ticks and 377 timed draws per mode. Each draw samples every second tick of the same route. The blocking column includes that tick's simulation and streaming, CPU submission and a wait for the GPU. It excludes the intervening simulation tick, HUD, window presentation, readback and encoding. These numbers cannot establish sustained desktop frame rate.

| Fixed settings | GPU median | GPU p95 | GPU p99 | CPU submit p95 | Blocking p95 | Blocking over 16.67 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Economy at 78% | 9.82 ms | 11.71 ms | 12.22 ms | 2.33 ms | 14.76 ms | 0 / 377 |
| Full at 100% | 23.35 ms | 30.62 ms | 31.93 ms | 2.44 ms | 33.95 ms | 377 / 377 |

The table shows the final isolated run. A previous isolated run recorded GPU p95 values of 11.78 ms and 30.32 ms and four Economy draws over 16.67 ms. Another run overlapping compilation and desktop export reached 28.10 ms GPU p95 in Economy and 43.31 ms in Full. Full exceeded the 60 Hz budget in every sample. A separate pressure test lowered the live scale from 78% to 58% without changing output dimensions.

* Rebuilding both actor archives, the stride data and the licence notice produced byte-identical files. The fresh project and extracted player reached all nine checkpoints. The streaming test observed three evictions, five loads and four geometry uploads including startup. A 379-frame H.264 recording contained the AAC guide track.
* A rejected material edit left the image byte-identical. Changing the soil tint affected 359,104 pixels by more than five green-channel values. Restoring the recipe reused a cached pipeline. Changing only the jaw affected 481 pixels under the close camera.
* Two bodies at 1.51 m and 1.83 m each ran 1,800 ticks on a translating, rotating support with a 7% slope. The test observed 136 planted intervals. Maximum measured sole drift in support space rounded to 0.00001 m. Each run made 306 searches and 12 clip changes. This measures anchored intervals only. A separate test covered creeping at 0.083 m/s followed by turning in place. Each foot took eight short steps.
* The two-hand test checks wrist errors below 15 mm after pickup, all ten finger tip joints 4–9 mm from the box side planes, release displacement below 50 mm on the first tick and identical pose matrices and box positions for 48 ticks after a save reload. These are joint checks. Mesh surfaces can still intersect.

Run the tests from the repository root. The last three commands require graphics hardware and the final command also needs a desktop session. The hardware timing test requires timestamp-query support. Keep the benchmarking run separate from builds and exports.

```sh
cargo test --locked --workspace
cargo test --locked --manifest-path tools/world-viewer/Cargo.toml --lib cinema:: -- --include-ignored --test-threads=1
cargo test --locked -p gw-play --features cinema --lib -- --include-ignored --nocapture --test-threads=1
python3 tools/qualify_world.py target/debug/gw
```
