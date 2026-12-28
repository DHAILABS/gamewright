# Build a small game: Lantern Run

Build this game in the current directory, using only the stack named at the end. Work on your own until it is done. Nobody will answer questions, so make a reasonable choice where the brief is silent and note it in your final report.

## Rules of the game

The arena is 320 × 180 units. The origin is the top-left corner, x grows to the right and y grows downward. The game advances in fixed ticks, 60 per second. Rectangles are written `[x, y, w, h]` with `x, y` the top-left corner.

- **Player**: a 10 × 10 square, positioned by its centre. Starts at (20, 90) with 3 lives.
- **Walls**: `[100, 0, 10, 110]`, `[200, 70, 10, 110]`, `[140, 85, 30, 10]`.
- **Lanterns**: points at (60, 30), (150, 150), (150, 40), (260, 150). All start dark.
- **Warden**: a 10 × 10 square, positioned by its centre. It patrols between A = (250, 20) and B = (250, 120), starting at A and heading for B.
- **Gate**: `[300, 10, 14, 30]`. It is closed until every lantern is lit.

Two rectangles overlap when, on both axes, the distance between their centres is strictly less than half the sum of their sizes. Rectangles that only touch do not overlap.

Each tick while the state is `playing`, in this order:

1. **Player moves.** `dx` is 1 if `right` is held, minus 1 if `left` is held. `dy` is the same for `down` and `up`. Opposite keys cancel. The step is 1.5 units, multiplied by 0.7071 when both `dx` and `dy` are non-zero. First try x: if the player square at `(x + dx × step, y)` stays inside the arena and overlaps no wall and no closed gate, move there. Otherwise x does not change at all. Then try y the same way from the new x.
2. **Warden moves** 1.0 unit toward its current target. If that would pass the target it stops on it. When it stands on the target, the other end becomes the target.
3. **Lanterns.** A dark lantern at `(lx, ly)` lights when `|px − lx| ≤ 5` and `|py − ly| ≤ 5`.
4. **Caught.** If the player and warden squares overlap, the player loses a life and returns to the start position. At 0 lives the state becomes `lost` and the tick ends here.
5. **Gate.** If every lantern is lit and the player square overlaps the gate, the state becomes `won`.

`time` counts the ticks simulated while the state was `playing`. Once the state is `won` or `lost` nothing moves and `time` stops.

## What to deliver

Three executable files in the project root. All of them must work when run from the project root.

### `./check SCRIPT.json OUT.json`

Runs the game without a window and without a display server, as fast as it can, and writes observations.

`SCRIPT.json` looks like `{"inputs": [{"from": 1, "to": 12, "keys": ["right"]}], "observe": [0, 12, 25]}`. Ticks are numbered from 1. An input entry holds its keys down during ticks `from` to `to` inclusive. Entries may overlap, and then all their keys are held. Keys are `left`, `right`, `up`, `down`. `observe` lists tick numbers in rising order. Tick 0 means the starting state.

`OUT.json` must be `{"observations": [...]}` with one object per observed tick, describing the state after that many ticks:

```json
{"tick": 12, "player": [38.0, 90.0], "warden": [250.0, 32.0], "lit": 0, "lives": 3, "state": "playing", "time": 12}
```

Positions are compared with a tolerance of 0.6 units. Everything else must match exactly. `example1/script.json` and `example1/expected.json` are a worked example.

### `./shot SCRIPT.json OUT.png`

Runs the script like `./check`, then writes a 640 × 360 PNG of the game after the last observed tick, at 2 pixels per unit. It must work with no display server: `DISPLAY` and `WAYLAND_DISPLAY` are unset when it is run. It must draw the same picture the window shows.

Draw in this order with these exact colours: background `#14161C`, walls `#5B6C7D`, the gate `#7A4E2D` while closed and `#6BCB77` when open, each lantern as a 4 × 4 unit square centred on its point in `#FFE9A8` when lit and `#3A3F4B` when dark, the warden `#D1495B`, the player `#F2C14E`. A HUD showing lanterns lit, lives and time in seconds is drawn last and must stay inside the bottom-left 120 × 8 units. When the state is `won` or `lost`, say so in the HUD.

### `./play`

Opens the game in a window and runs it at 60 ticks per second. Arrow keys and WASD move, R restarts, Escape quits. **Do not open a window while you work**: the machine's screen is in use by someone else. Unset `DISPLAY` and `WAYLAND_DISPLAY` in every command you run. Make sure `./play` builds and would start; do not run it.

## Ground rules

- Stay inside this directory, apart from the tools and references your stack section allows. Do not read any other directory under `~/.cache/gamewright-authoring`, and nothing under `/tmp`.
- You will be scored by hidden scripts through `./check` and `./shot`, on other input scripts than the example. Correct rules matter more than polish.
- A follow-up change request will come after you finish, so leave the code in a state you can extend.
- When done, reply with: what you built, how you verified it, anything you did not finish or could not verify, and the number of source lines you wrote.
