# Lantern Run

Light every lantern, keep clear of the wardens, then leave through the gate. Wardens douse the lanterns they pass, and the gate closes again while one is dark. Built on the gamewright engine (`world_viewer::arcade`); `ENGINE.md` is the engine reference.

- `./play [LEVEL.json]` opens the window at 60 ticks a second. Arrow keys or WASD move, Space dashes, R restarts, Escape quits.
- `./check SCRIPT.json OUT.json [LEVEL.json]` replays an input script with no window and writes one observation per observed tick.
- `./shot SCRIPT.json OUT.png [LEVEL.json]` replays a script and saves a picture of the state after its last observed tick, at 2 pixels per unit: 640 × 360 for a 320 × 180 arena. It needs a GPU or a software Vulkan driver but no display server.

Without a level argument all three load `level.json` from the project root. They go through `lantern-run.sh`, which builds `target/release/lantern-run` when a source file is newer and then runs it. `example1/` and `example2/` hold worked scripts, levels and expected observations.

## Source

- `src/level.rs` is the level file format.
- `src/rules.rs` is the whole game: `World::tick` over a `Level`. It uses `f64` and no engine types.
- `src/script.rs` reads a script, replays it and writes observations.
- `src/view.rs` draws a `World` with the engine's overlay. The window and `shot` share it.
- `src/main.rs` is the command line and the engine's `Game` trait: keys in, `World::tick`, `view::draw`.

`cargo test --release` runs the rules tests, the worked examples on both levels, a hand-planned winning route and picture tests that render offscreen.

## Choices where the rules were silent

- The player may touch the arena's edge: it is inside while its whole square is, edges included.
- Losing the last life still returns the player to the start before the state becomes `lost`.
- The tick on which the game is won or lost counts toward `time`.
- Overlapping several wardens in one tick costs one life.
- A level with no lanterns has its gate open from the start.
- `shot` sizes the picture to the level's arena at 2 pixels per unit, so only a 320 × 180 arena gives 640 × 360.
- `shot` on a script that observes nothing shows the state after the last input tick.
- Unknown key names in a script are ignored. Observed ticks that are not in rising order are still answered in the order listed.
- Fractional positions are drawn snapped to the nearest pixel.
- The HUD also says `DASH` while a dash is ready. A line too long for its box is set in a smaller font.
