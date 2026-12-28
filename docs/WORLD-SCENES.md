# World scenes

The [waygates scene](../examples/world/portal.world.json) uses two instances of
one prefab. Its stone arch has two solid supports and an arrival marker. The
magic subtree owns the animated iris, light, spatial hum, travel trigger,
[rift effect](../examples/world/rift.vfx.json) and floor seal. Disabling magic
leaves the arch and its collision in place.

The [animation guide](ANIMATION.md) shows how to open a gate on a signal and
enable its crossing at the end of the opening animation.

## Play a scene with physics and rewind

`gw new --gameplay vault` generates [Resonance](../crates/gw/templates/stage/resonance.rs). Its [world](../crates/gw/templates/stage/vault.json) gives the moving plate and the falling star physical shapes. Their first contact signals the [seal animation](../crates/gw/templates/stage/seal.json). A marker in that animation emits the second sound and a particle burst.

Use [Rules and Runtime](../tools/world-viewer/src/world/gameplay.rs) with the optional `gameplay` feature to run your scene at 60 Hz. `gw check` exercises the catch and miss routes. The [desktop guide](../crates/gw/templates/stage/API.md) documents the game loop, timeline and MCP tools. The [qualification script](../tools/qualify_gameplay.py) restores six ticks around the collision and compares solver state, markers, animation and observations after replay.

## Choose the runtime

- [gw_scene::world::World<T>](../crates/scene/src/world.rs) owns the live
  hierarchy for any cloneable game component. It runs without a GPU, audio
  device or window. It takes the same version-one `graph::Scene<T>` as the
  static resolver. Existing callers can continue to use `Scene::resolve`.
- [world_viewer::world::World](../tools/world-viewer/src/world.rs) binds that
  hierarchy to Landscape and the audio mixer. Its `Components` supports
  multiple systems on one node and arbitrary JSON in `data`. The
  [integration test](../tools/world-viewer/tests/world_scenes.rs) includes all
  assets, rendering, traversal and cleanup for the example.

## Create and modify instances

Register named batches, clips and custom effects in `Assets`. The built-in
[VFX presets](VFX.md) are available by name. A registered effect takes
precedence. Load at a scene boundary. The renderer needs the same landscape
and mixer for as long as the scene is bound.

```rust
use world_viewer::world::{Assets, World, Transform};
use glam::Vec3;

fn load(json: &str, assets: Assets) -> anyhow::Result<World> {
    let mut world = World::parse(json, assets)?;
    let gate = world.spawn_at("east", "waygate", Transform {
        position: Vec3::new(8., 0., 2.),
        yaw_deg: 90.,
        ..Default::default()
    })?;
    world.set_enabled(gate, "magic", false)?;
    Ok(world)
}
```

Use `spawn(Instance { .. })` for per-instance overrides. Each key is a
path relative to the instance. An override replaces the entire `local`
transform or `component` bundle it specifies. Omitted fields retain the
prefab values. The example overrides the second iris and travel destination.

The empty path names the instance root. Use `world.set_local(gate, "", t)`
to move the entire assembly, or `world.graph().find("east/arch/arrival")`
to read a world transform. Transforms are in metres with Y up, positive yaw
in degrees from +X toward +Z, and positive uniform scale. This keeps upright
collision boxes exact. Children inherit transforms and activation. Disabling
a parent preserves local child settings. Failed spawns and transform changes
leave live objects unchanged. Handles are local to one world and expire on
despawn. Persist names for cross-session references.

## Components

| Field | Runtime behaviour |
| --- | --- |
| `mesh` | Named model batch. Instances share geometry and retain independent placement. |
| `animation` | Cycles an ordered array of prebuilt material or pose variants at `fps`. Mutually exclusive with `mesh`. |
| `light` | Linear RGB `color`, scaled `range` and optional `shadow`. Game-owned lights remain independent. |
| `rect_light` | Rectangular area light centred on the node. Its local `normal` faces the lit side and `up` sets the height axis. Optional `two_sided` and `shadow` default to false. |
| `effect` | Named recipe with local target offset, seed and optional repeat on completion. Moving a node retargets the cast. Particle motion and size follow the recipe. |
| `audio` | Mono spatial presentation of a looping clip on Ambience. Set gain and near/far distances. Changing scale adjusts attenuation while the loop continues. |
| `solid` | Centred full XYZ size. Pass the resulting `obstacles(bottom, top)` footprints to the movement solver. |
| `trigger` | Centred oriented box with full XYZ size, event name and optional absolute destination path. |
| `data` | Game-specific JSON such as an access requirement. Game code interprets it. |

A four-metre ceiling strip can be a single prefab node.

```json
{
  "id": "strip",
  "local": {"position": [0, 3, 0]},
  "component": {
    "rect_light": {
      "normal": [0, -1, 0], "up": [0, 0, 1], "size": [4, 1],
      "range": 8, "color": [5, 4, 3], "shadow": true
    }
  }
}
```

