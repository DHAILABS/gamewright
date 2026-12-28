# Lantern Run

Light every lantern, keep clear of the wardens and leave through the gate. Wardens douse the lanterns they pass, and the gate closes again when one goes dark. Built on the gamewright arcade host: the engine supplies the fixed-step window, input, drawing and offscreen frames.

## Run

- `./play [LEVEL.json]` opens the window at 60 ticks per second. Arrows or WASD move, Space dashes, R restarts, Escape quits.
- `./check SCRIPT.json OUT.json [LEVEL.json]` runs an input script with no window or GPU and writes one observation per tick listed in `observe`.
- `./shot SCRIPT.json OUT.png [LEVEL.json]` runs the same script and writes a PNG of the game after the last observed tick at 2 pixels per unit, which is 640 × 360 for a 320 × 180 arena. It draws offscreen and needs no display server.

Without a level argument all three load `level.json` from the project root. They go through `tools/run`, which rebuilds `target/release/lantern-run` when a file under `src/` or `Cargo.toml` is newer than the binary. `example1/` and `example2/` hold worked scripts, a second level and their expected observations.

## Layout

- `level.json` is the default level: arena, start, lives, walls, lanterns, wardens and gate.
- `src/level.rs` reads a level file.
- `src/sim.rs` holds the rules: one `World::step` per tick, and unit tests. It has no engine types.
- `src/script.rs` reads input scripts and produces observations.
- `src/art.rs` draws the picture. The window and `./shot` call the same `draw`, each with a `View` that fits the level's arena to its frame.
- `src/main.rs` joins the game to the engine's `Game` trait and the command line.

The path in Cargo.toml points to the gamewright checkout used to create this project. Adjust it if you move the engine.

## Checks

- `cargo test` runs the rule tests, the worked examples and the winning route in `route.json`.
- `python3 tools/verify.py [COUNT] [SEED]` compares `./check` and `./shot` with a second implementation of the rules in Python: the worked examples, a winning and a losing route, and COUNT random scripts, most on random levels. Every shot pixel outside the HUD box must match. Scratch files go to `out/verify/`.
- `cargo run --release -- --check route.json out/frames` replays the engine scenario on the default level and saves a frame per step as the window would draw it. Run it from the project root and use a fresh folder for each run.
- `cargo run --release -- --record trace.json` records a played session, and `--replay trace.json final.png` checks it. Recording opens a window.

`gamewright.json` describes the controls, observations and cases for the gamewright CLI. Keep it current when the game changes.
