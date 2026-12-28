# Gamewright

**A game engine for people who build with AI assistants.** You describe what you want, your assistant writes the game, and Gamewright gives it what it needs to check its own work: pictures of any moment, replays that run the same way every time, and errors that say what to fix.

[gamewright.app](https://gamewright.app/) · [Demos](https://gamewright.app/#demos) · [Licence](LICENSE.md)

![Beacon Pass, a tower defence game made with Gamewright](docs/media/beacon-pass.jpg)

Games are written in Rust, with data files for levels, materials and animation. Everything runs on your own computer. There is no account and no server of ours in between.

When we started making [Edda](https://eddagodsplay.com), our online game, we worked with AI assistants every day. We discovered that we wanted an engine native to AI-assisted development, so we made Gamewright. Edda runs on it.

## Get it

You need [Rust](https://rustup.rs) 1.95 or newer, [Python](https://www.python.org/downloads/) 3.12 or newer and a graphics card with Vulkan, Metal or Direct3D 12.

- **Linux:** a C linker, `pkg-config` and the PulseAudio development files. On Ubuntu or Debian: `sudo apt install build-essential pkg-config libpulse-dev`.
- **macOS:** the Xcode command line tools, `xcode-select --install`.
- **Windows:** the Visual Studio C++ build tools, and Developer Mode switched on so that `gw` can create links.

Then clone the repository, or download [the ZIP](https://gamewright.app/) and unpack it. Both hold the same files, for every system.

```sh
git clone https://github.com/DHAILABS/gamewright
cd gamewright
cargo run --locked -p gw -- install
gw doctor
```

`install` puts the `gw` command in your Cargo folder and builds the model builder, which takes about five minutes. `doctor` tells you if something is missing.

## Your first game

```sh
gw new --tower-defense pass
cd pass
gw run
```

You're playing. Click a marked pad to build a tower and press Space to send the next wave. The first build takes a few minutes, because Cargo compiles the engine. After that only your own changes are compiled.

Now let your assistant loose on it. Open the `pass` folder in Claude Code, Codex or whichever you use, and ask for something: *"Add a tower that slows enemies down."* The project tells the assistant how it is built. These are the commands it will use:

| Command | What it does |
| --- | --- |
| `gw check` | Plays the recorded routes without a window and says whether the game still works |
| `gw record shots` | Saves pictures from the routes, so the assistant can see what it made |
| `gw api camera` | Searches the engine's guide |
| `gw mcp --stage` | Lets an assistant build models, and step, inspect and rewind the game, over MCP |
| `gw model build chest.py` | Builds a 3D model from a short script |
| `gw export` | Packs the game for your own system |

## Other starting points

| Command | You get |
| --- | --- |
| `gw new lumen` | A small 2D game |
| `gw new --3d grove` | A forest with a fox to follow |
| `gw new --empty-3d`, `--top-down`, `--isometric`, `--third-person` | An almost empty 3D game with the camera you want |
| `gw new --gameplay vault` | A physics toy you can pause and rewind |
| `gw new --windmill harbor` | An animated model, lighting and sound |
| `gw new --world village` | Quests, patrols and conversations in data files |
| `gw new --web beacons` | A game that exports to one HTML file |
| `gw new --android terrace` | An Android app |

Each needs a folder name at the end, as in `gw new --isometric mygame`.

## Models

[Meshwright](meshwright/README.md) comes with Gamewright. Your assistant describes a chest, a tree, a house or an animated creature in a short Python script, and Meshwright builds it, checks it and shows pictures of it from several sides.

```sh
gw model guide                 # how to write a script
gw model build chest.py        # writes the model and its pictures to out/chest
gw model library search barrel
```

`gw mcp` offers the same tools to your assistant. Your own models are kept in `~/.gamewright/models/library`, or in a `library` folder in your project. Nothing is sent anywhere.

## The opening page

A new desktop project shows "Made with Gamewright" for 2.4 seconds when its window opens. Any key skips it. We'd be glad if you keep it, but you don't have to. It's this line in `src/main.rs`:

```rust
world_viewer::opening_page();
```

Delete the line and the game opens straight away. In a `--world` project the line says `gw_play::opening_page()`.

## What's in the engine

- **Drawing:** physically based materials, sun and local lights, shadows, fog, water, weather, particles, decals and large landscapes. [Materials](docs/SURFACES.md), [effects](docs/VFX.md), [levels and landscapes](docs/LEVELS.md)
- **Characters:** skinned models, blending, foot placement and faces. [Animation](docs/ANIMATION.md)
- **Play:** physics in 2D and 3D, path finding, saved games, input and controllers. [Runtime](docs/RUNTIME.md)
- **Sound:** positioned sources, reverb and music. [Audio](crates/audio/README.md)
- **Screens and menus:** layout, text in many scripts, keyboard and controller focus. [UI](docs/UI-SCENE-RUNTIME.md)
- **Editor for places and items:** `./design` opens [Design Mode](docs/DESIGN-MODE.md).
- **Films:** render any scene frame by frame. [Offline shots](docs/FILM.md)

The [feature list](docs/godot-parity.csv) says for each part whether it works, does less than Godot's, or is missing.

## Games in this repository

Take them apart, change them and use the pieces in your own work.

- [The Shattered Kingdom](docs/SHATTERED.md): save a burning market, then ride out to ring four bells. `cargo run --locked --manifest-path games/kingdom/Cargo.toml --bin shattered-kingdom`
- [The Living Kingdom](docs/KINGDOM.md): a day in a valley with a market, a flood and a harbour. `cargo run --locked --manifest-path games/kingdom/Cargo.toml --bin living-kingdom`
- [The Long Road](docs/LONG-ROAD.md): carry an ember through ten districts. `cargo run --locked --manifest-path games/long-road/Cargo.toml`
- [The Lantern Archive](docs/ROOM.md): one room, two doors and a relic. `./play`
- [The Tide Vault](docs/LEVELS.md), also [in a browser](docs/WEB.md) and [on Android](docs/ANDROID.md)
- [Solstice](docs/SOLSTICE.md), [Lowline](docs/LOWLINE.md), [Lowline II](docs/LOWLINE2.md), [Løvfall](docs/LOVFALL.md) and [The Second Moon](docs/TOWER.md): scenes and films that show what the renderer can do. The recorded music for three of them isn't included.

## What it can't do yet

- There is no general scene editor. Design Mode edits places, items and enemies, and the rest is code and data files.
- There is no iOS export and no VR.
- A game is exported on the system it is meant for: a Windows game on Windows, a Mac game on a Mac.
- Windows and Mac have been tested on fewer machines than Linux, and exported games are unsigned, so both systems warn before opening them.
- Controllers other than a common gamepad, and screen readers outside Linux and Windows, have had little testing.
- The interfaces still change between versions. Each project stays on the engine version it was made with until you run `gw bind`.

## Working on the engine

| Folder | What's in it |
| --- | --- |
| `crates/` | The parts without graphics: rules, assets, animation, physics, sound, networking and the `gw` command |
| `tools/world-viewer/` | The renderer and the desktop window |
| `tools/design/` | Design Mode |
| `games/`, `examples/` | Games, scenes and small examples |
| `bench/authoring/` | A trial of how assistants manage with Gamewright, Godot and plain Rust |
| `docs/` | Guides |

`cargo test --locked --workspace` tests the parts without graphics. `cargo test --locked --manifest-path tools/world-viewer/Cargo.toml` tests the renderer and needs a graphics card. `python3 tools/check-engine.py --list` shows the longer checks described in [the testing guide](docs/ENGINE-CHECKS.md).

## Local screenshot gallery

`python3 tools/gallery/server.py` serves the pictures in `captures/` and `target/` at `http://127.0.0.1:7463/`. Use the arrow keys to browse and **Compare** to lay two pictures over each other. Any program on your computer can reach that address.

## Licence

Gamewright is free to use and you can read all of its source. What you make with it is yours to sell. You may change your own private copy, but not publish a changed Gamewright, and anything you publish says "Made with Gamewright". The [licence](LICENSE.md) is short and in plain words.

Parts made by others keep their own licences, listed in [THIRD-PARTY.md](THIRD-PARTY.md).
