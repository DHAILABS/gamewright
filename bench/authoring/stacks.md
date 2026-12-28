# Stack paragraphs

Each session got `brief.md` followed by one of these. The folder names were the only other difference.

## Plain Rust

Rust (cargo is installed via rustup) with general-purpose crates from crates.io. No game engine and no game framework: not Bevy, macroquad, ggez, Fyrox, comfy, or anything else that calls itself a game engine or game framework. Windowing, input, drawing and encoding crates are fine (for example winit, softbuffer, minifb, pixels, wgpu, tiny-skia, png, image, serde). You may download crates. Do not read the engine checkout or any game engine's source for this task. Do not use sudo and do not install system packages.

## Godot

Godot 4.8 (release candidate) is installed. Build the game as a Godot project with GDScript. `./check`, `./shot` and `./play` are small wrapper scripts that start Godot on the project. Godot's `--headless` flag runs it with no display server; always use it while you work, except in `./play`. You may read Godot's own documentation and class reference (the binary can print it, and the online docs are fine). Do not read the engine checkout for this task. Do not use sudo and do not install system packages.

## gamewright

gamewright is a Rust game engine checked out on this machine. Create the project by running `cargo run -- new PROJECT` from that checkout. That scaffolds a small playable 2D starter with its own Cargo workspace and a README; then cd into the new project and stay there. Build Lantern Run by changing that starter, and use the engine for the fixed-step window, input, drawing and offscreen frames wherever it fits. You may read the engine checkout for reference (start with the generated README, then the top README, the "Starter projects" section of docs/ENGINE-CHECKS.md, and tools/world-viewer/src/arcade*), but never change anything inside it, do not read its `bench/` or `target/` folders, and do not run its check harness. General-purpose crates from crates.io are fine too. Do not use sudo and do not install system packages.

## gamewright, from the third run on

The first two gamewright sessions got the paragraph above. It sends the session into the engine's source, which the project's own `ENGINE.md` is meant to replace, so later sessions get this one:

gamewright is a Rust game engine checked out on this machine. Create the project by running `cargo run -- new PROJECT` from that checkout. That scaffolds a small playable 2D starter with its own Cargo workspace; then cd into the new project and stay there. Build Lantern Run by changing that starter, and use the engine for the fixed-step window, input, drawing and offscreen frames wherever it fits. Start with `ENGINE.md` and `README.md` in the new project: they are written to be all you need. You may read the engine checkout where they leave a question open, but never change anything inside it, do not read its `bench/` or `target/` folders, and do not run its check harness. General-purpose crates from crates.io are fine too. Do not use sudo and do not install system packages.
