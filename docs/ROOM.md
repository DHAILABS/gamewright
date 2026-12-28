# The Lantern Archive

A playable offline room for Linux. Walk through a hinged meshwright door, enter the archive and retrieve the floating teal relic. Every session records its controls and observations. No account, server or AI service is used.

From the project root, run `./play` to play, or `./play --demo` to watch a 420-tick playthrough. The launcher builds the release binary with Cargo. After that you can copy `tools/world-viewer/target/release/room` into an empty writable folder and run it directly. It contains the mesh, HUD font and shaders. A window needs a desktop and a supported graphics driver. The logic check runs without either.

| Control | Action |
| --- | --- |
| W A S D | Walk and strafe |
| Arrows | Look horizontally and vertically |
| Click, then move mouse | Capture the pointer and look around. Tab toggles capture. |
| E | Open or close the door under the gold reticle, or collect the relic |
| F | Ask the offline responder to refuse the door action |
| R | Reset the room and keep recording |
| F5 | Save a checkpoint on the next tick |
| F12 | Save a screenshot on the next tick |
| Escape | Close and finish the recording |

Aim at the **leaf** to close an open door. The entrance swings toward the starting area. After taking the relic, turn right to find the east door. If it touches you, the swing pauses until you move clear. To see a refusal, approach until the prompt reads E OPEN, press F, wait for the reversal, then press E. Walk through and approach the relic. Press E when the prompt changes to TAKE RELIC.

## Edit the room without recompiling

Copy [archive.json](../games/room/archive.json) and change the east partition’s X coordinate from 1.5 to 2.6. Run the same demo against both layouts. At tick 320 the east door is now beyond the 2.45 m reach. At tick 325 the use action misses. The entrance remains open. Check the two tick-00320 images and the per-door observations in the recordings.

```sh
./play --demo --headless --out captures/original
sed 's/1.5,-2.5/2.6,-2.5/' games/room/archive.json > captures/original/moved.json
./play --demo --headless --scene captures/original/moved.json --out captures/moved
./play --scene captures/original/moved.json
```

Scene version 1 uses metres and [X, Z] coordinates. Positive yaw rotates +X toward +Z in degrees. A spawn yaw of zero looks down −Z. Each partition is a wall centred on a doorway. Give it a unique ID, width, pose and the supported asset name `courtyard`. Up to 32 partitions fit the light buffer. The fixed demo inputs assume the built-in route and require relic collection. Play edited routes manually if the relic moves out of reach.

[gw-scene](../crates/scene/src/lib.rs) supplies transforms, oriented footprints, short-step sliding and nearest-hit ray picking. The [room layout](../games/room/src/layout.rs) combines them with [cooked dimensions](../games/room/courtyard.json). Each leaf has its own angle, pending response and events. The renderer uses the same pivot and placement for the moving mesh.

## Reproduce a session

