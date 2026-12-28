# Desktop validation, accessible controls and room lighting

![The twin gates under four lighting conditions](media/room-lighting.jpg)

Across the top, compare direct light alone with light bounced from the two gates. Below, the polished stone reflects the visible gates. The fourth view turns the camera away from the orange gate. These are frames from the same example at 1280 × 800 on Vulkan.

## Loading without freezing the window

Use `desktop::run` or `desktop::run_args` for a `Demo`, or `desktop::play` for a fixed-step `Game`. The [desktop shell](../tools/world-viewer/src/desktop.rs) runs loading and prewarming on a worker while the window answers events and displays an animated waiting screen. The demo, or both the game and its view, must be `Send + 'static`.

Keep `load` for scripted runs. To report live progress, override `Demo::load_with_progress` and pass its handle to the same loading code. For `desktop::Game`, the hook returns `Result<Self::View>`. A step clears the previous counts. Leave the total unset for a moving band, or call `p.total(n)` before a loop and `p.advance(1)` after each item. The screen animates automatically, even within a long step.

```rust
fn load_with_progress(
    r: &mut Renderer, quality: Quality, p: &world_viewer::waiting::Progress,
) -> anyhow::Result<Self> {
    p.title("Opening the valley");
    p.step("Reading the map");
    let place = world_viewer::desktop::level::read_with_progress(
        std::path::Path::new("valley.plan.json"), true, Some(p),
    )?;
    let mut stage = LevelStage::new_with_progress(r, &place.level, quality, Some(p))?;
    stage.set_models_with_progress(r, &place.models, Some(p))?;
    stage.set_surfaces_with_progress(r, &place.surfaces, Some(p));
    stage.set_lighting(&place.lighting);
    stage.set_placed_effects_with_progress(r, &place.effects, Some(p));
    Ok(Self { stage })
}
```

### Games with their own winit loop

For a game with its own loop, keep the startup splash and the network job. When the network result arrives, split `attach` into resource construction and installation. Keep the window, controller and event handling in the app. Move the display and owned scene inputs into a `Job`. Include any expensive game preparation there too. In this sketch the game supplies the terrain inputs, scenery loader and camera.

```rust
use world_viewer::{landscape::Landscape, waiting::{Job, Progress}};

let progress = Progress::new();
progress.title("Opening the game");
progress.step("Building terrain");
self.loading = Some(Job::spawn(display, progress, move |d, p| {
    let mut terrain = Landscape::try_with_msaa_with_progress(
        &d.renderer, &vertices, &indices, &maps, msaa, Some(p),
    ).map_err(anyhow::Error::msg)?;
    p.step("Preparing the map");
    terrain.set_art(&d.renderer, &icons, &art);
    terrain.set_overview(&d.renderer, &overview);
    p.tick(d)?;
    p.step("Loading models");
    let scenery = load_scenery(&d.renderer, &world, p)?;
    if let Some(n) = Landscape::warmup_count(&d.renderer) {
        terrain.warm_frames_with_progress(d, feet, camera, n, Some(p));
    }
    Ok((terrain, scenery))
}));

// In about_to_wait, while loading
if let Some(job) = &self.loading {
    if let Some((display, result)) = job.poll() {
        self.loading = None;
        self.install_or_show_error(display, result);
        self.window.request_redraw();
    } else {
        event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(
            std::time::Instant::now() + std::time::Duration::from_millis(10),
        ));
    }
}
```

Keep servicing events, including close, and skip normal drawing and surface resize until handoff. The job presents automatically through long calls. Optional `p.tick(d)?` calls share its 100 ms limit. Warm frames use an offscreen target. For scenery, pass `Some(p)` to `Batch::painted_with_progress`, `Batch::place_with_progress` or `landscape::crowd::Rig::upload_with_progress`, or count model kinds in the game's own loop. Each helper starts a new step.

The closure takes `(&mut Display, &Progress)` and returns `anyhow::Result<T>`. Its captures and `T` must be `Send + 'static`. Build borrowed camera data inside the closure. Polling returns the display once, including on an error or unwinding panic. Restore normal event scheduling and install the result or show the error with the returned display.

## Test the desktop you have

Build from the checkout with `cargo build --locked --manifest-path games/kingdom/Cargo.toml --bin shattered-kingdom`. Unless `CARGO_TARGET_DIR` overrides it, the game is in `games/kingdom/target/debug`. Run from a normal desktop session in a writable directory. Use Python 3.11 or later. Pick one command for your host and a fresh output directory.

```sh
python -B tools/shattered_hardware.py games/kingdom/target/debug/shattered-kingdom.exe win-report --backend dx12 --physical
python3 -B tools/shattered_hardware.py games/kingdom/target/debug/shattered-kingdom mac-report --backend metal --physical
python3 -B tools/shattered_hardware.py games/kingdom/target/debug/shattered-kingdom linux-report --backend vulkan --physical
```

