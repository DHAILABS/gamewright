# Offline shots

Create a headless renderer, call `resize_frame(width, height)` and
`enable_post(Settings::default())` before creating the Landscape. Use a
`gw_scene::camera::Rail` keyed in seconds. This example records ten seconds at
24 fps with the walk camera's existing projection.

```rust
use world_viewer::{film::record, landscape::{Camera, Sight}, lens::{Lens, TiltShift}};
record(output_dir, 24, 0..240, |_, seconds| {
    let t = seconds as f32;
    let shot = rail.at(t);
    let sight = Sight { eye: shot.eye, forward: (shot.target - shot.eye).normalize() };
    scene.lens = Some(Lens {
        tilt_shift: Some(TiltShift {
            center: 0.5 + 0.08 * t.sin(), width: 0.25, angle_deg: -6.,
            blur_pixels: 14., saturation: 1.12, contrast: 1.06,
        }),
        ..Default::default()
    });
    scene.draw(&r, None, glam::Vec3::ZERO, Camera::Walk { sight, models: &models }, |_| {});
    r.readback()
})?;
```

The centre is measured from the top at mid-frame. Width is the full sharp
strip perpendicular to the line. Both use frame height as one unit. Positive
angles slope down to the right. Blur grows over 28% of frame height up to the
given radius (32 px maximum). Saturation and contrast are linear HDR gains
with one neutral. Set the band to None to bypass both blur and grading.

Files start at `frame-000000.png`. Resume with e.g. `120..240` for the second
half. For independent frames leave temporal and shutter at zero, sample all
animation at the supplied time, fix seeds and preload assets. History-based
effects require the same preceding frames. Pixel comparisons use the same
device and build. See the [render tests](../tools/world-viewer/tests/lighting.rs).

## Assemble a rigid building

Use a binary glTF with embedded geometry, normals and one mesh-bearing node
per part. Place the returned batch with the other landscape models. Sample
before each draw, including the first. This example grows each part from its
own bounds centre, beginning at the bottom.

```rust
use world_viewer::landscape::assembly::{Assembly, Motion, Order, Start};
let (mut building, mut batch) = Assembly::new(&r, glb_bytes, Order::Height,
    0.045, Motion { duration: 0.55, ..Default::default() })?;
batch.place(&r, &[[x, y, z, 1., yaw]]);
for part in building.parts_mut() {
    if part.name().starts_with("roof") {
        part.motion.delay += 0.3;
        part.motion.start = Start::Offset(glam::vec3(1., 2., 0.));
        part.motion.arc = 0.6;
    }
}
let slot = models.len();
models.push(batch);
// Inside the recording closure, before scene.draw
building.sample(&r, &mut models[slot], seconds as f32 - shot_start)?;
```

Height sorts by bounds centre with ties in glTF traversal order. For precise
choreography pass `Order::Names(&["base", "wall", "roof"])` listing every
mesh-bearing node once. Empty group nodes are skipped. Times are seconds.
Each delay starts at the common delay plus index times stagger. The path
uses smoothstep and an optional vertical arc in model units. Offset starts at
full size. `Start::Below(0.1)` starts with the top at local y = -0.1. Use Grow
for an invisible start on uneven terrain.

Sampling rewrites a single vertex buffer shared by colour and shadow passes.
It costs CPU and upload bandwidth proportional to the expanded vertex count.
All placements of a batch share the clock. Use separate batches for separate
times, avoid static LOD substitutes during movement and stop sampling once
settled until the next seek. Translation and uniform growth preserve normals.
The final pose uses the imported vertices directly.

## Render the Lantern Archive

Run from `tools/world-viewer` with a working graphics adapter. This six-second
silent sample moves from an overhead view through the open roof. The gate
fits together as the lights come on. The test writes 180 frames before
checking a separate twelve-part tower against static geometry.

```sh
export GW_ARCHIVE_SHOT=../../captures/runtime/archive
cargo test --locked --test lighting film_assembly
ffmpeg -framerate 30 -i "$GW_ARCHIVE_SHOT/frame-%06d.png" -frames:v 180 -pix_fmt yuv420p -crf 16 -movflags +faststart ../../captures/runtime/archive.mp4
```

## Move a group after assembly

Use `Assembly::grouped(r, glb, &["wheel"], Order::Height, 0.12, Motion::default())?`
to merge a uniquely named glTF node and its meshes and children into one part.
Select disjoint subtrees. Mesh nodes outside them keep their own clocks.
`Order::Names` describes the resulting parts. Locate the part once by
`part.name()` and keep the index.

```rust
let part = &mut assembly.parts_mut()[index];
part.rotate(glam::Vec3::Z, (seconds - 3.).max(0.) * 1.6)?;
assembly.sample(r, &mut batch, seconds)?;
```

Angles are absolute radians about the authored node origin. Both the axis and
`part.pivot` use model coordinates. To lift a cage, set `part.transform` to
`glam::Affine3A::from_translation(glam::Vec3::Y * rise)`. Use a finite
orientation-preserving transform. It acts after the construction pose.
For scrubbing, set the value on every sample including before landing.
An identity transform restores the construction animation alone.

## Bake terrain for offline shots

