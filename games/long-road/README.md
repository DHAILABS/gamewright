# The Long Road

Carry the last ember from Goldfinch to the Vault of Noon. Take the wind cart, swim through the flood and follow the brass rungs up the mountain. There are 14 encounters and 37 optional lights. The fox can show you the way.

Launch `play` or `play.exe` in the extracted folder. From source use `cargo run --locked` in this directory. Add `--quality low` to the executable for smaller GPUs. In Cargo use `cargo run --locked -- --quality low`.

- Walk along the road with W and S. Use A and D to collect the hovering lights. Shift runs.
- Arrow keys rotate and tilt the camera. W also swims and climbs. The cart drives itself.
- Tap E to interact, 1 to cast Ember or 2 to cast Frost when the prompt appears.
- F5 saves the solo game to `road-save.json` in the working directory. F9 resumes. R starts over. Escape quits.
- Edit `road.json` in the working directory during play to adjust lighting, fog distance, wind and camera distance. Invalid settings leave the current scene intact.

For a local party run `./play --serve` in one terminal. In two more terminals start `GW_ROAD_SERVER=127.0.0.1:38750 ./play`. In PowerShell set `$env:GW_ROAD_SERVER="127.0.0.1:38750"` before launching each game. Progress belongs to each traveller. Other players appear within 18 metres. Saves and restarts are solo features. This test uses trusted processes on one computer.

## Automated checks

- `./play --check` runs the whole game without graphics and prints the journey and encounter ticks.
- `./play --network-check` starts a separate server, simulates 12 clients through loss and reordering, then closes the server.
- `./play --quality low --benchmark --fps 60 --frames 37440 --trace road.jsonl` measures 624 seconds of game time. The benchmark runs as quickly as possible. Add `--record frames` for PNGs if you have sufficient disk space.
- `GW_ROAD_RATE=10 ./play --record tour --frames 64 --fps 1` samples the whole route every ten game seconds. Only scripted play accepts this speed setting.
- `./play --score music.wav 624` exports stereo audio for the same journey at normal speed.

The fox and spruce use the original Gamewright wilderness recipes. The standalone package includes font notices and a dependency inventory.
