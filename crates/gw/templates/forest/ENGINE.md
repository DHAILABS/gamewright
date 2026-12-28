# Change the adventure

Start with `cargo test`. Edit `src/game.rs` to change the capsule, step height, spell timing and targets. Positions are metres, Y points up and the starting camera faces negative Z. Physics advances 60 times a second. Keep the collision boxes and scenery in `src/grove.rs` aligned when moving a gate.

The renderer loads the fox animation graph from `fox.json`. Change its blend times or the spell and weather settings in `src/grove.rs`, then run `cargo run -- --check route.json frames`. The scenery, spells, controls and motion are all local to this project.

`src/main.rs` maps the same commands to scripted input and the desktop window. Each route segment holds its stick for a number of ticks. An accept edge casts once at the start. Expectations use JSON Pointers into the state from `Game::state`. Update `gamewright.json` when adding an observation. Run `gw project .` to list actions, source hashes and checked ticks without building the game.

For a clean camera recording use `cargo run -- --record movie --fps 24 --frames 288`. Use `cargo run -- --score bell.wav` for the matching 12 seconds of original stereo music and spell cues. The generated Cargo manifest points to the engine checkout used to create this project. Update its dependency paths if the checkout moves.