In the client, after it has created the ground, call
`world_viewer::landscape::terrain::bake("reach.gwt", &world.vertices, &world.indices)?`.
Use a separate file for each region. The path's parent must already exist.
In the offline film call `land.replace_baked(r, "reach.gwt")?`. To adjust
the mesh before uploading it, use `terrain::Patch::load(path)?` and pass
its vertices and indices to `Landscape::replace`. GWT1 contains geometry,
vertex tints, water layers, material indices and texture coordinates.
It excludes textures, gameplay state, fog discovery and credentials. The
file has a checksum and a 256 MiB limit. Capture only terrain cleared for
the intended audience. The engine repository contains no game-world bakes.

Supply all six material triples at a common resolution of either 512 or
1024 square. Landscape detects the first image size and validates the rest.
Mip selection follows the array size. Use the same resolution on live reload.

## Continuous camera moves and night shots

Use `rail.through(t)` for cubic eye, target and field of view curves through
timed keys. Tangents are shared across each interior key and use the actual
time interval. Key spacing controls speed and corners can overshoot.
`rail.at(t)` still eases to rest at each key.

To reflect a rising building, enable HDR before constructing the landscape
and set `Lens.water` to `Some(Water { level, planar: true, reflection: 1.,
..Default::default() })`. The new camera mirrors the scene, so use a dry
submerged mesh and remove the duplicate upside-down building and opaque
`water_layer` surface. See [lake optics](RUNTIME.md#lakes-beams-and-contact-shadows).

For a dark blue night with stars and no aurora use linear RGB values.

```rust
scene.night = true;
scene.palette.night_zenith = Vec3::new(0.012, 0.03, 0.25);
scene.palette.night_horizon = Vec3::ZERO;
scene.night_sky = Some(world_viewer::landscape::NightSky {
    stars: 1., band: Vec3::ZERO,
});
```

Set both palette colours, stars and band to zero for black. Keep celestial
bodies, lightning, clouds and fog disabled for a completely empty sky.
`None` preserves the default aurora. Set `scene.twilight = 1.` to bring
the surrounding haze to its night colour as well.

For a fixed glow call `scene.particles.steady(at, effect, 1)` with identical
start and end radii, zero spread, scatter, velocity and acceleration.
Opacity stays at the supplied value through the last live frame.
Ordinary bursts fade in over the first eighth of their lifetime.

## Animated light, lava and smoke

The lens resolves water, mist and contact shadows before tilt-shift,
focus blur and shutter blur sample the frame. Temporal history still
stores the scene before these effects so they do not accumulate. Spatial
blur uses one extra full-resolution HDR intermediate, allocated on demand.

Place multiple copies of the same mesh with independent linear RGB gains.
For a pulsing tear, update its placement each frame using the shot clock.

```rust
let gain = 1.25 + (seconds * 3.0_f32).sin();
tear.place_affine_tinted(&renderer, &[(transform, [gain; 3])])?;
lava.scroll(&renderer, [0.0, -0.18], seconds)?;
```

`Batch::place_affine_tinted` multiplies base colour and emission, including
the emissive texture. Alpha is unchanged. Gains must be finite and
nonnegative. Invalid input leaves the previous placements intact.
Ordinary placement calls restore white multipliers.

Keep a handle to the painted `Surface` used by the ribbon. `Surface::scroll`
sets UV0 to its original coordinates plus speed times absolute seconds.
Use repeat wrapping for seamless loops. Negative rates reverse direction.
Clones share the update, including cutout shadows and custom albedo UVs.
UV1 stays fixed. Passing zero seconds rewinds the material.

Set the particle budget once before spawning.

```rust
scene.particles = world_viewer::particles::Particles::new(12_000, 1);
assert_eq!(scene.particles.limit(), 12_000);
scene.particles.set_depth_sort(true);
```

Replacing the pool clears live particles and resets the random seed and
drop counter. The separate VFX pool is unaffected. Back-to-front sorting
is on by default and uses billboard centre depth for each view. Ties keep
birth order. Set it to false for birth order throughout. Sorting cannot
resolve intersections with opaque scenery or separate equal-depth puffs.

## Tinting textured terrain

To colour one ground material across a set, use its zero-based slot in
the six material triples passed to `Landscape`. For ice in the fourth slot
under warm light, start with a blue linear RGB multiplier.

```rust
scene.tile_tints[3] = Vec3::new(0.08, 0.38, 1.0);
```

Each slot defaults to white. The shader multiplies the decoded albedo
before blending neighbouring materials and applying lighting. The normal,
roughness and occlusion maps keep their original values. Gains above one
are allowed. Negative and non-finite components fall back to one.
Change the array before drawing to animate the tint without uploading
the mesh again. This works on streamed terrain too.

For local colour variation on an ordinary ground mesh, set
`scene.ground_vertex_tint = true` and paint linear RGB in vertex fields
3 through 5. White leaves the tile unchanged. In daylight and interiors
the interpolated vertex colour multiplies the blended albedo. Outdoors
at night, vertex colour already scales the environment lighting and
is applied only once. Streamed terrain uses those fields for heights,
so use slot tints there. Vertex tinting defaults to off.

The lighting check writes `captures/runtime/ground-tints.png`. It shows
the same cobbles with white vertex colour on the left and blue on the
right, and compares that frame with the equivalent slot tint.
