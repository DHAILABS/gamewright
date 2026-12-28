# The Copper Hart

[Compare both takes](hart-review.html) · [Watch the reel](media/copper-hart.mp4) · [Player view](media/copper-hart-side.mp4) · [Orbit the ferry test](media/night-crossing.html) · [Character acceptance ledger](CHARACTERS.md) · [Game source](../games/tavern/) · [Player](../tools/world-viewer/examples/tavern.rs) · [Engine controls](../crates/scene/src/character.rs)

A storm has closed the mountain pass. Håkon offers a hot meal. Liv can take him up on it or ask what happened to the travellers. Ivar has a reason to listen.

The inn has six distinct Meshwright bodies, reused across 32 residents. Håkon and Liv exchange a tankard, Signe plays the lute and two staff members cross the room. Walk in from the rain, disrupt service, move the occupied chair and ask about the pass. The spoken lines are synthesized guide voices. The clothing, props, strings and glass impact are procedural.

![The main hall, Håkon, the tankard exchange and Signe with her lute](media/copper-hart.jpg)

## Play on Linux

On the development machine run this command from the repository root.

```sh
bash games/tavern/play.sh
```

The launcher builds just the viewer package with optimization level 2 in the development profile. The qualification command uses the same setting. The player uses the native window and the local assets under `captures/tavern`. It opens at 1280×720 with Economy shading. Use `--full` for full-resolution shading and the high-detail meshes at greater distances.

| Keys | Action |
|---|---|
| WASD and arrow keys | Walk, strafe, turn and look up or down |
| O | Open the entrance or close it after crossing |
| E, then 1 or 2 | Talk, then order food or ask for news at the choice prompt |
| C | Toggle dialogue shots and the player camera |
| G | Start a handoff, including a return trip |
| Q | Cancel the conversation and any pending handoff |
| F | Drop the tankard and interrupt nearby residents |
| R | Move the chair or put it back |
| F5, F9 | Save and restore in the current output directory |
| Esc | Leave |

The action keys deliberately work across the room. This makes it possible to watch both hands from the side or interrupt a conversation from the doorway. The inn is an interaction testbed. It has no quest completion screen. The window starts without sound when the audio device is unavailable. The recorded version uses the same mixer offline.

## Prepare a clean checkout

Use the Meshwright Python environment from [Lowline](LOWLINE.md), NumPy, SciPy, Pillow, `fast-simplification==0.2.0`, the eSpeak NG shared library with its English voices, and ffmpeg with H.264 and AAC. The build uses the viewer's separate Cargo lockfile and cached dependencies. The scripts write meshes, PCM, expression data and recordings to ignored directories.

```sh
uv pip install --python captures/lowline-env/bin/python --target captures/tavern-deps --no-deps fast-simplification==0.2.0
bash games/tavern/prepare.sh
bash games/tavern/play.sh --audit
bash games/tavern/film.sh
```

Use `PYTHON` to override the Python executable. The last command produces `captures/tavern/reel/hart.mp4`. To film the entire test from the same first-person camera that responds to player input, use the recording from the audit.

```sh
bash games/tavern/film.sh captures/tavern/player 640 360 18000 --replay captures/tavern/checks/player-inputs.json
```

