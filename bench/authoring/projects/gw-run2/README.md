# Lantern Run

Light every lantern, keep clear of the wardens and walk through the gate. A warden that passes a lit lantern douses it, and the gate closes again until it is relit.

| Command | Does |
|---|---|
| `./play [LEVEL.json]` | Opens the game in a window at 60 ticks per second. Arrow keys or WASD move, Space dashes, R restarts, Escape quits. |
| `./check SCRIPT.json OUT.json [LEVEL.json]` | Plays an input script with no window and writes what it observed. |
| `./shot SCRIPT.json OUT.png [LEVEL.json]` | Plays the script the same way and writes a picture of the game after the last observed tick, at 2 pixels per unit: 640 × 360 for a 320 × 180 arena. Append a width and height for another size. |

Without a level argument all three play `level.json` in this folder. They go through `./run`, which builds the release binary when `Cargo.toml` or `src/` is newer than it, tells it where `level.json` is and starts it. `check` needs no GPU. `shot` needs a GPU or a software Vulkan driver, but no display server.

## Where things are

- `level.json` is the default level. `src/rules.rs` describes the format in `Level`.
- `src/rules.rs` holds the whole game: `Level`, `World` and `World::tick`. It uses plain `f64` and no engine types. The numbered comments in `tick` follow the order of the rules: cooldown and dash, player, wardens, lanterns light, wardens douse, caught, gate.
- `src/script.rs` reads a level and an input script and plays them. `Script::run` returns the observations and the final world.
- `src/art.rs` draws a `World`. The arena is fitted whole into the frame and every rectangle is snapped to whole pixels, so a `shot` holds exactly the listed colours. The HUD text stays inside the bottom-left 120 × 8 units and says `DASH` while a dash is ready.
- `src/main.rs` implements the engine's `Game` trait for `World` and reads the command line.
- `ENGINE.md` lists the engine calls used here. The path in `Cargo.toml` points to the gamewright checkout.

## Levels

```json
{"arena": [320, 180], "start": [20, 90], "lives": 3,
 "walls": [[100, 0, 10, 110]], "lanterns": [[60, 30]],
 "wardens": [{"a": [250, 20], "b": [250, 120], "speed": 1.0}],
 "gate": [300, 10, 14, 30]}
```

Rectangles are `[x, y, w, h]` from the top-left corner, and y grows downward. A level has any number of walls, lanterns and wardens. A warden starts at `a` heading for `b`, moves `speed` units per tick along each axis and turns round when it stands on its target.

## Input scripts

```json
{"inputs": [{"from": 1, "to": 12, "keys": ["right", "dash"]}], "observe": [0, 12, 25]}
```

Ticks count from 1. An entry holds its keys during ticks `from` to `to` inclusive, and overlapping entries hold all their keys. Keys are `left`, `right`, `up`, `down` and `dash`. `observe` lists ticks in rising order, and tick 0 is the starting state. `example2/` holds a script and the observations it must give on two levels. `example1/` is older: its observations have one `warden` and no `lanterns` or `dash_ready`.

## Checks

`cargo test` runs the rule tests, both worked examples and `route.json`. `route.json` is a scenario in the engine's own format, which `gamewright.json` names so that `gw project .` can list it. It only lets time pass, because that format has no held keys. `cargo run -- --check route.json` replays it and prints a JSON report.

Keep the observation descriptions in `gamewright.json` current when the game changes.
