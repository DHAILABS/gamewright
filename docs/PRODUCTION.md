# Running directed world scenes

17 December 2026 · [The Second Moon](TOWER.md) · [Comparison ledger](godot-parity.csv)

An ordinary version 1 scene or a version 2 prefab library can drive Cinema. A production pairs that graph with an indexed geometry atlas, material recipe and tick-based script. Games can also call the renderer from their existing simulation loop. The [production example](../tools/world-viewer/examples/production.rs) loads the file, evaluates cuts and profiles each pass. The [tower example](../tools/world-viewer/examples/tower.rs) adds a skinned performance, moving spell lights and positional sound.

## Run a small example

From the repository root with Rust, a Vulkan adapter and Python 3, run

```sh
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example production
python3 tools/check_production.py
bin=tools/world-viewer/target/debug/examples/production
doc=captures/production-test/production.json
"$bin" "$doc" --check
"$bin" "$doc" --frames 5 --baseline captures/production-test/inspection --output captures/repeat
```

The [fixture](../tools/check_production.py) creates its own geometry, materials and JSON. It renders a near and a distant placement, writes the first and last PNG plus a JSON report, repeats the run and compares the mean absolute error of RGB channels. Use `--max-mae` to set the tolerance. Store the baseline separately from the output. `--check` validates the assets, both material variants, target names, rig mappings and initial world packet without opening a GPU. It does not play every branch.

To test Chrome, install Pillow, NumPy and Playwright in the Python environment and run `python3 tools/check_production.py --web` with Google Chrome available. Chrome uses the exported shader plan, frame bytes and packet. The test compares the canvas to native pixels and retires all placements on the second draw.

## File format

A production lives next to its assets. Paths stay under the package directory. The material recipe directory holds `vertices.bin`, `indices.bin` and the maps referenced by the [surface library](SURFACES.md). An index range is half open and counts indices. Each vertex occupies 68 bytes and uses a four-weight skin. The first palette slot can be the identity for static geometry.

```json
{
  "scene": {
    "version": 1,
    "prefabs": {
      "panel": [{"id": "surface", "component": {"mesh": "set"}}]
    },
    "instances": [{"id": "room", "prefab": "panel"}]
  },
  "materials": "package.json",
  "atlas": {
    "meshes": {
      "set": {"levels": [{"start": 0, "end": 18}], "center": [0, 0, 0], "radius": 5}
    }
  },
  "script": {
    "hz": 60,
    "start": "push",
    "takes": {
      "push": {
        "ticks": 240,
        "camera": [
          [0, {"eye": [0, 0, -2], "target": [0, 0, 0], "fov": 72}],
          [240, {"eye": [0.3, 0, -2], "target": [0, 0, 0], "fov": 72}]
        ]
      }
    }
  }
}
```

Optional fields include `characters`, `rooms`, `community`, `sounds`, `water` and `wakes`. The [tower cook](../games/tower/tower.py) builds the full rig table directly from a Meshwright skeleton. Its output is editable JSON. [Runtime types](../tools/world-viewer/src/cinema/district/production.rs) and [tests](../tools/world-viewer/src/cinema/tests.rs) specify field names and validation.

## Integration guide

