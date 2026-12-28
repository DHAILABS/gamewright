# __NAME__

This __TEMPLATE__ project starts in `src/main.rs`. Run `gw check` to test the route, `gw run` to play, `gw profile` to capture checkpoints and `gw export` for a native player. Use `gw run -- --save-input test.json` and exit with Escape to record a new route. Replay it with `cargo run -- --check test.json`. See [the API guide](API.md) or try `gw api pick`.

On a second machine, install the engine and run `gw bind` before invoking Cargo directly. Keep the project files including Cargo.lock. The local .gw directory is disposable.