Each launch creates a fresh folder under `captures/`. Use `--out` to choose a different new folder. Paths passed to `./play` are relative to the project root. The [local gallery](http://127.0.0.1:7463/) shows new images automatically while its service runs.

```sh
./play --demo --headless --checkpoint 50 --out captures/example
./play --replay captures/example/recording.jsonl
./play --replay captures/example/recording.jsonl --verify-only
./play --replay captures/example/recording.jsonl --headless --shot 45,57,107,249
./play --resume captures/example/checkpoint-50.json
./play --demo --headless --resume captures/example/checkpoint-50.json
```

A replay follows recorded inputs and compares the result at every tick. A resume starts from the saved state and accepts new input. A resumed demo continues its scripted controls at the next tick. The resulting recording embeds its starting state for independent replay. Recordings use format 2. New checkpoints use format 4. Each keeps the full build fingerprint for diagnostics. The simulation key and tick frequency govern compatibility so changing a shader, font or color map can preserve progress. The loader migrates the tested builds in `games/room/tests/legacy-50.json` and `games/room/tests/legacy-v3-50.json`, preserving their pending door requests. Other older builds require a migration. The simulation key uses an explicit list of gameplay and collision sources. Review that list and bump the simulation recipe version if a dependency upgrade or omitted input changes the rules. Replay reads the embedded layout even after the original file changes. Each output includes an editable scene.json. Use `--resume SAVE --scene EDITED.json` to move or reorder partitions within the same build. Door IDs must match and the saved player must still fit. A mismatch report includes a JSON Pointer named `first_difference` into the expected and actual observations.

- `recording.jsonl` stores a versioned header, fixed 60 Hz action samples, post-step observations and a closing count. Keys and mouse are normalized into movement, rotation and use actions. Positions are compared in millimetres, camera angles in milliradians and the leaf angle in degrees. This checks gameplay after input mapping. It does not emulate OS events.
- `run.json` contains mode, adapter, final state and completion, or the first mismatching tick with input and expected and actual observations. An interrupted automated run has `completed: false`. Truncated recordings fail verification.
- `--headless` renders the final frame and requested shots offscreen. The demo includes thirteen automatic shots. `--verify-only` skips graphics entirely. Compare pixel hashes on the same driver and hardware only.

## Validate and regenerate

```sh
cargo test --workspace --locked
cargo test --locked --manifest-path tools/world-viewer/Cargo.toml
cargo build --release --locked --manifest-path tools/world-viewer/Cargo.toml --bin room
python3 tools/room-check.py
```

The last check copies the executable into a temporary folder, runs the demo and replays it in a second process. It checks fourteen PNGs, the full trace, restarts at ticks 50 and 331 during pending requests, a moved wall, reordered IDs, a changed input, a stale save, truncation and output protection.

For a complete animated GLB and interior views, [build the scene in meshwright](../tools/room-door/README.md#build-the-lantern-archive-in-meshwright).

The [door source](../tools/room-door/courtyard.py) is authored with meshwright. To rebake after editing, use `python3 -B tools/room-door/cook_room.py MESHWRIGHT` with an initialized local meshwright checkout and the [asset check prerequisites](../tools/room-door/README.md). Then regenerate the full room with the archive check’s `--install` option. The door cook writes courtyard.json and an embedded triangle list with local moving vertices, normals, colors and hinge membership. The [game module](../games/room/src/lib.rs) handles controls, collision, targeting and local responses. The [windowed host](../tools/world-viewer/src/bin/room/main.rs) and offscreen mode share the scene and rendering code.

## Gallery rendering

The player embeds [Poly Haven scans](../games/room/materials/README.md) and [Noto Sans Bold](../games/room/font/LICENSE). The [map uploader](../tools/world-viewer/src/materials.rs) creates repeating mipmapped layers for base colour, normal and packed surface data. The [shared shader](../tools/world-viewer/src/surface.wgsl) provides GGX highlights, normal mapping, box shadow tests and tone mapping. The player resolves 4× multisampling before capture.

The room binds materials by part name and colour. Projection, highlight placement and the display glow are specific to this interior. Shadows use collision boxes for the partitions, doors and pedestal. Small trim and fittings do not cast individual shadows. There is no indirect light solver or general reflection pass. The HUD uses cached Latin glyph coverage.

## Scope

This is an original gamewright test game. It uses a 12-tick local response delay, a manual action, fixed-height walking, planar collision and a simplified target volume. The player loads the embedded meshwright GLB through gw-assets. Moving or rotating partitions reuses those meshes. Changing the room size, partition IDs, widths or count selects the procedural fallback. It has no audio, dynamic rigid bodies or resident navigation.

### Prefab scenes

The [instances example](../games/room/instances.json) describes the archive using room format 2. Run `./play --scene games/room/instances.json` from the project root. The nested graph has its own version. A prefab is an ordered collection of nodes. Nodes carry a local position in metres, yaw in degrees, uniform positive scale and an optional game component. Resolve each instance through `gw_scene::graph::Scene::resolve`. A path like `east/frame/gate` remains stable when the instances are reordered. Overrides replace a whole local transform or component at a relative node path. The resolver rejects unknown override targets, duplicate sibling names, unsupported versions and invalid transforms.

The archive needs ground-level, unit-scale passages. Move the east instance to `[2.6,0,-2.5]` and the scripted player will miss the second door. Replays store a flattened version 1 layout in `scene.json`. Keep the authored file for editing. Switching from flat door names to hierarchical paths changes checkpoint identity. The renderer can reuse the same exported geometry under different paths.

Use the engine CLI to inspect inherited transforms and move one instance without touching the source.

```sh
cargo run --locked --quiet -- scene inspect games/room/instances.json
cargo run --locked --quiet -- scene set-local games/room/instances.json east '{"position":[2.6,0,-2.5],"yaw_deg":90}' > /tmp/relocated.json
./play --demo --verify-only --scene /tmp/relocated.json
```

The CLI accepts standalone graphs and game documents containing a top-level `graph` field. For a child override use the full path, for example `east/frame`. Supply a complete local transform. Omitted fields take identity defaults. The CLI checks the graph before printing. The game validates the resulting gameplay components and room geometry when loading. The report includes a `return_path` to the spawn from the final tick using the same walls and hinge angles as movement. Moving a door invalidates previous routes.

For focused demo comparisons, `./play --demo --headless --only-shots --shot 320` keeps the selected tick and final image. The complete simulation still runs. Without `--only-shots`, requested ticks supplement the normal demonstration captures. The engine checker archives the 14 full replay images for later comparisons.

### Comparing and combining edits

Run these from the workspace root. Use a new output path for each command.

```sh
base=games/room/instances.json
work=$(mktemp -d)
cargo run --quiet --locked -- scene set-local "$base" entrance '{"position":[0.25,0,0]}' > "$work/left.json"
cargo run --quiet --locked -- scene set-local "$base" east '{"position":[2.6,0,-2.5],"yaw_deg":90}' > "$work/right.json"
cargo run --quiet --locked -- scene merge "$base" "$work/left.json" "$work/right.json" > "$work/combined.json" &&
cargo run --quiet --locked -- scene diff "$base" "$work/combined.json"
```

The version 1 diff separates authored fields from resolved changes. Paths in `authored` use JSON Pointer escaping. Node lists appear as `by_id` maps plus an `order` field. Moving a parent can produce several entries in `resolved`, each with a full before and after record. A missing record is null. Compare world positions at float precision.

The three-way merge retains independent field edits and follows instance and sibling IDs across reordering. Different edits to one vector, incompatible list order, competing additions at the same key and deletion against modification require manual resolution. Graph validation runs on all inputs and the combined output. On failure the command exits nonzero with diagnostics on stderr and leaves stdout empty. Shell redirection still creates or truncates its destination. Check the exit status before using a file. Run the game-specific loader and replay before adopting a merged scene.

Run `python3 tools/check-engine.py --only scene-merge` for the CLI test and inspect `target/engine-check/scene-diff.json`.
