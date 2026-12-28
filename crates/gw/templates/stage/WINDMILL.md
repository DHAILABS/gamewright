# Harbor Mill

Click or press Space to change the wind. Press Escape to exit.

In an exported archive, run `./play` or `play.exe` from the extracted directory.
Use `./play --capture checks/0.json harbor.mp4` to record the bundled route.

In the source project, run `gw run` to play.
Use `gw run -- --quality low` for a single-sample view without the extra HDR reflection pass.

The mill is a Meshwright asset. The project includes the cooked GLB and its source in
`harbor_mill.py`. The game runs offline. Inspect the axle with `gw inspect harbor_mill.glb`.
Look for the origin on the Sails group. Its children rotate together, while Tower stays put.
The player samples the group at the gameplay angle so a gust changes the sail speed.

Run `gw check` to test both input paths without a GPU. Use `gw record frames` for the
four checkpoints or `gw record --video harbor harbor.mp4 --fps 30` for six seconds
of motion and stereo bells. Video encoding needs FFmpeg with libx264 and AAC on PATH.
The grade and material setup are in `src/main.rs`. Search `gw api bloom` for the setup order.
