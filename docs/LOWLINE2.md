# Lowline II · Second Sight

[Explore the workshop](https://gamewright.app/lowline2/) · [Watch the 54-second film](https://gamewright.app/media/lowline2.mp4) · [Scene source](../games/lowline2/) · [Cinema materials](SURFACES.md)

![The courier entering the cold room at Vesper Optics](media/lowline2-shop.jpg)

Nara has a delivery for Vesper Optics. The shop is unattended. Above the counter a work order bears her name, and the machine in the back is making a second impression.

## Inside the shop

| Film time | What to look and listen for |
|---|---|
| 0–8.5 s | A pressure seal parts. Rain recedes behind the door as compressor noise takes over. Spare eyes hang in cold liquid. Bubbles rise past the optics. |
| 8.5–16 s | A brass moth on a salvaged hand winds itself up. A moving trace crosses the CRT. Look for the duplicate order on the wall, then read the paper copy in the spring clip. |
| 16–24.7 s | Nara leans into the light from the bench. Vapour rises between frozen bottles, a binocular microscope and a rack of vials. The two arm carriers advance separately. |
| 24.7–31 s | Watch for two pools of blue light, sparks and the steam from each cooling port. The chest shutters close over a nest of hoses. |
| 31–40 s | A carriage seats each iris. Two clamps fit the porcelain face over the optics and a blue calibration line passes down the join. |
| 40–51 s | The machines fall quiet. The irises rotate, pulse, flicker and hold. The head turns towards Nara. |

![The mechanical moth and test bench](media/lowline2-moth.jpg)

![Nara behind the illuminated workbench](media/lowline2-bench.jpg)

## Explore a local copy

Open `captures/lowline2/Lowline-II.html` after packaging. The page includes a 720p film with stereo sound, the scene, both shader tiers and a recorded pose track. It runs offline. The film remains available in a browser without WebGPU.

- Choose **WebGPU** to redraw the scene. Choose **Camera** to inspect any of twelve stations. Drag to orbit, scroll to zoom, or play the mechanism from that viewpoint. Choose a chapter below the film to return to the directed camera.
- Use the timeline to seek or the arrow keys to step a frame. Try **Arc weld** with **Bloom**, **Recognition** with **Diffusion mask**, and **Arrival** with **Planar reflection**. Some masks are black when the relevant material is outside the frame.
- Adjust exposure and bloom in **Shaded**. The other seven views show intermediate buffers. Desktop uses the full renderer at 1280 × 720. Small windows start at economy quality. Slow GPUs can skip poses to keep sound in time.

The camera controls work on recorded animation. They have a limited orbit around each subject and no collision tests. The three-second end title is part of the movie.

## How the scene works

The [shop cook](../games/lowline2/workshop.py) makes a single indexed scene of 433,769 vertices and 602,372 triangles. The [first Lowline cook](LOWLINE.md) supplies Nara's skinned Meshwright geometry and walk. The [android](../games/lowline2/android.py) uses a cut of that same face with backed edges, sockets and a separate transform for each half. Its optical assemblies rotate around the centres of their mounts. The [bench](../games/lowline2/bench.py) and [surplus equipment](../games/lowline2/salvage.py) include procedural drawings, gauges, cabling, glassware, an impeller and the articulated moth.

![Sparks leaving the first shoulder weld](media/lowline2-weld.jpg)

The [director](../games/lowline2/director.rs) steps the courier at 60 Hz. The [native example](../tools/world-viewer/examples/lowline2.rs) records 1,530 frames at 30 fps with 14 shots. Each cut resets temporal history. Three probes use a simplified model of the door, walls, ceiling and floor. Sixteen local lights include a separate source at each weld. Indirect light approximates the enclosure. The liquid path resolves the nearest refractive layer against the opaque scene, so stacked glass and fluid are approximate.

The [material recipe](../games/lowline2/parts.py) combines 24 slots with a wear mask and two graphic atlases. [Vesper's WGSL](../games/lowline2/vesper.wgsl) uses the shared surface response for metal, enamel, wet flooring, skin and cloth. It adds rime, scan lines, paper fibres, moth wings, lens calibration and a grain pass. The 3,360 particle slots cover sparks, vapour jets, condensation, breath, bubbles and ice dust. These are analytic sprites. The bursts use the same assembly clock as the tools.

![The assembled face turns to the courier](media/lowline2-awakening.jpg)

The film's sound mix places 112 cues from 35 Cyberwave Orchestra sources. Footsteps follow the recorded gait. Each carriage has a motor, lock and release, with different stereo positions for each side. Short delayed reflections carry the sound of the tools into the room. The score moves from *Tension* to *Curious Lifeform* as the eyes wake.

## Rebuild

Start at the repository root. Follow the [Lowline build](LOWLINE.md) through `games/lowline/cook.sh` to generate the courier, motion clips and geometry. Keep that Python environment with NumPy and Pillow. The Linux cook also uses DejaVu Sans, DejaVu Sans Mono and Noto Sans CJK. Rendering needs a supported GPU and FFmpeg with libx264 and drawtext.

```sh
export PYTHON="$PWD/captures/lowline-env/bin/python"
"$PYTHON" games/lowline2/workshop.py
manifest=tools/world-viewer/Cargo.toml
cargo test --locked --manifest-path "$manifest" --example lowline2 -- --include-ignored
cargo run --locked --manifest-path "$manifest" --example lowline2 -- --shots 3.4,11.8,17.4,25,49.7
games/lowline2/capture.sh
```

The silent capture writes `master.mp4`, `scene.bin`, `poses.bin`, `steps.json` and stills to `captures/lowline2`. The recordings aren't in this repository, so the finish script expects your own stereo mix at `captures/lowline2/mix.wav`.

```sh
games/lowline2/finish.sh
python3 games/lowline2/package.py
```

The finish script creates a 1080p H.264 film and two smaller copies. Each AAC track is encoded directly from the stereo mix. The offline page expects the 30 fps capture and matching Cinema frame layout. Rebuild the scene, track and page together after renderer changes.