The [runner](../tools/shattered_hardware.py) hashes the executable, checks all 53 objectives, saves 31 one-minute images, exercises the market and the late river crossing at 1280 × 720 and presents three frames in a hidden native window. This checks surface creation and presentation. It does not test physical keyboard input or display pacing. It verifies the clocks, frame counts and adapter across the runs. The report identifies the OS, architecture, graphics API, adapter, device type and executable digest. Only run trusted binaries. Hashing identifies the binary you exercised and does not authenticate its publisher.

`--physical` records the operator's confirmation that the desktop is physical. It requires an integrated or discrete GPU report and rejects known virtual and software adapters. An adapter string alone cannot prove where a process ran. For just the compatibility exercise use `--quick`. It preserves the full route and shortens each timing segment to 61 frames. `--window` adds presentation without the physical claim. Older binaries without a device type can still generate compatibility reports.

### Evidence for the desktop builds

The [test reports](desktop-results.json) include executable digests and separate timings for each segment. The Linux build and hosted builds use revision `11aee45`.

Each build reached objective 53 at tick 53,991, produced 31 distinct images and presented three frames. Each hosted executable matched the SHA-256 of the game inside its native archive. The hosted builds also passed the 100-client party and installation rollback checks.

| Platform | Adapter | API | Test type |
|---|---|---|---|
| Linux x64 | AMD Radeon Graphics, Rembrandt | Vulkan | Physical desktop, full segments |
| Windows x64 | Microsoft Basic Render Driver | DX12 | Hosted software renderer, short segments |
| macOS arm64 | Apple Paravirtual device | Metal | Hosted virtual GPU, short segments |

Windows exposed a shutdown problem during these checks. The game had requested exit but the hidden window could still wait for another message. The [window loop](../tools/world-viewer/src/desktop/prepared.rs) now selects polling when exiting. The Windows test completed the window step in 20.7 seconds under a 90-second limit. No physical Windows GPU or Apple Silicon desktop was available for this run.