| Area | Engine entry point and example | Current limits |
|---|---|---|
| Scene rendering | Compile a `Recipe` with `WORLD_EFFECTS`. Call `Binding::sync` on any `Graph<Components>`, including `World::graph()`. Call `Scene::place_world` before `Scene::encode`. `world_effects` accepts custom Cinema hooks. | One atlas and 96 shared skin matrices per submission. The standard world path supports 16 active emitters. Its atlas recipes provide colour, duration and spread. Other VFX systems retain their own simulation. |
| Geometry and performance | [Visibility](../tools/world-viewer/src/cinema/district/visibility.rs) selects authored ranges from projected size. [Compute](../tools/world-viewer/src/cinema/cull.wgsl) compacts the sun, mirror and camera lists independently. Supply a current opaque depth image to `Pyramid::new`. Feed measured milliseconds into `Resolution::sample` and apply a change with `Scene::rescale`. [Pages](../tools/world-viewer/src/cinema/district/pages.rs) reads a replacement on workers and stages a byte budget per poll. | The depth pyramid runs on the CPU. An omitted depth image keeps frustum culling. Negative radii always draw. Pages replace a whole compatible atlas. Swap graph and atlas only after a successful poll. Caches, staging and visible geometry can coexist. Browser builds consume cooked bundles. |
| Indoor light | [Rooms](../tools/world-viewer/src/cinema/district/rooms.rs) refits moving solid boxes and refreshes diffuse and specular captures on a rolling budget. Put linear `albedo` and `emission` arrays in component data. Use `shadow` on lights and `data.shadow = false` to omit an unneeded blocker. | Eight room centres, up to four indirect bounces, 8×8 directional reflection samples per probe, 16 nearest lights and 32 shadow boxes. Local shadow rays use proxies. Panels use a facing term and equivalent source radius. Thin walls require matching proxies. |
| Character performance | [Humanoid](../crates/scene/src/gait/rig/humanoid.rs) matches named roles across different bind poses. Apply `Warp` before [Walker](../crates/scene/src/gait/rig/humanoid/performance.rs) resolves foot and hand targets. Check residual error and reset locks after teleporting. `Speech` blends timed visemes. `Face::track` returns head and eye rotations, jaw, round, spread, seal and lid weights. | Provide a terrain query, rig mapping and mouth timings. Voice recognition and automatic phoneme extraction are outside this API. |
| Physical props | [Structure::impact](../crates/physics/src/destruction.rs) weakens bonds between fixed Rapier fragments and releases pieces without a load path. `World::chain` joins ordered bodies. [Fabric](../crates/physics/src/fabric.rs) supports rope, cloth, lattice constraints, spatial self-contact, strain failure and plastic rest lengths. [Vehicle::drive_surface](../crates/physics/src/vehicle.rs) takes four grip values and an anti-roll rate. | Supply prefractured parts and matched render meshes. Lattice behaviour is spring based. Traction uses the previous suspension loads. |
| Water | [Water::sample](../crates/scene/src/water.rs) returns the level, normal and flow. [World::float_on](../crates/physics/src/water.rs) applies independent pontoon impulses. `falls` produces ballistic ribbon edges. `Vessel::advance` returns a local free-surface plane and spill volume. Runtime sets immersion and transmits ocean waves and wakes to the GPU. | Up to 16 active wakes and 16 ocean waves. Author the water mesh at the mean height. Channels interpolate bank segments. Containers are rectangular and games render the returned plane. Foam, droplets and spray can use separate emitters. |
| Residents | [Community](../crates/scene/src/agents/community.rs) maintains schedules, temporary alerts, station capacity and utility selection on the existing behaviour tree. `Runtime::advance_with` lets a game supply its own one-second step with perception, hearing and route queries. Offscreen residents can rebind by instance name. | Default advancement uses direct paths and no external stimuli. Share alert expiry times to avoid endlessly renewing rumours. |
| Sound | [propagate](../crates/audio/src/acoustics.rs) evaluates doors and three-band material losses. Pass its path to `Mixer::route` on a point or looping voice. The first route sets arrival delay. Subsequent updates preserve phase. | One dominant route, three-band voice filtering and a shared listener reverb. Recompute paths as doors move. Dry assets are signed 16-bit little-endian stereo at 48 kHz. |
| Cutscenes | [Timeline](../crates/scene/src/direction.rs) samples Hermite camera rails and returns tick offsets for animation, effect, line and sound cues. Use `next` or a map of `choices`. `dialogue` composes a reverse angle with a camera sweep. `Runtime::play_cue` resolves voices and placement. | Animation clips and line text are dispatched to game code. A waiting choice retains unconsumed story time. The game owns input and subtitle presentation. |
| Authoring and saves | [Production::load](../tools/world-viewer/src/cinema/district/production.rs) resolves JSON, compiles material variants, validates role hierarchy and cross-references, and builds the graph. Save `Runtime::checkpoint()` with Serde. Restore against the same asset set and call `advance(0, None, size)` to sample the restored camera. | Saves include the graph, residents, clock, cursor and wakes. Probe captures, temporal history, transient emitter ages and live voices restart. Pair with physics checkpoints when needed. |

## Measured checks

Linux, Radeon 680M, 17 December 2026. The Vesper Optics check binds the 602,372-triangle workshop atlas as one always-visible placement, two scene lights and a moving camera. This measures material and geometry cost with a simple scene graph. It does not isolate the savings from instance culling. The [two-placement test](../tools/check_production.py) checks placement removal separately.

```sh
python3 tools/check_production.py --workshop captures/lowline2
for quality in full economy
do
  "$bin" captures/lowline2/production.json --frames 123 --quality "$quality" --output "captures/lowline2/inspection-$quality"
done
```

| 1280×720 output | GPU pass median | GPU pass p95 | Frames over 16.67 ms | Blocking median |
|---|---:|---:|---:|---:|
| Full | 27.55 ms | 30.18 ms | 120 / 120 | 31.01 ms |
| Economy | 9.20 ms | 10.61 ms | 0 / 120 | 11.31 ms |

The first three samples warm pipelines. Pass timestamps cover the seven measured graphics stages. They exclude the compaction dispatch and CPU work. The blocking time includes simulation, submission, GPU completion and timestamp readback. PNG encoding and presentation are outside the interval. GPU load varied between runs. A separate 60-frame Economy run had a 20.84 ms median. Use live feedback on the target device.

The two-placement image matched a second native run exactly at both checkpoints. Chrome WebGPU differed from the native first frame by 0.000028 RGB levels on average on a 0–255 scale. The browser check also issued an empty packet to verify retirement. Linux native tests covered both Lowline examples, Shattered Kingdom, motion, room capture, geometry staging, save restoration, water, sound and branching. The [tower performance](TOWER.md) exercises a different mix of those systems.
