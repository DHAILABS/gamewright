# Offline browser games

[Download The Tide Vault](media/tide-vault-web.zip) (290 KB). Extract the ZIP and open **The-Tide-Vault.html** in a browser with WebAssembly, WebGL 2 and gzip decompression through `DecompressionStream`. The file contains the entire game. No local server, Rust installation or internet connection is needed to play.

![The Tide Vault running in Chrome with three empty objective diamonds above the astrolabe](media/tide-vault-web.jpg)

Walk up to the three floating astrolabes, then walk through the raised gate. **Watch run** plays the route through the live game. **Play yourself** starts you back at the entrance.

| Action | Desktop | Touch |
|---|---|---|
| Move | WASD or up and down arrows | Slide on the left half |
| Look | Drag to look, left and right arrows to turn | Drag on the right half |
| Run | Hold Shift | Walk with the stick |
| Pause or resume | Escape or pause button | Pause button, then Resume |
| Restart | R | Pause, then Restart |
| Sound | Speaker button | Speaker button |

## Make a game

From the repository or extracted SDK root, use a current Rust toolchain. Building requires the WebAssembly target and Cargo dependencies. These commands create a separate project, inspect it, run a fixed input test and export one HTML file.

```sh
rustup target add wasm32-unknown-unknown
cargo run --locked -- new --web beacons
cargo run --locked -- project beacons
cargo run --locked --manifest-path beacons/Cargo.toml -- --check beacons/route.json
cargo run --locked -- web beacons/Cargo.toml beacons.html
```

Open `beacons.html`. The test walks forward, right and forward again to light the three beacons. To try a rule change, double the walking speed in `beacons/src/lib.rs`. Run the check to see which expectation fails, halve the nonzero tick counts in `beacons/route.json` and check again. Each tick represents 1/60 second.

Use a fresh filename for each export. With `gw` on your path the command is `gw web beacons/Cargo.toml second.html`. The CLI runs Cargo with `--locked --release`, checks the WebAssembly imports and exported symbols, then emits JSON with the output path, size and SHA-256. Build trusted source. Cargo build scripts and procedural macros execute on the build machine. The starter retains local paths to Gamewright in its manifest.

## Port a game

The [web crate](../crates/web/src/lib.rs) owns the browser interface. The [vault host](../crates/web/examples/tide.rs) shares the native [movement and replay](../tools/world-viewer/examples/tide/play.rs), [scenery](../tools/world-viewer/examples/tide/scenery.rs), [level plan](../tools/world-viewer/examples/tide/vault.json) and imported GLB. A game using desktop windows, the native renderer, audio devices or filesystem calls needs an adapter for those parts.

1. Build a `cdylib` for `wasm32-unknown-unknown`. Implement `gw_web::Game` and call `gw_web::export!(MyGame)` once. Embed assets with `include_bytes!` or `include_str!`. The module must have no host imports.
2. In `load`, pass triangle lists to `Scene::mesh`. Each vertex contains XYZ in metres followed by linear RGB. Save the handles. The host computes flat normals and uploads one vertex buffer. The budget is a million triangles.
3. In `update`, handle `restart`, apply motion and fill a fresh `Frame`. Forward is local negative Z, Y points up, look deltas and vertical field of view are radians. Manual input advances by at most 0.1 seconds per frame. Time stops on pause and resets on restart.
4. Supply a camera, draws, lights and optional effects. Surfaces are matte, stone, metal and glow. A horizontal mirror height enables a reflected view on stone floors. The renderer supports up to 4,096 draws, 32 point lights and 1,024 combined mote and burst origins per frame. Expose objectives in `task` and `progress`. Set `complete` to show the finish screen.
5. For a live walkthrough, set `REPLAY` and advance your simulation from `Input::time` while `replay` is true. The vault uses fixed 60 Hz ticks. Set `detail` to the state you want to compare. `Player::tick` runs the same code in native tests.

The web host currently covers triangle-based 3D games with a compact HUD, synthesized chimes and local input. Native material graphs, skinned animation, arbitrary audio mixes, persistent saves and multiplayer transports still need browser implementations.

## Repeat the checks

Use an unused output filename and install the target above. Run these commands at the repository root with Node, Chrome and a native graphics adapter available.

```sh
cargo test --locked --manifest-path crates/web/Cargo.toml --all-targets
cargo run --locked -- web crates/web/Cargo.toml vault.html --example tide
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example tide -- --frames 18 --fps 1 --trace native.jsonl
node tools/test_web.mjs vault.html native.jsonl
```

Set `CHROME` to a Chromium executable if needed. The [browser test](../tools/test_web.mjs) uses SwiftShader by default. On Linux, set `GW_WEB_GPU=1` to request OpenGL and check the adapter it reports. An optional third argument names an existing directory for desktop, portrait and finish screenshots. The native trace can be omitted for a browser-only run.

The test opens a fresh copy over `file://` with networking disabled. It compares a separate instance of the packaged module against all 18 native states. It then moves through the actual player, pauses, restarts, exercises simultaneous touch and cancellation, forces graphics loss and restoration, watches all three pickups through escape and starts again. Only the initial file request is allowed.

On 15 December 2026 Chrome 157 on Linux passed the checks on Radeon graphics and SwiftShader. Firefox 161 also completed the walkthrough and restarted. The native level still matched all five baseline screenshots. Both the checkout and the separately extracted SDK reproduced the native states. Repeated exports in each directory produced identical HTML. The two directories produced different WebAssembly hashes, so use the checksum for the specific build you distribute. The comparison between browser and native uses game state because the renderers differ. Browser touch was emulated. Physical phones and Safari remain untested.
