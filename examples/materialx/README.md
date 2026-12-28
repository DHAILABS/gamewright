# Gamewright Material Studies

Sixteen original MaterialX 1.39 graphs and 34 additional finishes. All use procedural inputs and need no texture files. Each material stands alone. The gallery download includes the 34 edited .mtlx documents next to the originals. The repository keeps the edits in variants.json so changes are easy to review.

Open the .mtlx files in a MaterialX reader with the 1.39 standard libraries. The studio models and lighting belong to Gamewright. Renderers can differ in their noise, normal treatment and shading. Aurora and Midnight use the supported subset of OpenPBR. The rest use glTF PBR.

## First experiments

- Try jade.mtlx on a vase. The seam node drives both gold colour and metallic response. The matching jade.json demonstrates compact authoring.
- Animate caldera.mtlx on a ring. Set gw_spell to 0 for cold basalt and 5 for luminous cracks.
- Render frost.mtlx on a fluted surface. Change gw_weather from -1 to 1.4 and watch the coverage spread down from the top.
- Try verdigris.mtlx on a knot. Raise gw_damage to oxidise the metal.
- Animate pulse.mtlx and drive gw_audio with a smoothed audio level.
- Set gw_proximity on amethyst.mtlx to light the facets when the player approaches.
- Compare pelagic.mtlx on the sphere, block and knot. Its object-space grain runs across UV seams.

These named inputs are ordinary MaterialX float constants with useful default values. The game supplies any live signals.

## Commands

Build the shader tool from the Gamewright repository root.

```sh
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --bin shader
shader=tools/world-viewer/target/debug/shader
"$shader" inspect examples/materialx/caldera.mtlx
"$shader" preview examples/materialx/caldera.mtlx --shape ring --set gw_spell=5 -s hot.png
"$shader" preview examples/materialx/jade.mtlx --output seam -s mask.png
"$shader" preview examples/materialx/aurora.mtlx --shape fluted --frames 72 --fps 24 -s frames
```

See docs/MATERIALX.md in Gamewright for scene integration, limits, verification and the agent interface.
