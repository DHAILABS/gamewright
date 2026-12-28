# Two-way portals and Gaussian splats

[Play Solstice](https://gamewright.app/solstice.html) · [Watch the crossing](https://gamewright.app/media/solstice.mp4) · [Game and capture guide](SOLSTICE.md)

![The hanging garden visible from the winter valley](media/solstice-portal.jpg)

## Portals

[gw-spatial](../crates/spatial/src/lib.rs) is the small Rust library used by both the native and WebAssembly builds. A `Portal` links two rigid coordinate frames. Local XY spans each disk and local +Z points in the direction of travel. The frames are traversal frames, so equal orientations mean you walk straight through.

1. Build the link with `Portal::new` using positions, unit quaternions and a positive aperture radius.
2. Transform the camera with `portal.view_projection(view_projection)`. The exit position of any point in the entrance frame projects to exactly the same pixel. Transform vectors with `portal.map().transform_vector3(...)` and points with `transform_point3`.
3. Draw the destination into a separate color and depth pair. Discard the negative half-space of `portal.clip_plane()`. A wall between the virtual camera and the exit must stay invisible.
4. For each camera ray, intersect the entry disk. Select the destination pixel only inside the opening and only when the plane is closer than the foreground. The reverse view uses the other world's depth buffer. Solstice adds a refractive luminous edge.
5. Use `crossed(start, end, margin)` to sweep against the disk and `reverse()` for the opposite mapping. A point already on the plane does not trigger a second crossing. For a character, inset the aperture with a body margin.

The [Solstice host](../games/solstice/world.wgsl) uses a single two-way link, with a rotated exit at another location. The simulation keeps one continuous route coordinate. The second world and the traveler are transformed into exit coordinates for drawing. This keeps the tracking camera continuous while the character is on the other side of the plane. The example handles the aperture and both directions explicitly. Additional links need separate host scheduling, culling and targets, which `Panes` below does for upright openings into places that stand still. There is no nested portal recursion or physics transfer for arbitrary rigid bodies.

## Gaussian splats

The [data library](../crates/spatial/src/splat.rs) accepts oriented Gaussians with three positive standard deviations, center position, unit rotation, linear RGB and opacity. Two interchange readers are included.

| Reader | Data |
| --- | --- |
| `load_splat` | [32-byte records](https://github.com/antimatter15/splat/blob/main/convert.py) with little-endian float positions and scales, sRGB and alpha bytes and a quantized WXYZ quaternion |
| `load_ply` | [Graphdeco-style PLY](https://github.com/graphdeco-inria/gaussian-splatting/blob/main/scene/gaussian_model.py) with a single binary little-endian float32 vertex table, named fields, logarithmic scales, logit opacity, WXYZ quaternion and constant spherical harmonic color |

The PLY reader honors property order, skips additional float properties and uses only the DC color term. View-dependent higher harmonics, ordinary mesh PLY, ASCII, compressed formats and reconstruction from photographs are outside this implementation. The readers limit each asset to two million records. The preview tool also caps input at 512 MiB. Those are input limits, not real-time performance targets.

`Projected::update` culls against the frustum and an optional clip plane. For each remaining Gaussian it maps the three rotated axes through the perspective Jacobian, filters the projected covariance over half a pixel and computes a two-axis ellipse. Instances sort from far to near by center depth. [SplatPass](../tools/world-viewer/src/splats.rs) uploads 48 bytes per visible point and draws six vertices per instance. The [shader](../crates/spatial/src/splat.wgsl) evaluates the Gaussian within three standard deviations, blends premultiplied color and tests the opaque depth buffer without writing it.

The projection and sort run on the CPU. Large scans can be costly. Intersecting translucent ellipsoids can change order as the camera moves. The depth and portal tests use the center of each splat. Solstice uses 22,152 procedurally authored splats for the flowering canopies and ordinary mesh geometry for the trees' trunks and limbs.

## A place as a cloud, seen through a portal

A game shows the place behind a portal before anybody steps in. Three parts do it, and none of them knows a game's files.

**The clouds are made once, when the game's data is built.** `portal-clouds` sends rays from each opening into the place behind it and lays splats where they land: models, painted ground, terrain with the pictures of its materials, and water, with the colour they have under that place's own lamps, sun, sky, glow and fog. A flat, evenly coloured surface becomes one large splat, an edge gets small ones, and what is far away gets larger ones. It runs on the processor and needs no graphics card.

```sh
cargo build --release --locked --manifest-path tools/world-viewer/Cargo.toml --bin portal-clouds
tools/world-viewer/target/release/portal-clouds portals-list.json FOLDER
# One picture without a graphics card, from 5.5 m before the portal:
tools/world-viewer/target/release/portal-clouds portals-list.json FOLDER --picture gate --save gate.png
```

```json
{
  "places": [ { "plan": "valley/plan.json" }, { "plan": "garden/plan.json", "hidden": ["gate.shut"] } ],
  "portals": [ {
    "id": "gate", "at": [12, 0, -4], "yaw": 90, "reach": 1.6,
    "to": { "place": 1, "at": [3, 0, 8], "yaw": 180 }
  } ]
}
```

- Portals stand in the first place. `at` is the foot of the opening on the floor: east, up and south in metres. With two numbers the height is that of a marker there, or the ground's. `yaw` is where the front looks, in degrees clockwise from north, which is the way one comes out.
- The frame that stands exactly at `at` is measured. `opening` with `width`, `height`, `sill` and `corner` overrules it. Without either, a disk with the radius `reach` is taken. `only_framed` leaves out a portal that has no frame. `dark` shows nothing behind it.
- `behind` in `to` is for an end where nothing stands: the view is taken so many metres behind the point, or from the wall there.
- A place with terrain needs `ground` (its ground file) and `travel` (`id`, `step_mm`, `wade_mm`, `wade_permille`). `hidden` names markers whose models are not seen.
- FOLDER gets one `.splat` for each portal side and `portals.json`. Run again, only the clouds of what changed are made anew: each keeps a number for all that stands in the box its rays lie in.
- `--finest` is the smallest splat in degrees, `--far` how far one sees, `--most` the largest number of splats in a cloud. A splat is 32 bytes.

Not in a cloud: models with bones, scattered plants, particles and shine on wet or metal surfaces. The far frame and what is behind it are left out too. Another portal seen in the far place shows whatever plate stands in it, never a view of its own. `desktop::cloud::Sampler` is the same thing as a library, for a game that has a `Place` open.

**The game shows them** with [Panes](../tools/world-viewer/src/panes.rs), which `Landscape` has as `panes`:

```rust
let views: Views = serde_json::from_slice(&std::fs::read(folder.join("portals.json"))?)?;
landscape.panes.set(views.views.clone());
// On a thread of the game's own, for what is near:
let cloud = Arc::new(view.cloud(&std::fs::read(folder.join(file))?)?);
landscape.panes.show(index, Some(cloud));  // None takes it back
landscape.panes.shut(index, true);         // a shut one shows what stands in the scene
```

A pane is drawn into a picture of its own, as large as the opening on the screen, so the scene may have any number of samples a pixel. It is cut by the opening's shape, has the opening's depth and stands just before any plate in the frame. The plate is therefore what one sees until the view has faded in. All panes share one pipeline and one is sorted in a frame, so many portals cost what one does. Beyond 25 m a pane keeps its last picture. The splats are summed up with their cover, and the small gaps between them on one surface are filled from around them, not with the background. The edge shimmers in the colour of the plate. An opening is seen and gone through from both sides, and one always comes out of the other end's front. `View::portal` is the `Portal` for somebody at a given point, for the crossing itself. `Opening` and `upright` in gw-spatial are the shape and the frame of an upright opening.

## Try it

```sh
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --bin splat --example solstice
bin=tools/world-viewer/target/debug
"$bin/examples/solstice" --dest captures/passage --shots 24.6,33.8,35.4,37.5,42 \
    --export-grove captures/passage/grove.splat
"$bin/examples/solstice" --dest captures/reverse --shots 36,36.6,37.5 --look-back
"$bin/splat" captures/passage/grove.splat --yaw 43 --zoom 2 --save captures/passage/blossoms.png
# For an external reconstruction, use the same command with its .ply path.
cargo test --locked -p gw-spatial
cargo test --locked --manifest-path games/solstice/Cargo.toml --lib
```

The gallery visitor sees the whole game. The separate `splat` command isolates the cloud, centers a camera on its bounds and renders against a dark background. Use `--yaw` in degrees, `--zoom` and `--flip-y` to adjust the view.

## Ice seal

![The ice seal cracking, slumping and leaving a pool](media/solstice-melt.jpg)

Ember heats the seal from the impact point. A world-space noise field draws fissures and staggers the glowing edge. The vertex function lowers and bends spires in both the shadow and color passes. A matching discard test removes spent sections. Depth-faded steam, falling drops, small splashes and a puddle complete the effect. The collision barrier stays closed for 2.76 seconds from impact. Melting is a timed visual effect with a gameplay event. It does not model conservation of mass or fluid flow.