On the physical Linux desktop, the game presented three frames through Vulkan on integrated Radeon Graphics (RADV Rembrandt). At Low, 1280 × 720, the market segment measured 13.70 ms at p95 over 1,801 frames. The later river crossing measured 10.67 ms at p95 over 601 frames. These short offscreen samples exercise two parts of the game. See the [full route](SHATTERED.md#frame-time-and-terrain) for the packaged Alpha 3 measurements.

## Give a settings screen native controls

The [pause menu](../tools/native-ui/menu.ui.json) shows a checkbox, stepped volume slider and a status label. Run `cargo run --locked --manifest-path tools/native-ui/Cargo.toml --example menu`. Tab or Up and Down move between controls. Space toggles the focused checkbox. Left and Right move the slider. The example displays settings locally. Bind the changes to game preferences or the audio mixer in your host.

```json
{
  "type": "VBox", "id": "settings", "size": [480, 230],
  "children": [
    { "type": "Label", "id": "status", "live": true, "text": "Sound" },
    { "type": "Button", "id": "mute", "text": "Mute", "checked": false },
    { "type": "Meter", "id": "volume", "accessible_name": "Volume",
      "value": 65, "cap": 100, "step": 5, "custom_minimum": [320, 28] }
  ]
}
```

Use that object as the root in a [version 1 UI scene](UI-SCENE-RUNTIME.md). A button without `checked` retains its existing press and submit events. A meter without `step` stays read-only. For the interactive variants handle `Action::Changed` from `Scene::events`. The checkbox reports zero or one and a slider reports its snapped value. `set_checked` and `set_value` apply application state without echoing an event. Steps must be positive and no larger than the cap. The endpoints remain reachable even when the step does not divide the range evenly.

[AccessKit](../tools/native-ui/src/lib.rs) receives checkbox state, numeric ranges, individual selectable tabs, clipped bounds and polite updates for labels marked `live`. Focus and value requests go through the scene's visibility, enabled and modal checks. Bindings support mirrored directions. The Linux exercise drives the menu through a separate AT-SPI bus under Xvfb. It requires Python GI with Atspi 2, D-Bus, Xvfb and an available graphics driver.

```sh
cargo test --locked --manifest-path tools/native-ui/Cargo.toml
cargo build --locked --manifest-path tools/native-ui/Cargo.toml --example menu
/usr/bin/python3 -B tools/native-ui/check_atspi.py tools/native-ui/target/debug/examples/menu
```

The [Windows UI Automation test](../tools/native-ui/check_uia.ps1) launches the example and searches only within that process. Run it from Windows PowerShell after building the same example.

```powershell
./tools/native-ui/check_uia.ps1 -Binary ./tools/native-ui/target/debug/examples/menu.exe
```

Both the Linux AT-SPI client and Windows UI Automation client observed the initial value of 65, toggled Reduce motion, checked the returned state, changed the volume to 80 and quit. In a separate keyboard test, Tab, Space, Tab and Right enabled Reduce motion and advanced the volume to 70. The menu keeps a snapshot of its most recent layout for synchronous accessibility requests. Control actions still go through the event loop. Spoken output and usability require assessment with screen readers.

## Bake lighting for rooms

The [twin gates](../tools/world-viewer/examples/indirect.rs) use the hall triangles, small gold details and both luminous discs as the bake scene. Set screen-space strength to zero to see the contribution from the static geometry alone.

```sh
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example indirect -- --strength 0 --output hall.png
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example indirect -- --strength 0 --baked --output bounce.png
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example indirect -- --strength 0 --baked --reflect --output polished.png
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example indirect -- --strength 0 --baked --reflect --aim -7 --output pan.png
```

1. Build a [BakeScene](../tools/world-viewer/src/landscape/bake.rs) from non-degenerate triangles in the same coordinates as your probes. Supply linear diffuse reflectance and linear emission. Reuse its bounding volume hierarchy across captures.
2. Call `bake` on a worker with the probe centre, positive box half-extents and `Lighting`. The static solver checks visibility toward the sun and collects light from the sky and emissive surfaces. It supports zero through four secondary diffuse bounces with deterministic cosine-weighted sampling.
3. On the render thread call `landscape.set_baked_probe(slot, Some(capture))`. Slot zero corresponds to `surface.probe`. Slots one through seven correspond to the seven additional probes. Set `surface.indirect` and `surface.reflection` independently. Passing `None` clears the slot.
4. Rebuild affected probes when you change the static environment. Keep each box within one room to avoid carrying light through a wall.

Diffuse light uses six cosine-weighted lobes. Specular reflection uses a separate 12 × 12 octahedral HDR map per capture. The [shader](../tools/world-viewer/src/landscape.wgsl) projects the reflected ray onto the room box and samples from the centre toward that hit. This corrects parallax as the receiver moves. Adjacent samples are decoded before interpolation. Contributions fade at box boundaries and overlapping volumes blend. The renderer retains the original low-frequency lookup for ordinary spherical probes.

This is a coarse static approximation. The baker treats triangles as opaque and two-sided. Moving characters, moving lights, thin features and sharp mirror images need other techniques. Screen-space effects and planar water continue to have separate controls.

## Reflect visible objects in polished surfaces

Enable post-processing and set [Lens::reflection](../tools/world-viewer/src/lens.rs) to a `ScreenReflection`. The twin gates example restricts the effect to a thin box around the stone slabs.

```rust
use glam::{Vec3, vec3};
use world_viewer::lens::{Lens, ScreenReflection};

let lens = landscape.lens.get_or_insert_with(Lens::default);
lens.reflection = Some(ScreenReflection {
    center: vec3(0., 0.07, 2.8),
    half_size: vec3(6., 0.20, 3.25),
    normal: Some(Vec3::Y),
    reach: 14.,
    strength: 0.9,
    roughness: 0.13,
});
```

The pass reconstructs normals from visible depth. `normal` limits receivers to within 30 degrees of the chosen axis. Set it to `None` for all orientations. The pass traces up to `reach` metres, refines intersections and fades near screen and box edges. Roughness widens a five-sample filter and reduces intensity. A missed trace keeps the existing shaded colour including any baked reflection. Foreground silhouettes, disoccluded areas and transparent surfaces can limit accuracy. The current API supports one receiver box per lens. Add `reflection: None` to exhaustive `Lens` initializers or use `..Default::default()`.

### Measurements

On the local integrated Radeon the [example](../tools/world-viewer/examples/indirect.rs) measured the following medians over 60 frames after warmup at 1280 × 800. The screen-space diffuse strength was zero throughout. Each bake includes building the spatial index and both room captures.

| View | Frame median | One-time bake |
|---|---:|---:|
| Direct | 6.11 ms | — |
| Baked room lighting | 9.13 ms | 186.98 ms |
| Baked lighting and polished floor | 11.21 ms | 182.83 ms |
| Panned view with both effects | 10.21 ms | 181.79 ms |

On Linux, all 26 default lighting tests, 23 UI scene tests, 158 renderer library tests and two native accessibility tests passed. The opt-in cases also passed, including a wind test with three generated trees, lighting measurements at two resolutions, a particle stress test and UI timing. The [engine checks](ENGINE-CHECKS.md) exercise both new reflection paths on Vulkan and OpenGL. The visual comparison matched all 39 lighting captures and the inventory panel byte for byte across two runs.

The [renderer checks](../tools/world-viewer/tests/lighting.rs) exercise an emitter present only in the bake. Separate checks compare a reflective floor against its original pixels after changing the normal filter, moving the receiver out of range or specifying a non-finite reach.
