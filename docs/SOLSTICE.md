# Solstice

[Play in a browser](https://gamewright.app/solstice.html) · [Watch the 46-second playthrough, 936 KB](media/solstice-small.mp4) · [Game sources](../games/solstice/) · [Nine graphs](../games/solstice/graphs.json) · [MaterialX guide](MATERIALX.md)

![The frozen crossing in Solstice](media/solstice.jpg)

Solstice is a short third-person game. A traveler follows a lantern trail through a snowstorm, burns a wall of thorns, freezes a lake, melts a seal and wakes a shrine. Cross the ring to enter the hanging garden. You can walk back through it. See [portals, splats and the melt effect](SPATIAL.md). The route is a narrow corridor with free turning. The gates and the leading edge of the ice control passage. Scenery outside the corridor has no general physics colliders.

Use **WASD** to move and **left/right arrows** to turn. **1**, **2** and **3** cast Ember, Frost and Light. **E** or **Space** chooses the spell for the current gate. The arrow points along the trail. The touch controls support turning, moving and casting. Restart clears progress. The browser replays a local input log to restore footsteps, cast times and changes to the environment. Saving requires local storage and covers up to an hour of simulation.

## Run it

Use a recent Rust toolchain, a WebGPU browser and FFmpeg with libx264. The native renderer needs a wgpu adapter. NumPy is only used to generate the film soundtrack. Run the commands from the repository root.

```sh
cargo test --locked --manifest-path games/solstice/Cargo.toml --lib
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --example solstice
viewer=tools/world-viewer/target/debug/examples/solstice
"$viewer" --dest captures/first --shots 0,6.4,12.2,14.4,18.6,24.3,30.8,38.8
"$viewer" --dest captures/economy --quality economy --shots 12.2,14.4,18.6

rustup target add wasm32-unknown-unknown
python3 -m venv /tmp/solstice-film
. /tmp/solstice-film/bin/activate
python3 -m pip install numpy
games/solstice/film.sh
python3 games/solstice/package.py captures/solstice/web
python3 -m http.server 8090 --bind 127.0.0.1 --directory captures/solstice/web
```

Open [the local game](http://127.0.0.1:8090/). The folder contains the game, the 720p and compact films, stills and a material kit with the linked shaders and baked textures. WebGPU requires a secure context such as localhost. The film, stills and downloads remain available without a GPU. The page includes the Wasm simulation and shaders inline and has no network dependencies.

The [native capture](../tools/world-viewer/examples/solstice.rs) streams RGBA8 to FFmpeg. The larger 1080p film stays in `captures/solstice/portal`. Set `ENCODE_ONLY=1` to reuse an existing master and its event log. The [score](../games/solstice/score.py) uses those event times for spell impacts, chimes and the closing chord. Interactive play synthesizes steps and spell tones separately.

## How the game uses the engine

The [shared Rust simulation](../games/solstice/src/lib.rs) ticks at 60 Hz. The guide issues movement and cast inputs with the same collision checks, range and cooldowns as a human player. The film uses a separate tracking camera and records every other tick. Input to the browser reaches that simulation through [a small Wasm bridge](../games/solstice/src/browser.rs). The native example and [browser host](../games/solstice/game.js) submit equivalent geometry and passes. Both consume the same generated shader code. The browser adds a transfer function for the non-sRGB canvas.

Use `Library::link` to compile [the graphs](../games/solstice/graphs.json) into [the WGSL host](../games/solstice/world.wgsl). Each function gets a position, normal, UV, view vector, time and four scalar slots. The host controls what each signal means.

| Stage | Programs | Effect |
| --- | --- | --- |
| Vertex | sway, wave | Move pine branches and grass in the color and shadow passes. Displace open water and stop the waves as ice spreads. |
| Surface | soil, patina | Mix exposed rock, snow and paving with spatial noise, then change the palette at dawn. |
| Surface | ward, seal | Pattern a refractive shield and the spinning shrine portal. |
| Particle | ember | Change spark color over the lifetime of the burst. |
| Volume | mist | Evaluate a six-sample, shadowed fog integral along each view ray. |
| Post | grade | Adjust saturation and tint as the storm lifts. |

The host still implements projection, shadows, the depth prepass, lighting, material selection, dissolves, lake depth and foam, particle motion, heat distortion and bloom. This is a specific frame pipeline using reusable graphs. It does not convert an arbitrary graph into a complete render pipeline. The standalone game does not change the default pipeline for existing games.

## What to measure

The capture writes `route.json` with the four impacts, finish time, triangle counts and, on adapters with timestamp queries, per-pass GPU milliseconds. The garden pass is zero before activation. CPU projection, sorting, transfer and encoding are outside the pass timers. The fourth impact occurs at 31.60 s. The guide crosses into spring at 35.63 s. The full film contains 1,380 frames at 30 fps. Its fixed simulation timing is independent of interactive frame rate.

Desktop play defaults to 1280 × 720. The browser chooses 768 × 432 with smaller shadows and lower fractal detail on small displays and recognized software adapters. Append `?economy` to force that variant.

## Water and other liquids

![Water, wine and milk rendered in the same glass](media/solstice-goblets.png)

The lake uses displaced geometry, an opaque scene color and depth buffer, a screen-space reflection lookup, shore foam and a spreading freeze mask. The simulation gates movement by the expanding ice radius. The outer edges thaw at dawn and the central path remains walkable. The effect depends on what the camera can see. Snow cover and exposed rock are procedural blends. Only recent footprints and triggered events persist.

[Water, wine and milk](../examples/solstice/) use three different standard MaterialX documents. The studio intersects an analytic glass with a fixed fill plane. It approximates absorption through the liquid and scattering at the surface. The glass geometry and liquid level belong to the preview fixture. Wave spectra, wakes, buoyancy, changing fill, sloshing, pouring and fluid collisions need a separate simulation pass.

```sh
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --bin shader
for liquid in water wine milk; do
  tools/world-viewer/target/debug/shader preview "examples/solstice/$liquid.mtlx" \
    --shape goblet --save "$liquid.png"
done
```
