# The Signal House

Move with WASD and hold Shift to walk. Q and Z orbit the camera. Press E near the keeper, collect the amber, strike the sentinel twice, open the door and light the signal. Press E near the rail to vault or near the crate to lift it with both hands. Press E again to release the crate. F5 saves and F9 loads. R restarts and Esc exits.

## Editing a world

Run `gw check` for a display-free replay, `gw run` to play, `gw profile` for per-pass GPU measurements and `gw record` for a movie with speech. Recording requires ffmpeg. `gw export` builds a desktop player and replays the route in the extracted archive. Extract the entire archive to play. Linux needs X11 or XWayland.

* Set the scene pages, speed, interactions and weather interval in `world.json`. The small page budget deliberately exercises eviction. Raise it when adding models. Use `gw cook` to prepare GLBs.
* In `render.json`, assign material slots by object or prop ID in `surfaces`. Try changing `ground` to `stone`, or edit the `soil` graph in `surfaces.json`. Positions use metres with Y up. Add any external material documents or texture paths to `assets` in `render.json`.
* `quality` selects `economy` or `full`. `scale` sets the maximum internal resolution as a fraction of each output dimension. Remove `target_ms` for fixed resolution. Recordings always use the configured scale. `GW_RENDERER=software` selects the simpler CPU view for diagnostics.
* Bind a rig to `player`, a guide or a foe in `actors`. Each character has its own pose even when it shares an actor file. The same 60 Hz `stride.json` drives both body sizes. Keep `motion-license.txt` with the adapted walk and run cycles.
* For voiced dialogue, set the line in `world.json` and associate its speaker ID with a raw signed 16-bit little-endian mono 16 kHz PCM file in `speech`. Keep each clip within a minute. Speech playback and facial motion use the same clip.
* Add every new project asset to `sources` in `gamewright.json` for packaging. The desktop checks data files every half second. Invalid edits leave the previous scene running. Rebuild after Rust changes.
