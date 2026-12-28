# Change request for Lantern Run

Thanks. Three changes, all in the same project. The same ground rules apply: no windows, stay in your directory, hidden scripts will score the result.

## 1. Levels come from a file

Move the level into `level.json` in the project root and load it at start. `./check`, `./shot` and `./play` take an optional last argument naming another level file: `./check SCRIPT.json OUT.json LEVEL.json`. The format:

```json
{"arena": [320, 180], "start": [20, 90], "lives": 3,
 "walls": [[100, 0, 10, 110]], "lanterns": [[60, 30]],
 "wardens": [{"a": [250, 20], "b": [250, 120], "speed": 1.0}],
 "gate": [300, 10, 14, 30]}
```

A level can have any number of walls, lanterns and wardens. Every warden starts at `a` heading for `b` and moves `speed` units per tick along each axis toward its target, stopping on it. `example2/level.json` is the level you already built and must stay the default. `example2/sample-level.json` is a different one.

## 2. Wardens douse lanterns

After the player has lit lanterns in a tick, every lit lantern at `(lx, ly)` goes dark again if any warden at `(wx, wy)` has `|wx − lx| ≤ 5` and `|wy − ly| ≤ 5`. The gate is open only while every lantern is lit, and closes again when one goes dark. The player is caught by overlapping any warden.

## 3. Dash

A new key, `dash` (Space in the window). At the start of each tick, before the player moves:

1. If the cooldown is above 0, it drops by 1.
2. If `dash` is held, was not held on the previous tick, and the cooldown is 0, a dash starts: 10 dash ticks, and the cooldown becomes 45.
3. If dash ticks remain, this tick's step is 4.5 instead of 1.5 and one dash tick is used up. The 0.7071 factor still applies to diagonals. The blocking rule is unchanged, so a dash can stop short of a wall.

Being caught ends the dash but leaves the cooldown alone.

## Observations change

Each observation now looks like this:

```json
{"tick": 12, "player": [38.0, 90.0], "wardens": [[250.0, 32.0]], "lanterns": [false, false, false, false],
 "lit": 0, "lives": 3, "state": "playing", "time": 12, "dash_ready": true}
```

`wardens` replaces `warden`. `lanterns` lists each lantern in level order. `dash_ready` is true when the cooldown is 0 after the tick.

The full tick order is now: cooldown and dash, player move, wardens move, lanterns light, wardens douse, caught, gate.

`example2/script.json` is a worked example. `example2/expected-default-level.json` is its result on the default level and `example2/expected-sample-level.json` its result on the sample level.

Reply as before: what you changed, how you verified it, what is unfinished or unverified, and source lines now.
