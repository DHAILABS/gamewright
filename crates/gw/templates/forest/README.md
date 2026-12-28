# The Hollow Bell

Click or tap to use the same cast action as E. A route click also casts on the first tick of the block.

Follow Copper through the rain. Burn the thorns, cross the rising bridge, freeze the seal and wake the bell.

In the source project run `cargo run`. In an extracted desktop package launch `play` or `play.exe`. For slower machines add `--quality low` after the executable or use `cargo run -- --quality low`.

| Action | Key |
|---|---|
| Walk relative to the camera | W A S D |
| Turn or tilt the camera | Arrow keys |
| Jump | Space |
| Select ember or frost | 1 or 2 |
| Cast near the next obstacle or ring the bell | E |
| Restart or exit | R or Escape |

Walk forward until the objective changes. The next spell is selected for you when the thorns break. Tap E once and give the spell time to land.

## Reproduce a run

`cargo run -- --check route.json` runs the entire journey without a window or GPU. Append `frames` for eight PNGs. With the packaged game substitute `./play` or `.\play.exe` for `cargo run --`. A failed assertion reports the tick, observation path, expected value and actual value.

The fox and trees were made with the Gamewright wilderness example scripts using Meshwright. The meshes are embedded. No asset service is required to play.