For the complete qualification also prepare [the tower](TOWER.md#reproduce-the-film). The tower cook creates the four-wizard test's source data. An active graphical session is needed for the hidden native window test.

```sh
python3 -B tools/check-engine.py --characters
```

The command retains raw traces, the two 20-second takes, snapshots, input recording and a ten-minute first-person replay under `target/engine-check/cast/<run>`. It reports performance and unresolved reviews separately. Each run uses a new directory. Expect the rendering and encoding to take several minutes.

### Inspect a recording

Run the following commands from the project root immediately after the character check. The inspection script checks the video and audio durations, decodes all 18,000 frames and checks for blackouts, freezes, camera turns, doorway crossings and the timing of all 20 transfers. It writes five interior frame hashes per visit in `interiors.json` and a contact sheet in `interiors.jpg`. The short keyboard tape uses a separate approach, stops behind another resident, sidesteps, cancels a handoff and switches the dialogue camera on and off.

```sh
folder=$(python3 -c 'import json; print(json.load(open("target/engine-check/run.json"))["checks"]["cast-build"]["evidence"]["artifacts"])')
python3 -B examples/hart-inspect.py "$folder"
python3 -B examples/hart-route.py
```

The [review page](hart-review.html) includes the independent take, the corrected shots and a per-rig view of the crowd. Open it locally with the adjacent `media` directory intact. Use the frame controls to compare a point in time. The two videos can drift slightly during playback.

## Reuse the engine pieces

### Pose and draw independent actors

A scene graph transform places a body. Its palette deforms vertices in the body's own bind space. Create a separate [Performer](../crates/scene/src/character/performer.rs) per actor. Supply the root, clock, interval, floor query and optional hand, gaze and speech controls. The returned bone transforms already include bind correction. The [stage](../tools/world-viewer/examples/tavern.rs) retains the previous submitted transforms separately from gameplay state.

```rust
use anyhow::Context;
let pose = actor.sample(&rig, intent, |world| Some(floor(world)))
    .context("invalid rig or floor")?;
let deltas = rig.expression(&pose, &shape_data)
    .context("shape data does not match the rig")?;
packet.morphed_pose(
    "guest0/mesh", &pose.bones, previous_bones,
    &deltas, previous_deltas,
)?;
```

See [the tower controls](../tools/world-viewer/examples/ensemble.rs) for a complete example using plain `packet.pose` with a recorded animation. Unbound nodes still use the frame palette. Supply no history on a cut or teleport. Set the one-based morph index in the fourth instance component of a vertex, with zero for unaffected vertices. A vertex must retain the same index through every level of detail.

The native and WebGPU packet formats carry a pair of matrices per joint and one pair per four morph offsets. The packet limit is 32,768 pairs. A single draw can use 96 joints and 4,092 active offsets. The current performer adapter expects the Meshwright 56-joint order. Thirty optional extra pivots drive a cloak, a plait and a belt pouch. The lower-level pose binding accepts other rigs. The [asset cook](../games/tavern/cook.py) is the editable example for adapting a different set of clothes and shapes.

### Independent example on a moving deck

[Night Crossing](../examples/crossing/) depends on the scene crate, glam and serde_json. It reads the tower's 55 mapped joints and reconstructs the skin's identity root. The only level data it needs is the tower production JSON. Two deckhands hand a lantern back and forth, respond to a call, abandon a station after an alert, cancel an offer and recover from a save on a translating and rotating ferry. A hanging cable follows the shared grip. Its radio test signal is generated locally.

```sh
CARGO_TARGET_DIR=target/crossing cargo run --offline --locked --manifest-path examples/crossing/Cargo.toml
```

Open `captures/crossing/crossing.html` in a browser. Drag to orbit, follow the deck or scrub the 360 recorded poses. The diagram shows actual joint and cable positions. A small marker indicates which deckhand is speaking. This is a test of contact, state and rig portability. The players stay planted and share one grip, so the very small position errors here are specific to this setup.

### Motion and contact

[Stepper](../crates/scene/src/character.rs) keeps planted feet in the support's coordinates. Pass the same support ID as a platform translates and turns. Change the ID when the actor steps off. The ground query returns world height. A failed ground sample leaves the previous step intact. The two-bone solve returns the residual distance to an unreachable target. The pinned drape integrates in substeps with distance constraints, body capsules and a reset after discontinuities.

The existing pose search library and the procedural stride have separate roles. This scene generates steps without a recorded gait library. For comparison, [Unreal motion matching](https://dev.epicgames.com/documentation/en-us/unreal-engine/motion-matching-in-unreal-engine) searches a database of sampled poses. The post-animation adjustments here serve a similar role to [Godot skeleton modifiers](https://docs.godotengine.org/en/stable/classes/class_skeletonmodifier3d.html). The separation between a shared mesh and instance-specific skin and shape data is also familiar from [Unity's skinned mesh renderer](https://docs.unity3d.com/6000.0/Documentation/Manual/class-SkinnedMeshRenderer.html).

### Speech and ownership

`articulate` analyses mono PCM in 25 ms windows with a 10 ms hop. It estimates jaw movement, spread, rounding and closure. The runtime never loads the phoneme marks used for comparison. [Voice preparation](../games/tavern/voice.py) creates the timing references as a separate output. The samples are English synthetic speech. Recordings of actors, different languages and noisy microphones need their own evaluation.

[Prop, Jobs and Conversation](../crates/scene/src/character/social.rs) are serializable. A giver retains a prop until the receiver reaches the grip within tolerance. Timeouts and cancellations clear the offer. Station claims belong to a single resident. A conversation generation keeps late input from a cancelled branch out of a new one. [Game::step](../games/tavern/play.rs) runs these rules at 60 Hz. Rendering can repeat, skip a pose update or change mesh detail without transferring ownership.

### Interpreting the results

The test measures wrist sockets, selected sole points and constrained particles. Those measurements cannot detect every finger, cloth triangle or skin intersection. For crowd visibility the renderer repeats the exact timed camera and joint trace with the opaque scene in `View::RigIds`. Static surfaces write black. Each skinned instance writes its own palette ID. The test counts visible labels after depth testing in every measured frame. The separate readback keeps those transfers out of the timing sample. This catches fully obscured actors even when their centres project inside the view. CPU submission time includes simulation and encoding. GPU time sums timestamped render passes. Their work overlaps. Wall time measures successive submissions with a single frame outstanding. The process memory peak comes from Linux VmHWM and excludes dedicated GPU allocations. Economy shades the scene and temporal history at 58% of each output dimension and composites at 1280×720.

The recorded player path is an automated keyboard-equivalent input sequence. Two mirrored 30-second routes alternate for 20 visits. It compares game state on every simulation tick and restores during a pending choice, a handoff and a crowd reaction. The native window test exercises separate save and restore of visual state. Neither test records a person playing for ten minutes.
