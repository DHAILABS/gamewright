# Wilderness forest sources

These scripts use Meshwright's Python nature build (tested with
2026.12.12.2+nature). Run from the repository root with the build installed.

```sh
for tree in basin_pine ridge_spruce young_spruce; do
    meshwright build examples/wilderness/$tree.py --out captures/wilderness/$tree
done
```

The trees use procedural materials and deterministic seeds. The GLBs are in
metres with Y up. Keep the per-vertex `_CUSTOM0` wind channel through cooking.
Counts below are triangles measured in the generated GLBs.

| Asset | Near | Far |
|---|---:|---:|
| Basin pine | 10858 | 240 |
| Ridge spruce | 9907 | 260 |
| Young spruce | 5977 | 96 |

The generated files stay local. The recipes and measurements are tracked here.

Build Copper with `meshwright build examples/wilderness/copper.py --out captures/wilderness/copper --render sheet`.
This original fox uses the quadruped rig and four clips (idle, walk, trot, run).
Meshwright provided guidance on fitting the rig and authoring the shapes.

From tools/world-viewer, run
`cargo test --test lighting wind_moves -- --ignored` with the trees built.
Use `Batch::vegetation(&renderer, bytes)?` on each tree and far stand-in.
GPU weights are four normalized bytes per vertex. The wind vector on
`Landscape::breeze` gives direction and strength up to one. Set seconds from
the game clock. Tint weights leaf colour, and centre, radius and push give
the position, range and displacement in metres of a passing actor. The
deformation also runs in shadow passes. Culling and selection use rest bounds.

For terrain, pass `move |p| profile.sample(p, base)` to TerrainStream::new.
Use a constant global erosion spacing across all LODs. Profile exchanges loose
material on steep slopes, exposes the cliff material above a chosen gradient
and grades Road centrelines at their authored elevations. The six terrain
materials blend across triangle edges. Road width and shoulders should each
span at least one grid spacing at the intended detail level.

## Play and record The Wilderness

Build the three trees and Copper above, retaining the generated LOD files.
From tools/world-viewer use these commands.

```sh
cargo run --locked --bin wilderness -- --quality low
cargo run --locked --bin wilderness -- --benchmark --quality low --frames 24 --fps 2
cargo run --locked --bin wilderness -- --record ../../captures/runtime/wild-film --frames 288 --fps 24
ffmpeg -framerate 24 -i ../../captures/runtime/wild-film/%05d.png -c:v libx264 -pix_fmt yuv420p -crf 17 -movflags +faststart ../../captures/runtime/wilderness.mp4
```

Walk with WASD, turn and look with arrows, hold left Shift to run and use
Q and E to change solar time. Keys 1, 2 and 3 select dry weather, rain and
snow. Escape exits. Walk into the river to swim the camera below the surface.
The river is a horizontal optical surface. Travel follows terrain elevation.
Trees and rocks are visual props. Copper follows a looping path.

The [sample](../../tools/world-viewer/src/bin/wilderness/main.rs) streams
32 m cells around the camera, with four mesh densities, and regenerates
placements from global cell seeds at handoff. The terrain material maps
are generated at startup. Far tree shells are solid low-poly geometry.
The [common runner](../../tools/world-viewer/src/bin/common/mod.rs) sets
640 × 400 or 1280 × 800 internal resolution. High also enables temporal
resolve, contact shadows, local mist, screen reflections and longer shadows.
The 12-second film cuts from aerial to tracking to water level. Render from
frame zero for correct atmosphere, accumulation and history. The benchmark
waits for the device after each frame and excludes PNG readback and encoding.
It reports first frame separately and includes terrain waits in the percentiles.

On one local debug Vulkan run on AMD Rembrandt, low at 2 samples per
second over 12 seconds took 38.8 ms median and 248 ms p95. High at 24
samples per second over the film took 224.7 ms median and 295 ms p95.
These synchronized measurements include streaming and are too slow for a
60 Hz target. The sample requires local Meshwright outputs for now.
