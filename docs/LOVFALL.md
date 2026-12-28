# Løvfall

[Watch the 28-second film](https://gamewright.app/media/lovfall.mp4) · [Scene recipes](../games/autumn/) · [Camera and animation](../tools/world-viewer/examples/autumn.rs) · [Shader](../games/autumn/forest.wgsl)

![An orange-clad hunter watches a moose across a pool in a misty birch forest](media/lovfall-clearing.jpg)

This scripted film uses the same HDR renderer as [Lowline](LOWLINE.md). Meshwright Nature supplies the mature boreal forest in autumn. A seeded placement pass leaves a clearing around the peat pool and plants the far bank for the reverse view. Birch, spruce and Scots pine frame a mix of ferns, sedges and fallen leaves.

| Time | Shot | What to watch |
|---|---|---|
| 0 s | Clearing | Focus shifts from the hunter to the far bank as both hands lift the binoculars. |
| 5 s | Binoculars | The field of view narrows as the bull turns its head and flicks its ears. |
| 10.5 s | Orbit | A 0.56-second fall stretches to 6.5 seconds. The camera completes one turn around a raindrop. |
| 17 s | Ripples | The reflected canopy breaks into rings and the camera tilts up from the pool. |
| 20 s | The bull | The close view reveals the guard hairs, broad antlers and breath in the cold air. |
| 25 s | Stillness | The hunter lowers the binoculars. |

![The bull through the binoculars](media/lovfall-binoculars.jpg)

The camera moves through a three-dimensional triangle scene during the orbit. The forest and characters share a slower clock while the camera runs at presentation speed. The shader refracts the rendered image inside the bead. Off-screen objects cannot appear in that refraction. The orbit uses no Gaussian splat capture.

![A bead of water refracts the forest during the orbit](media/lovfall-droplet.jpg)

[The moose](../games/autumn/moose.py) combines a sculpted distance field, a marching cubes surface and procedural fur. Joint weights let the ears and head turn independently of the breathing torso. [The hunter](../games/autumn/hunter.py) reuses the Meshwright courier rig with a new outfit. Two arm solvers follow a shared grip as the binoculars rise and fall.

![Close view of the bull in the birches](media/lovfall-moose.jpg)

## Reproduce the capture

Follow the [Lowline setup](LOWLINE.md#reproduce-the-assets-and-route) through the asset cook to create the Python environment, `captures/lowline/courier.glb` and `captures/lowline/motion.bin`. Run the following from the repository root with a graphics adapter and FFmpeg with libx264. The Nature wheel is installed separately so the character scripts keep their matching Meshwright extension.

```sh
export PYTHON="$PWD/captures/lowline-env/bin/python"
export PYTHONPATH="$PWD/captures/lowline-env/mw"
out=captures/autumn
mkdir -p "$out"
uv pip install --python "$PYTHON" scikit-image
uv pip install --python "$PYTHON" --target "$out/nature" --no-deps \
    path/to/meshwright-nature.whl
PYTHONPATH="$PWD/$out/nature" "$PYTHON" games/autumn/biome.py "$out"
"$PYTHON" games/autumn/wood.py "$out" captures/lowline
cargo test --locked --manifest-path tools/world-viewer/Cargo.toml --example autumn
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --example autumn -- \
    --shots 1,3,8,12,17.2,20,22,26
games/autumn/film.sh
```

The stills are saved as `view-*.png` under `captures/autumn`. The film script captures 672 frames at 1920 × 1080 and 24 fps. It writes `lovfall-1080.mp4`, `lovfall.mp4` (720p) and `lovfall-small.mp4` (432p). To remix the audio or regenerate the encodes from the existing silent master, run `ENCODE_ONLY=1 games/autumn/film.sh`.

The film's music and sound are by Cyberwave Orchestra. Those recordings aren't in this repository, so the script expects your own stereo mix at `captures/autumn/mix.wav`.

To serve the [chapter player](../games/autumn/index.html), put it in a directory with both smaller MP4s and a site mark named `mark.svg`. Copy the clearing and moose stills there as `opening.jpg` and `cover.jpg` respectively. Serve the directory over HTTP.
