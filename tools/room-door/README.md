# Inspect the doorway

From the gamewright root, use an initialized Meshwright checkout with its CLI in `.venv/bin`, Python 3.10+ with Pillow 12.1+, and a wgpu adapter. Software Vulkan works.

```sh
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml
python3 tools/room-door/check.py MESHWRIGHT target/door-inspection
```

Supply a fresh output directory. Only run trusted asset scripts. The check rebuilds Meshwright's 90° gate as a negative control and our own 100° leaf as the compatible asset. It validates the report, GLB joint, clip endpoint and stationary socket. A narrow converter reads this fixture's neutral rigid meshes and turns the leaf around the authored pivot. It skips animation sampling because the client drives the pose directly.

Look in `step-{0,2,4}/screenshot.png` for the three poses and `inspection.json` for visible counts and the brass handle's horizontal position. The camera sees the reverse handle when the door opens. Compare handle positions on this fixed camera only. The viewer uses simple diffuse shading. This test excludes live collision. The converter only supports this exporter layout and trusted fixture inputs.

## Build the Lantern Archive in meshwright

From the gamewright root, choose a new output directory and run

```sh
python3 -B tools/room-door/check_archive.py MESHWRIGHT captures/meshwright-archive
```

[archive.py](archive.py) reads the room layout and cooked door dimensions from [games/room](../../games/room/) and uses [courtyard.py](courtyard.py) for both doorways. The complete export is `archive.glb`. Its clips are `entrance_gate_leaf_open` and `east_gate_leaf_open`. The check compares their pivots and final rotations to the layout and hinge metadata, and checks the relic centre. The reference cameras use the built-in route.

The output includes a sheet, a cutaway plan and three interior views. The separate `open-view/` previews omit the roof and two outer walls. The gallery uses the modern door variant, vertical oak battens, metal fittings and a backlit display. The relic intentionally floats. Lighting and the HUD belong to the playable renderer. Append `--install` to replace the player's embedded GLB and the matching authored layout after validation. Run `./play` to rebuild and play.
