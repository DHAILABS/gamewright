# Engine reference for this project

Everything a small 2D game needs from gamewright is on this page. You should not need to read the engine's source. The crate is `world_viewer`; `glam`, `image`, `winit`, `serde_json` and `anyhow` are already dependencies.

## The game trait

```rust
use world_viewer::arcade::{self, Action, Game, Input};
use world_viewer::overlay::Overlay;

impl Game for MyGame {
    fn images(&self) -> Vec<image::RgbaImage> { vec![] } // sprite layers for ui.icon, or none
    fn action(&mut self, action: Action) {}              // one call per key press, button or click
    fn step(&mut self, input: &Input) {}                 // one fixed tick
    fn draw(&self, ui: &mut Overlay) {}                  // the whole picture, back to front
}
```

- `arcade::run(title, hz, game)` opens the window and calls `step` exactly `hz` times a second. Escape closes it. It needs a display, so never call it in a check.
- `step` and `draw` are plain methods. A check, a test or a script runner can call `step` in a loop with no window and no GPU. Keep the rules free of engine types and they run anywhere.
- `Action::Key(KeyCode)` arrives once when a key goes down. `Action::Button(Command::Accept)` is the controller's accept button. `Action::Click(MouseButton, Vec2)` carries a design-space point.
- `Input::held(KeyCode)` is true while a key is down. `Input::direction()` joins WASD, the arrows and the left stick into a `Vec2` with down as positive y; a diagonal has length 1. `Input::stick` and `Input::pointer` are public. Build an `Input` for a scripted run with `Input::holding([KeyCode::ArrowRight])`.
- `KeyCode` is `winit::keyboard::KeyCode`: `ArrowLeft`, `KeyA`, `Space`, `KeyR`, `Escape`.

## Drawing

`draw` paints with an `Overlay`. Later calls cover earlier ones.

| Call | Draws |
|---|---|
| `ui.rect(top_left, size, color, alpha)` | a filled rectangle |
| `ui.quad([p0, p1, p2, p3], color, alpha)` | any four-cornered shape |
| `ui.line(a, b, width, color, alpha)` | a stroke |
| `ui.diamond(centre, radius, color)` | a marker |
| `ui.gradient(top_left, size, [[r, g, b, a]; 4])` | a rectangle with a colour per corner |
| `ui.text(top_left, "text", color)` | text in the 19-unit body font |
| `ui.label(top_left, "text", &FONT, color)` | text in a font of your own size |
| `ui.icon(top_left, size, layer)` | image number `layer` from `images()` |

**Coordinates.** Points are `glam::Vec2` in design units: the picture is 1008 × 630 with (0, 0) at the top left and y growing downward. The engine fits that picture into the frame, keeping its shape and centring it, so a frame of another shape has bars at two sides. To draw at exact frame pixels instead:

- `ui.frame()` is the frame's size in pixels, `[width, height]`.
- `ui.pixel(vec2(x, y))` is the design point of frame pixel (x, y), counted from the frame's top-left corner.
- `ui.pixel_size()` is the length of one frame pixel in design units.

So a game with its own units at 2 pixels per unit draws a unit rectangle `[x, y, w, h]` as `ui.rect(ui.pixel(vec2(x, y) * 2.), vec2(w, h) * 2. * ui.pixel_size(), color, 1.)`. Rectangles whose corners fall on whole pixels come out with exact edges and exact colours.

**Colours.** A colour is `[f32; 3]` in linear light, and the frame stores sRGB. For a colour given as hex, use `world_viewer::overlay::srgb(0xF2C14E)`: the saved PNG then holds exactly that value. `alpha` is 0 to 1.

**Text.** A font is a static: `static SMALL: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 12.));` with `use world_viewer::font::{FONT, Type}`. The number is the line height in design units, so multiply a height in pixels by `ui.pixel_size()` only when you build the font for a known frame. `SMALL.width("text")` measures a string. Text is placed by the left end of its baseline and snaps to whole design units: letters rise about 0.8 of the line height above the point you give and hang about 0.2 below it.

## A frame without a window

```rust
let picture: image::RgbaImage = arcade::frame(&game, [640, 360])?;
picture.save("out.png")?;
```

`arcade::frame` draws `game.draw` offscreen at that size in pixels and returns it. It needs a GPU or a software Vulkan driver but no display server, so it works with `DISPLAY` and `WAYLAND_DISPLAY` unset. It draws the same picture as the window.

## Checks the starter already has

- `cargo run -- --check route.json [DIR]` replays a scenario: each frame may click, press accept, set the stick, run some ticks and compare observations by JSON Pointer. With a directory it saves a PNG per frame.
- `cargo run -- --shot OUT.png [WIDTH HEIGHT]` saves the opening frame.
- `cargo run -- --record FILE.json` and `--replay FILE.json [OUT.png]` record and verify a played session. Recording opens a window.
- `cargo test` runs the route as a test.

A scenario is the engine's own format. If you are given a different script format, read it yourself and drive `step` directly: that is a few lines and needs nothing from the engine.

## Numbers

The engine draws in `f32` (`glam::Vec2`). That is the wrong place to keep a game's rules if someone will compare its numbers with a reference: keep positions and timers in `f64` or integers in your own types, and convert to `f32` only inside `draw`.

When a check compares your output with expected numbers, compare within the tolerance it states. Matching a reference to the last decimal is rarely asked for and costs time. If you do need it, note that `serde_json` reads and writes long decimals one step off unless its `float_roundtrip` feature is on: `serde_json = { version = "1", features = ["float_roundtrip"] }`.

## The files you may delete

Only `Cargo.toml` and `src/` are needed to build and run. The rest is bookkeeping for the engine's own tools, and a game that has no use for it can drop it:

- `gamewright.json` describes the project for `gw project .`: its name, tick rate, source files, actions, observations and scenario files. Nothing reads it at run time. If you keep it, every file it lists must exist, and every path a scenario expects must start with a listed observation.
- `route.json` is the scenario that `--check` and `cargo test` replay. A scenario can click, press accept and set the stick. It cannot hold keys, so a game played with keys needs its own script format or its own tests.
- The `--check`, `--record` and `--replay` branches in `src/main.rs`, and the test at its end, exist for those two files. Remove them together with the files, or keep all of it.

## Sound and saves

Neither is needed for a small game, and the starter uses neither. To add them, put `gw-audio` and `gamewright` in Cargo.toml with the same engine path as `world-viewer` (`crates/audio` and `crates/gamewright`). `gw_audio::Output` opens the sound device, `Clip::load` reads a WAV and `output.mixer().play(Bus::Effects, &clip, 1.)` plays it. `gamewright::save` writes saves that survive an interrupted write. `games/kingdom` in the engine uses both in a complete game.
