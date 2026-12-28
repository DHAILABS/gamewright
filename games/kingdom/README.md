# The Living Kingdom

An original Gamewright demonstration. Restore the bells of the orchard, river, summit and harbour. Your courier starts in the market. Walk north to the book-lined guildhall to accept the charter.

Launch `play` or `play.exe` in the extracted directory. From source run `cargo run --locked` here. Use `--quality low` for a smaller GPU. Cargo passes game options after a second double dash.

- WASD travels relative to the camera. Left and right arrows turn it. Hold Shift to run.
- Follow the compass and the distance. E talks, trades, mounts and dismounts. Use 1 at a blue seal and 2 to ring a bell. Walk into the river to swim. The ridge changes your gait automatically.
- I opens the satchel with its moving light map. L switches some interface labels between English and Norwegian. Story text is English.
- F5 saves `crown-save.json` in the current directory. F9 resumes. R restarts. These three keys are solo controls. Escape exits.
- SDL2 is optional. The first detected controller uses the left stick to move and the right stick to turn. A interacts, B runs and X and Y cast. Back opens the satchel. Drag in the left half of a touch surface to walk. Touch the right half for interaction or the two spells, from left to right.

## Private parties

Each participant sets the same `GW_KINGDOM_KEY` in their environment. Use a fresh random secret of at least 32 bytes. The host runs `./play --serve 127.0.0.1:38751` and clients set `GW_KINGDOM_SERVER=127.0.0.1:38751` before starting the game. For a trusted LAN use the host's local interface address in both places. Give every player a different positive integer `GW_KINGDOM_PLAYER` to rejoin on the same machine within two minutes. Otherwise a fresh ID is chosen.

The UDP server tracks independent quest progress, accepts player input and sends positions of up to 16 nearby peers. All participants holding the shared key are trusted. Messages are authenticated and readable on the network. There are no accounts or persistent server saves. Keep this preview off public networks.

## Checks

- `./play --check` runs the 34 stops and prints the encounter ticks.
- `./play --network-check` runs a separate local server with 48 simulated clients.
- `./play --debug charter 1` breaks after granting coins and before dialogue.
- `./play --quality low --benchmark --fps 30 --frames 36001 --trace day.jsonl` records a full twenty-minute day including the initial frame.
- `GW_KINGDOM_RATE=60 ./play --quality low --record tour --fps 1 --frames 21` captures one image per simulated minute.
- `./play --score intro.wav 0 150` writes five seconds of stereo music and cues starting at tick zero. The last argument is duration in ticks.

The game shares the original architecture kit with The Long Road. Its scenery, horse, stag, boats and chime are generated from original designs. The chime uses mono IMA ADPCM. No external media player is needed. Optional SDL2 is supplied by the host. See the package inventory and notices. This build is unsigned and private.
