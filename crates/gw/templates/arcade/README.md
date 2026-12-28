# Lumen

Run `cargo run` to fly. Click the next amber signal or steer with WASD, arrows or a stick. R starts over. Escape closes the window.

Edit the rules and observation in `src/main.rs` and the view in `src/art.rs`. The engine supplies the fixed-step window, input and rendering. `ENGINE.md` lists every engine call a small 2D game needs: the game trait, drawing, exact pixels and colours, and frames without a window. Read it before opening the engine's source. The path in Cargo.toml points to the gamewright checkout used to create this project. Adjust it if you move the engine. Commit the Cargo.lock produced on the first build to record resolved versions.

Run `cargo test` for the win condition, or `cargo run -- --check route.json` for a JSON trace. Append a directory to capture each frame as a PNG. `cargo run -- --shot shot.png 640 360` saves the opening frame at a size of your choice. Use a fresh folder for each run. A failed expectation includes the frame index, tick, JSON Pointer, expected value and observed value and exits with a failure code.

Each frame in route.json optionally clicks at logical coordinates within 1008 × 630, then sends an optional accept button and runs the specified number of ticks at 60 Hz. A stick pair defaults to zero for each frame. Pointer position persists. Expectations compare exact JSON values after those ticks. Add a frame with zero ticks to inspect an action before simulation advances.

For a real input trace, run `cargo run -- --record flight.json`. Use a new file. Exit with Escape so the program saves the trace. Run `cargo run -- --replay flight.json replay.png` to check every observed state and capture the first difference or final frame. Recording is opt-in and includes game-window keys, stick and pointer data. Keep traces private if you later add sensitive input. Recordings store up to 100,000 entries in memory and load files up to 64 MiB.

The gamewright CLI reads `gamewright.json` with `gw project .` and lists changed observations with `gw timeline flight.json /position/0 0 120`. Keep the manifest's observation descriptions and routes current when changing the game.
