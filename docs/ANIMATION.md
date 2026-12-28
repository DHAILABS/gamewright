# Runtime animation

The [waygate timeline](../examples/world/waygate.animation.json) starts sealed.
An unlock signal grows the iris, reveals it at 0.25 seconds and opens the
crossing at 1.5 seconds. The gate then pulses every two seconds. Each instance
has its own clock, so a second gate can stay sealed.

## Drive a world instance

Parse once and bind each spawned [world scene](WORLD-SCENES.md) instance.
Binding validates every target, stores the local rest transforms and applies
the initial pose. Give one player ownership of each animated path.

```rust
use std::time::Duration;
use world_viewer::world::timeline::Timeline;

let timeline = Timeline::parse(&json)?;
let mut player = timeline.bind(&mut world, gate)?;
world.set_enabled(gate, "magic/iris", false)?;
world.set_enabled(gate, "magic/crossing", false)?;

// Once, when the player unlocks the gate
player.signal(&mut world, "unlock", Duration::ZERO)?;

// Each simulation tick, before checking triggers and syncing the world
let mut events = Vec::new();
player.advance(&mut world, dt, |event| events.push(event))?;
for event in events {
    match event.marker.event.as_str() {
        "ignite" => world.set_enabled(event.handle, "magic/iris", true)?,
        "opened" => world.set_enabled(event.handle, "magic/crossing", true)?,
        _ => {}
    }
}
```

Game code owns side effects. On locking, disable the crossing again.
The timeline only changes transforms and reports events. Each event carries
the instance handle, originating state, marker name, time and optional JSON
data. A tick commits one final pose before delivering any events. If the
handle is stale or the pose fails validation, the clock stays put and no
events fire.

## Author a version 1 timeline

- Set `initial` to a name in `states`. Give each state a `duration` in seconds.
  A state holds its last pose unless it has `repeat: true` or a `next` state.
  A transition to `next` consumes any leftover time in the same tick.
- Map signal names to target states in `on`. An unmapped signal returns false.
  Calling `play` directly restarts the selected state. A fade can last up to
  the target duration. Interrupting it blends from the displayed pose.
- Map relative node paths in `tracks` to keys in strictly increasing time
  order. Each key has `at` and a complete `value` offset from the captured
  rest transform. Omitted fields use zero translation, zero yaw and unit
  scale. An omitted track returns to rest. Position follows local axes and
  scale. Use `yaw_deg` beyond 360 for spins. Fades take the short arc.
- Set the outgoing key's `ease` to `linear`, `smooth`, `hold`, `in_quad`
  or `out_quad`. Outside the keyed interval the nearest key holds.
- List `events` in time order with positive `at` values up to the duration.
  Playback includes the end of each interval and excludes its start.
  Ties preserve file order. Catch-up limits are 4,096 wraps with markers
  per clip, 1,024 automatic transitions and 65,536 events per tick.

Use `pause` or a nonnegative `set_speed` for playback control. A `seek`
clears the fade and samples silently. `reset` restores the captured transforms
without rewinding the clock. Drop the player when despawning its instance.

## Skeletal clips

Build a `gw_assets::animation::Markers` track with `Markers::new` using the
clip duration in seconds and a vector of markers. Use the skeletal player's
`advance_marked(dt, &track, callback)` in place of `advance(dt)` for footsteps
or spell cues. Only the destination clip emits markers during a blend.
Seeking is silent.

## Reproduce the demo

The [capture test](../tools/world-viewer/tests/world_scenes.rs) uses the real
renderer and mixer. With a working graphics adapter and FFmpeg, run from the
repository root.

```sh
mkdir -p captures/animation
cd tools/world-viewer
GW_WORLD_MOVIE=../../captures/animation cargo test --offline --locked --test timeline --test world_scenes
```

The resulting file is `captures/animation/waygates.mp4` under the repository root.

## Planted stance and grips

For articulated props or segmented characters, use [gw_scene::stance](../crates/scene/src/stance.rs).
`contact` samples a height field under the foot and on either side along both
horizontal axes. The result places the sole at the sampled height with local
+Y along the slope normal and +Z along the projected facing vector. Keep the
contact position fixed during the stance part of a step.

`reach(root, goal, pole, [upper, lower])` returns the bend and reachable end
in world space. Use a pole on the desired side of the elbow or knee. An
unreachable goal clamps to the range of the two bone lengths. A coincident
root and goal has no reach direction and returns `None`. [The Last Ward](LAST-WARD.md)
lowers the pelvis before solving both legs and samples the casting point
from the same world transform used to draw the staff.

## Character performance

Build [Copper](../examples/wilderness/README.md), then run
`cargo run -p gw-assets --example performer` from the root. The example reads
four clips and exercises 120 frames of constraints and another 120 ticks of
physical reaction on a 31-joint rig.

- `skin::actor::Graph` routes events through a Player. A transition with
  no event runs on one-shot completion. Connect before playback. State
  changes preserve the player's current fade pose.
- `Space([&idle, &walk, &trot, &run])` blends local transforms across two
  clamped axes. Supply a common unwrapped cycle phase. For additive or
  masked upper-body motion use `skin::blend::Tree`. Selecting a root extracts
  its translation from the palette. Feed the difference between successive
  travel values to `gw_physics::Motor::drive` after World::step. Supply local
  X/Z metres. Root input replaces the velocity request for that tick. Without
  it the driver accelerates toward the requested world velocity. The driver
  turns toward the request, passes jump speed to Character and measures
  velocity after the sweep, excluding platform motion.
- Append equipment, apply hide masks and use `Skin::dye` with a mesh name
  and linear multiplier. Start from a clean skin for each colour variant.
  Use reshape for body proportions, fit the palette once, then solve.
  Constraint::Reach accepts three consecutive joints, a target and pole.
  Gaze takes a bind forward axis and angular limit in radians. Ordered solves
  commit together. Read prop transforms through socket after constraints.
- `Speech::sample` overlays a phoneme-to-shape table and periodic blink on
  expression weights. Supply timed labels in seconds from your dialogue track.
  Feed the result to reshape. No audio recognition is performed. See
  `dye_blink_and_crossfade` for the mouth crossover at one second.
- Pin a Particles strand to a socket for hair or a dangling accessory.
  Cloth and strands use distance constraints. Ragdoll::capture copies the
  posed joint graph. Kick a free point with a delta velocity, tick at 120 Hz
  and read the palette. This solver uses floor contact and distance limits,
  with no articulated joint angle limits.

## Data-driven performances

Use [the fox graph](../crates/gw/templates/forest/fox.json) as a starting point for
`gw_assets::skin::director::Director::parse`. Supply the JSON, the skin and a
loader mapping each named clip to a Clip. An event on a transition can be
sent with `send`. A non-repeating state can also transition at completion.
Advance in seconds. In a state, `"face": {"blink": [[0,0],[0.2,1],[0.3,0]]}`
drives an existing named shape with time and weight keys.

Call `sample` with the skin, base shape weights and the current gaze or reach
constraints. Apply the returned weights to the shape and upload the palette.
The facial curves follow the active state's playback clock. Skeletal fades
use the player. For a physical reaction, `Ragdoll::limit_limb` constrains a
three-joint bend in degrees. `Particles::tick_against` resolves sphere contacts
alongside link, bend and floor constraints.

`Clip::root_pose` returns accumulated translation and rotation relative to
the first key and a palette with that motion removed. Local translations
turn with the character on each loop. Apply the difference between successive
root transforms to the actor, then resolve movement against physics. Restart
the reference sample when switching clips or seeking.
