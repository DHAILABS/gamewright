# Gamewright visual effects

A cast is one reusable recipe, one seed and two world positions. Game code
decides when a spell lands and whether it hits. Visual contact events spawn
decorations locally and never award damage. The same recipe can run offline.

## Presets for game code

Start in `tools/world-viewer`. The first three commands work without a GPU.
Use the same recipe for the game and the offline renderer.

```sh
cargo run --locked --bin vfx -- --list
cargo run --locked --bin vfx -- --export scorch > /tmp/ash.json
cargo run --locked --bin vfx -- --check /tmp/ash.json
cargo run --locked --bin vfx -- /tmp/ash.json /tmp/ash.png --time 0.5
cargo run --locked --bin vfx -- --catalogue ../../captures/vfx/library --movies
```

Open `catalogue.html` in the output directory. Filter by group or search
descriptions, select a preview, then copy the Rust snippet or save an
edited JSON variant. The preview shows the original. Run the CLI to
validate and render edits. Omit `--movies` for stills without FFmpeg.
Movies require FFmpeg with libx264 and an even output width and height.

| Group | Preset names | First controls to try |
| --- | --- | --- |
| Spell | storm, ward, ember, heal, nova, venom | flight, height, layer color, size and timing |
| Impact | eruption, shatter, sparks | debris speed, lift and bounce, spark scatter |
| Environment | campfire, gust, cinders | duration, rate, field drift and curl |
| Decal | scorch, fracture, frost, tracks, splash, corrosion, ripple, target, runes, arrow | radius, color, rotation, life and fade |
| [Decal materials](#decal-materials) | molten_cracks, gilt_seal, wet_tracks, rime | emission, roughness, metalness and relief |

`PRESETS` exposes the names, groups, descriptions, preview times and
original JSON. Cache compiled effects at asset load. `tuned` copies and
validates a variant without affecting existing casts. `parts()` borrows
the base and advanced settings. `to_json()` exports all resolved defaults.

For first-use effects with smoke or GPU fragments, call
`scene.prepare_effect(&renderer, &effect)` on the landscape during loading.
Set the resolution, post-processing and detail budgets first. This
prepares the volume pass, its noise texture and the debris compute pipeline
as needed. It starts no casts and advances no simulation. The renderer
still creates missing resources on demand after a quality change. The
[Observatory](../tools/world-viewer/src/bin/observatory/main.rs) prepares
its impact effects before the first frame.

```rust
use world_viewer::vfx::Effect;

let seal = Effect::preset("runes")?.tuned(|_, extra| {
    let mark = &mut extra.decals[0];
    mark.radius = 0.8;
    mark.life = 6.0;
    mark.fade = 1.5;
    mark.color = glam::vec4(4.0, 2.1, 1.1, 0.9);
})?;
if let Some(id) = scene.vfx.play(&seal, hit, hit, seed) {
    scene.vfx.orient(id, surface_normal);
}
```

## Surface marks, mesh fragments and smoke

Use `Effect::with_advanced` for typed composition or add an `advanced`
object to a recipe. [Eruption](../tools/world-viewer/src/vfx/eruption.json)
combines all three features. Each decal, volume and debris burst takes one
of the 32 layer slots. Advanced layers disappear on either stop mode.

- `decals` project procedural patterns onto terrain and lit rigid surfaces
  around the target. Water and protected skinned meshes are excluded.
  Set half-depth in metres to avoid marking nearby parallel surfaces.
  The default normal is +Y. Rotation uses radians. RGB below one darkens
  existing color and excess above one adds light to the tint. Alpha scales
  coverage. A zero life holds until stopped. Keep the handles for runes,
  arrow and gilt_seal, and release them when leaving the area. Only the newest 16 visible
  stamps render, oldest first. Hidden marks still occupy cast slots and
  may reappear. Use retarget and orient to follow a moving surface.
- `debris` launches one burst of tumbling mesh fragments from the target at
  the specified delay. GPU compute integrates drag, wind and gravity at
  120 Hz, bouncing on a plane at the launch point's Y coordinate. It
  does not sample terrain or report gameplay contacts. Use CPU layers
  for those. Up to 16 bursts and 32,768 pieces draw per frame.
- `volumes` trace smoke, heat emission and refraction through expanding
  ellipsoids, clipped by scene depth before bloom. Enable HDR post.
  Volumes are composited in order of centre distance, so overlapping
  clouds can change order as the camera moves. Set `scene.vfx.volume_budget`
  to 0–8 and `volume_steps` to 4–32 (default 20). Start with a budget of
  zero on slower GPUs, then profile. OpenGL with 4× MSAA uses one extra
  depth draw shared with ambient occlusion and lens effects. GPU debris
  remains disabled on OpenGL. Reduced motion and
  disabled detail omit both volumes and debris. Keep essential cues on
  regular layers or decals.
  A volume's `far` (50 to 1000 metres, default 0) lets an effect placed in a
  level be seen past the 40 m in which effects play: its smoke goes over into
  six large puffs between 28 and 40 m from the eye and fades out over the last
  15% of `far`. The puffs come from the clock alone, take no cast, no light and
  no volume pass, and stay up close where volumes are off. `chimney` and
  `campfire` have `"far": 150`. A volume that stands (its `drift` lifts it less
  than its own half height) is seen from afar as a column of its own height and
  lean. The far form has the colour of the volume and of the recipe's mist.
  Two smokes placed in one spot are one: if one recipe has a `far` and the other
  has none, only the other is drawn, near and far, as far as the first reaches.

Run `cargo test --locked --test effects preset_cost -- --ignored --nocapture`
alone to measure the blank scene and three presets at 1080p with bloom.
This includes driver submission and GPU completion, excludes readback and
uses one sample per pixel. It measures this test scene, not game frame rate.

## Decal materials

Start with [molten cracks](../tools/world-viewer/src/vfx/molten_cracks.json)
for a cut that glows even in shadow. Change the emission to turn it into
a cold magical fracture, or use `wet_tracks` for a mark that catches the sun.

```rust
use glam::vec3;
use world_viewer::vfx::Effect;

// Set once during scene setup for full material response on textured terrain.
scene.physical_ground = true;
let cracks = Effect::preset("molten_cracks")?.tuned(|_, extra| {
    let m = &mut extra.decals[0].material;
    m.emission = vec3(0.08, 0.64, 2.6);
    m.orm = Some(vec3(0.8, 0.28, 0.0));
    m.relief = -0.018;
})?;
if let Some(id) = scene.vfx.play(&cracks, hit, hit, seed) {
    scene.vfx.orient(id, surface_normal);
}
```

The optional `material` object uses the procedural pattern or painted image
alpha, scaled by tint alpha, projection depth and lifetime fade. All fields
default to neutral. Older recipes keep their original appearance.

- `orm` holds ambient occlusion (1 is open), roughness (0 is polished) and
  metalness (1 is metal). Each ranges from 0 to 1. Newer marks blend over
  older finishes. Omit the field to leave the underlying finish intact.
- `emission` adds linear RGB after lighting, from 0 to 128 per channel.
  Bloom and [indirect lighting](SHOWCASES.md#twin-gates-and-indirect-light)
  can pick up the glow. Use a local light for illumination outside the view.
- `relief` is apparent height in metres from −0.25 to 0.25. Positive
  values raise edges and negative ones cut into the surface. The slope
  of the combined mask changes the shading normal. Geometry, collision,
  silhouettes and shadow maps stay unchanged.

Lit rigid meshes accept the material with or without their own maps.
On terrain, relief and finish require terrain material weights. The CLI
enables physical terrain for previews with `orm` or `orm_map`. Use
`--physical-ground` to keep the same lighting when comparing with an
unmapped recipe. A nested cue scales relief with its size and tints the
emitted light. For fine variation within a mark, add [texture maps](#texture-maps).

## Painted decals

Load the complete image set once per landscape. Pass straight (unpremultiplied)
sRGB RGBA8 bytes, top row first. Each picture must be 512 or 1024 pixels
square. Names are case sensitive. An invalid set leaves the old set intact.

```rust
let glyph = image::open("frost_glyph.png")?.into_rgba8();
let pictures = [("frost_glyph", glyph.as_raw().as_slice(), glyph.width(), glyph.height())];
scene.decal_images(&renderer, &pictures)?;
let fx = scene.parse_effect(r#"{
    "advanced": {"decals": [{
        "pattern": {"image":"frost_glyph"},
        "radius": 1.4, "life": 4, "fade": 1, "color": [0.6,1.2,2,1]
    }]},
    "layers": [{"shape":"star","offset":[0,0.5,0],"size":[0.1,0.7,0]}]
}"#)?;
let id = scene.vfx.play(&fx, hit, hit, seed);
```

The registry belongs to the landscape. `scene.parse_effect` rejects unknown
IDs. Use `Effect::parse_with_images(json, &pictures)` for offline validation.
Standalone `Effect::parse` has no registered images. A tuned copy can reuse
image names already present in the effect. Parse against the scene again
to introduce another image. Replacing the set resolves active casts by
name. Removed images disappear, while other layers keep playing.

Images use the entire square. Radius is half its width, white is the
default tint, alpha scales opacity, and the top edge points along −Z on
horizontal ground at zero rotation. Use the same orientation, depth, life
and fade as for procedural decals. All marks share the 16 visible slots.
The renderer premultiplies in linear light before filtering, builds a
full mip chain and uses trilinear sampling. The largest image sets the
array size for all layers, about 1.33 MiB each at 512 or 5.33 MiB at 1024.

Repeat `--image` for each named colour image in a custom recipe.

```sh
cargo run --locked --bin vfx -- --check frost.json --image frost_glyph=frost_glyph.png
cargo run --locked --bin vfx -- frost.json preview.png --image frost_glyph=frost_glyph.png
```

## Texture maps

The CLI also accepts [cooked DDS textures](TEXTURES.md). Use sRGB DDS for
`--image` and linear DDS for `--data-map`. The CLI checks the colour space
even with `--check`. Decals decode the largest mip and rebuild the shared
arrays, so using DDS here leaves the array allocation unchanged.

The [compass example](../tools/world-viewer/examples/decal_maps.rs) writes
four 1024 × 1024 images and two editable recipes. Compare the same painted
face under identical lighting with and without brass inlay, enamel and
glowing stones. Run these commands from `tools/world-viewer`.

```sh
p=../../captures/runtime/compass
cargo run --locked --example decal_maps -- "$p"
cargo run --locked --bin vfx -- "$p/flat.json" "$p/flat.png" --physical-ground \
  --width 1280 --image face="$p/face.png"
cargo run --locked --bin vfx -- "$p/compass.json" "$p/compass.png" --width 1280 \
  --image face="$p/face.png" --image glow="$p/glow.png" \
  --data-map normal="$p/normal.png" --data-map orm="$p/orm.png"
```

Use `scene.decal_textures(&renderer, &pictures, &data)?` to replace both
sets in one call. The two slices use the same tuple layout and size limits
as `decal_images`. Each set has its own mip chain and largest image size.
Use `Effect::parse_with_textures(json, &pictures, &data)` or the same CLI
flags with `--check` for validation without a GPU.

| Recipe field | Set | Interpretation |
| --- | --- | --- |
| `pattern.image` | `pictures` / `--image` | Straight sRGB paint. Alpha masks the whole decal. A procedural pattern can supply coverage instead. |
| `material.emission_map` | `pictures` / `--image` | Straight sRGB multiplied by its alpha and the linear `emission` colour. Set `emission` to `[1,1,1]` for unit strength. It defaults to zero. |
| `material.normal_map` | `data` / `--data-map` | Linear tangent-space RGB. Neutral is `[128,128,255]`. Red points right and green points up the image. The normal rotates with the mark and combines with relief. |
| `material.orm_map` | `data` / `--data-map` | Linear red occlusion, green roughness and blue metalness. Optional `orm` values multiply these channels. |

Linear maps ignore alpha. All maps share the projection, rotation, depth
and fade of the mark. Names must be unique across both sets. Missing maps
or names in the wrong set fail validation. When replacing textures, an
active mark hides until all its names resolve again. Calling `decal_images`
also clears the data set. On terrain, adding a normal, finish or relief
makes the paint part of the lit surface. Colour-only marks keep their
original blend after lighting.

## Integrate

Enable HDR and bloom with `Renderer::enable_post` before constructing
`Landscape` for the look in the previews. Compile once when loading assets.

```rust
use world_viewer::vfx::Effect;
let fire = Effect::ember();
let cast = scene.vfx.play(&fire, hand, impact, event_seed);
// Update moving endpoints before advancing the scene each frame.
if let Some(id) = cast {
    scene.vfx.retarget(id, hand, impact);
}
scene.advance(dt);
```

Use `scene.advance_over(dt, Some(&height_at_xz))` instead for terrain bounces.
The fallback floor is the target's Y coordinate. Use one advance per frame.
Call `scene.vfx.stop(id, false)` to stop emission and drain existing particles,
or pass true to clear instantly. Handles are local to their owning pool.
When no slot is available play returns None. Use `Camera::Walk` for world FX.
The flat map omits the geometry.

## Author a recipe

Read the [lightning](../tools/world-viewer/src/vfx/storm.json),
[projectile](../tools/world-viewer/src/vfx/ember.json),
[healing ward](../tools/world-viewer/src/vfx/ward.json) and
[airborne cinders](../tools/world-viewer/src/vfx/cinders.json) examples.
Use `Effect::parse` for JSON and `Effect::compile` for typed Rust recipes.
Unknown fields, out-of-range parameters and recursive child graphs fail at load.

- Time uses seconds and distance uses metres. Y points up. Each layer has a
  delay, an initial burst (defaults to one) and a rate over a duration.
  Set burst to zero for continuous emission only. Jitter shortens each life
  by a random fraction up to its value.
- Anchor at source, target or flight. Flight uses the top-level flight time
  and parabolic height. Follow pins to the moving anchor plus offset.
  Without follow, particles detach at birth. Set the impact delay explicitly.
- Spread samples a disk or its rim with ring enabled. Radial speed, uniform
  spherical scatter and velocity combine. Gravity is signed vertical
  acceleration. Drag slows particles. Attraction pulls toward the anchor,
  vortex adds tangential acceleration and turbulence perturbs the path.
- Bounce is vertical restitution from 0 to 1. On first floor impact
  `on_hit` may name a zero-based contact layer. `on_death` works independently.
  These child layers are terminal bursts at the event position.
- Size and linear RGBA color each have birth, midpoint and expiry keys.
  Size is radius. Light scales a local point light. Use HDR values for bloom.
  Glow, star, plasma and mist face the camera. Spark stretches with speed.
  Ball (a burning head with a torn tail) and shard (a turning crystal) lie along
  their flight or velocity. `stretch` is their length in widths. Their head keeps
  its shape from every side, only the tail shortens.
  `seen` keeps a particle at least that share of the picture's height in radius,
  for something a player must find from afar.
  With follow, `orbit` circles the path at that radius, `spin` radians a second, a burst
  evenly spaced. A ball or shard with spin and no orbit turns end over end.
  A wave or sigil pinned to a flight stands across it.
  Wave and sigil default to horizontal. Lift them above the floor or call
  `face(handle, normal)` to turn their plane towards a shield or slope.
  This preserves spin in radians per second. `orient` controls decals separately.
  Both bolt and beam join a particle to the source. Beam draws a steady
  core that remains visible in reduced motion when used on a primary layer.
  These materials are additive. Use `scene.effects` for alpha smoke sheets,
  sampled trails, textured beams and flipbooks.
- GPU fields cycle motes in blocks of 128. Each block uploads 64 bytes.
  Position is evaluated from the seed, elapsed time, disk spread, drift
  velocity and curl in the vertex shader. Fields follow the target, have
  no contact events, and fade in and out over a quarter second.
  Numeric `duration` and `cycle` are each 1/120 to 120 seconds. A finite
  field expires after its duration. For ambient dust, mist or sparks,
  `"duration":"forever"` (Rust `f32::INFINITY`) keeps cycling until
  `vfx.stop(handle, false)`. The field still uses the normal block budget.

```json
{"fields":[{"blocks":2,"duration":"forever","cycle":8,"spread":5,"drift":[0.1,0.2,0],"curl":0.3,"radius":0.015,"color":[1,0.8,0.5,0.35]}]}
```

## Casting from moving characters

[The Last Ward](LAST-WARD.md) uses one clock for the pose and release.
For a projectile, capture the tip at release and call `aim` on subsequent
ticks to update the destination. For a continuous beam, use a target layer
with `follow: true` and update both endpoints with `retarget`. A cancelled
wind-up calls `stop(handle, true)` and cannot release.

```rust
pool.reserve_cues(64, 192); // set once, before ordinary effects
let id = pool.play_cue(&projectile, tip, target, seed);
// On a later tick, retain the original release point.
if let Some(handle) = id {
    pool.aim(handle, moving_target);
}
```

## Cost and quality

The CPU clock runs at 120 Hz, at most 60 ticks per call. A longer pause
discards excess ticks and counts them. Default limits are 128 casts,
32 layers plus fields combined per recipe, 8,192 live CPU particles,
16 local effect lights and 256 visible GPU blocks (32,768 motes).
`Vfx::new` sets the particle cap up to 65,536. `field_budget` sets the
block cap up to 1,024. Earlier casts get space first. Detail layers leave
1/16 of capacity free for primary cues, up to 256 slots. Saturation can
still suppress a primary cue. Check `stats()` for CPU counts and drops.
GPU fields use a separate budget and are excluded from those counters.

`reserve_cues(systems, particles)` keeps a minimum number of cast slots
and CPU particles available to `play_cue`. Active protected casts and
their live primary particles count toward the respective minima. They can
also use shared space. Detail layers cannot spend the protected particles.
Changing the reservation never evicts existing effects. Both minima default
to zero. Keep primary cues small enough to fit together. Track
`stats().cue_refusals` for full system slots and `cue_drops` for lost primary
particles within accepted cues. Neither counter measures GPU visibility.

For a live game, pass measured frame intervals to `vfx::adaptive::Adaptive`.
Six consecutive intervals above 108% of the target lower one quality tier.
Recovery requires 72 consecutive intervals below 78%. Apply the tier to
`Vfx::quality` for GPU budgets. The host can also switch detail and post
effects. Use fixed settings for deterministic captures.

Set `scene.vfx.detail = false` to skip future decorative emissions and all
GPU fields. Reduced motion also hides existing detail, bolts and local FX
lights, freezes procedural time and softens remaining cues. Depth-tested
spells and fields take one instanced draw each when visible. Their cost
also depends on screen coverage and how many transparent layers overlap.

## Capture and verify

From tools/world-viewer run

```sh
cargo run --locked --bin vfx -- storm /tmp/storm.png --time 0.69 --width 1440
cargo run --locked --bin vfx -- src/vfx/ember.json /tmp/ember --time 0 --frames 78 --fps 30
cargo test --locked --lib vfx
cargo test --locked --test effects -- --test-threads=1
cargo --config 'profile.test.package.world-viewer.opt-level=3' test --locked --lib vfx::tests::crowd -- --ignored --nocapture
```

The cadence test compares full images at 30 and 60 Hz and verifies exact
background restoration after cancellation. The CPU load test casts every
third frame for 360 frames at 60 Hz. Its timings include simulation and
instance preparation, excluding driver submission, drawing and post-processing.

## Design references

[Unity VFX Graph contexts](https://docs.unity3d.com/Packages/com.unity.visualeffectgraph@17.0/manual/Contexts.html)
informed the separation of spawning, updating and drawing.
[Niagara scalability](https://dev.epicgames.com/documentation/unreal-engine/scalability-and-best-practices-for-niagara)
informed shared budgets and detail controls.
[Godot particles](https://docs.godotengine.org/en/stable/classes/class_gpuparticles3d.html)
provided a reference for fixed updates and child effects.

For production scenes measure overlapping casts on target hardware first.

## Nested cues and detail

The illustrated catalogue contains 108 editable recipes. Use `--list` for the
full manifest and `--catalogue <dir> --width 480` for a local searchable gallery.
Additional starting points include sunwell, soul_cage and tide_call for rituals,
comet and heartseed for moving effects, chimney, fire_column and dust_devil for
volumes, masonry and slate for breakage, snowfall and pollen for weather, and
arrival, broken_ward and lava_crust for animated or layered marks. Mark spin is
in radians per second. Use a life of zero to keep a mark on stage.

```rust
use world_viewer::vfx::score::{Cue, Quality};
let mut cue = Cue::preset("sunshot", 0.)?;
cue.params.tint = glam::Vec3::new(1., 0.62, 0.31);
cue.children.push(Cue::preset("shatter", 0.5)?);
cue.children.push(Cue::preset("ground_fog", 0.62)?);
scene.vfx.quality(Quality::Medium);
let score = cue.compile(Quality::Medium, eye.distance(target))?;
let handles = score.play(&mut scene.vfx, source, target, 17);
```

Nested delays add and tint, scale and density multiply. Compilation allocates
an independent cast for each effect at playback. Save compiled scores by
distance band. Up to 16 levels and 128 casts are supported. Invalid data fails
compilation. Play rejects the entire group if there are too few system slots.
The particle pool still bounds emission. Distance scales counts and rates,
preserving at least one particle for each nonempty burst. Global Low, Medium
and High modes allow 16, 96 and 256 field blocks, 0, 3 and 8 volumes and
0, 8192 and 32768 GPU mesh particles respectively. Low omits volume-only
cues. Leave a regular layer for essential indicators.

Set `advanced.debris.emission` in seconds to distribute births over the burst.
Zero launches everything at once. Life measures the whole effect from launch.
Persistent compute state and indirect draw arguments live on the GPU. A
missed render catches up from the same seed. Use Vulkan or another backend
with indirect execution and at least two compute storage bindings.

## Particle interaction

Use `Vfx::advance_in` once per simulation step in place of advancing the
same Vfx again via Landscape. Supply Dynamics with a terrain height callback,
a segment query and a world acceleration callback. For example, on a static
surface with a vector field and a single triangle

```rust
use world_viewer::vfx::dynamics::{Dynamics, triangle};
scene.vfx.advance_in(dt, Dynamics {
    floor: Some(&ground),
    sweep: Some(&|a, b| triangle(a, b, vertices)),
    acceleration: Some(&|p| wind.sample(p)),
}, |event| impacts.push(event));
```

Flow interpolates a regular 3D grid of acceleration vectors, X fastest.
Signed layer attraction supplies pull or repulsion alongside vortex and
turbulence. Sweep can also query Depth with the host's previous CPU depth
samples and matching wgpu view-projection matrix. Offscreen sweeps miss.
The host provides this buffer. There is no synchronous GPU readback in the
simulation. Only bouncing particles query surfaces. The nearest hit wins,
and an Impact includes incoming velocity, position, normal, handle and layer
on first contact. Queue follow-up casts after the step. Contact layers can
also trigger on hit or death inside a recipe.

## Breaking structures and branching arcs

See `branching_ribbons_and_a_crumbling_wall` in tests/effects.rs. Effects::fork
copies a travelling arc's ribbon and head at its current position, admitting
all requested branches together. Trail.fill accepts a scrolling sheet.
Structure in vfx::fracture models an ordered assembly of pre-fractured
pieces. Each piece has a strength, rest transform, ground clearance and an
optional earlier supporting index. Repeated damage detaches weakened pieces
and unsupported dependents. Use scatter to cap the dust and debris response.
Advance with a floor callback and pass poses to Batch::place_affine. This
decorative collapse does not update gameplay colliders or split arbitrary
triangles at runtime.