Use nonparallel axes, positive full width and height in metres and a
positive range. Node scale affects all three distances. Linear RGB radiance
stays fixed, so larger panels give more light. Use a mesh with an emissive
material if the fixture itself should be visible. Each panel shares the
[local light and shadow budgets](ENGINE-CHECKS.md#local-lights-and-post-processing).

The [lighting library](../examples/world/lighting.world.json) contains
`studio`, `moonlit_window`, `hearth` and `portal`. Copy the prefab you need
into your world's `prefabs` object and call
`world.spawn_at("east_window", "moonlit_window", transform)?`.
Each rig is centred around the subject's floor position. The library starts
with no instances so you can [preview one at a time](SHOWCASES.md#rectangular-area-lights).

## Frame order

1. Apply spawns, movement and activation changes during simulation.
2. Keep an `Observer::default()` per actor. Call `world.observe` each tick
   with the centre and radius of its sphere. It samples current overlap.
   Substep fast motion through narrow gates. Departures precede arrivals.
   Removing or disabling a trigger produces an exit on the next observation.
3. Check game rules on entry. Resolve the destination at use time so a
   missing or disabled target safely yields `None`. Place arrival markers
   clear of the other gate's trigger.

```rust
use world_viewer::world::Change;

world.observe(&mut observer, position, 0.25, |change| {
    if let Change::Enter(contact) = change
        && contact.event == "travel"
        && let Some(target) = world.destination(&contact)
    {
        position = target.position;
    }
});
```

4. Update the listener, advance the shared VFX clock once and call
   `world.sync(&renderer, &mut landscape, &mut mixer, dt)` with a
   `Duration`. Pass `world.models()` to `Camera::Walk`. The sync step
   updates batches and lights and reconciles live voices and effects.
   `FrameStats` reports active and pending resources. Exhausted pools retry
   on later frames. One world owns the landscape's scene light list.
5. Call `world.despawn(handle)` to remove an instance. The next sync releases
   its resources. Call `world.clear(&renderer, &mut landscape, &mut mixer)`
   before dropping a bound world. This releases resources immediately and
   preserves separately owned lights, voices and effects.

## Reproduce the walkthrough

From the repository root, with a Vulkan-capable renderer and FFmpeg on PATH,
run

```sh
mkdir -p captures/world
cd tools/world-viewer
GW_WORLD_PREVIEWS=../../captures/world GW_WORLD_MOVIE=../../captures/world \
  cargo test --offline --locked --test world_scenes
```

The test writes `waygates.png` and a seven-second `waygates.mp4` with the
mixer output. Omit `GW_WORLD_MOVIE` to run the regression checks without an
encoder. The engine checks archive the still. The tests compare the empty
frame before and after teardown, check audio slot recovery and verify
trigger identity when an instance name is reused.

## Nested prefabs and variants

[Lanterns](../examples/world/lanterns.world.json) demonstrates the version-two
library accepted by `World::parse`. For generic components deserialize
`gw_scene::composition::Library<T>` and call `compile` before `World::new`.
Version one continues to load unchanged.

Each definition may extend one base. The compiler copies its nodes, appends
the local nodes, then resolves mounts in order. Each mount places an instance
under an existing parent path, or at the root when omitted. The instance ID
becomes a path segment. Its local transform applies to the entire branch.
Mount overrides target paths in the mounted prefab. Variant overrides target
the full result. Outer instance overrides win. Each override replaces a whole
component or transform. Editing a compiled copy never mutates the base.
The compiled library allows 100,000 nodes total, 64 node levels and 64
dependency levels. Cycles, missing targets and duplicate siblings reject
the library before any live changes. A mount shares its host instance ID.

## Lifetime boundaries

```rust
let west = world.graph().handle("west").unwrap();
let copy = world.duplicate(west, "guest")?;
world.set_owner(copy, Some(west))?;
world.queue_free(west);
// Gameplay and observers can still access both instances until this point.
let removed = world.flush_free();
assert_eq!(removed.len(), 2);
```

Duplicate copies one instance including its current local poses, component
overrides and enabled flags. It creates a fresh persistent ID. Bind scripts
and animation players separately. Ownership is independent of transform and
activation. Reassign an owned instance before flushing to preserve it.
Immediate despawn also cascades. Flush returns persistent IDs in child-first
order, once per removed instance. Synchronize renderer and mixer afterwards.
A snapshot preserves owner links and queued removals. Older saves default
to independent instances with no pending removal. Call `cancel_free` on the
generic graph to withdraw a direct request.

Run `cargo run --release -p gw-scene --example lifetime` to exercise a chain
of 10,000 instances, including a rejected cycle and a checkpoint before flush.
