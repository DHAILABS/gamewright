# Three-way authoring test (pilot)

Does an assistant build a small game faster, or more correctly, with gamewright than with plain Rust or Godot? This folder holds one pilot run from 14 December 2026: the protocol, the brief, the hidden checks, the three finished projects and the results.

**Result: all three were correct, and gamewright was the slowest.** Every session passed every hidden check in both rounds. The gamewright session took 25 minutes in total against 14 for plain Rust and 16 for Godot. It made 71 tool calls against 36 and 55, and wrote 1.6 times as much output.

A second gamewright session, run after the engine began writing a reference page into every new project, was again correct and was not cheaper: 87 tool calls and 146k output tokens against 71 and 135k. See [the second run](#second-gamewright-run-with-an-engine-reference).

A third session, told to start from that page and given two more sections in it, was correct and much cheaper: 47 tool calls and 98k output tokens. That is fewer calls than the Godot session's 55 and more output than either other stack's 83k. See [the third run](#third-gamewright-run-pointed-at-the-reference).

## Results

Round one built the game from `brief.md`. Round two applied `change.md` to the finished game.

| Stack | Round | Time | Tool calls | Output tokens | Hidden observations | Picture probes |
|---|---|---|---|---|---|---|
| Plain Rust | 1 | 9.0 min | 25 | 51k | 174 / 174 | 2 / 2 shots |
| Godot 4.8 | 1 | 9.1 min | 30 | 40k | 174 / 174 | 2 / 2 shots |
| gamewright | 1 | 15.4 min | 52 | 79k | 174 / 174 | 2 / 2 shots |
| Plain Rust | 2 | 5.0 min | 11 | 32k | 779 / 779 | 3 / 3 shots |
| Godot 4.8 | 2 | 7.3 min | 25 | 43k | 779 / 779 | 3 / 3 shots |
| gamewright | 2 | 9.9 min | 19 | 56k | 779 / 779 | 3 / 3 shots |

`results/summary.json` has the same numbers. `results/result-STACK-ROUND.json` is the judge's full output, and the three PNGs there are each project's picture of the level it had never seen.

By each builder's own count, tests included, the projects ended at 1,573 lines for plain Rust, 1,366 for Godot and 1,646 for gamewright.

## What the gamewright session spent its extra time on

It was not waiting for builds: build and run commands took about 2.6 minutes of its 15.4 in round one. It made 45 model turns where the others made 14, and 37 shell calls where they made 13 and 11. About half of those shell calls were not builds or runs: it was reading the engine's source to learn an API it had never seen. The brief's `./check` format is also not the starter's own `--check` route format, so the session wrote its own script runner beside the engine's.

It did use the engine for the window, input, the offscreen picture and a scenario test. The rules themselves are engine-free Rust in all three projects, so the engine could not save work there.

## Second gamewright run, with an engine reference

After the first run, `gw new` began writing `ENGINE.md` into every project: one page with the game trait, drawing, exact pixels and colours, and frames without a window. The engine also gained the calls the first session had to work around (`arcade::frame`, `Overlay::pixel`, `overlay::srgb`, `Input::holding`). One more gamewright session then got the same brief, stack paragraph and change request.

| Run | Round | Time | Tool calls | Model turns | Output tokens | Lines | Hidden observations | Picture probes |
|---|---|---|---|---|---|---|---|---|
| First | 1 | 15.4 min | 52 | 45 | 79k | 1,153 | 174 / 174 | 2 / 2 shots |
| Second | 1 | 24.7 min | 68 | 56 | 97k | 677 | 174 / 174 | 2 / 2 shots |
| First | 2 | 9.9 min | 19 | 15 | 56k | 1,646 | 779 / 779 | 3 / 3 shots |
| Second | 2 | 12.8 min | 19 | 17 | 50k | 954 | 779 / 779 | 3 / 3 shots |

**The reference did not make the session cheaper.** Round one took 16 more tool calls and 22% more output. Round two was level. The times do not compare: the second session ran alone, with its builds at low priority beside other work on the laptop.

What changed, from reading both transcripts call by call:

- **Engine source.** Nine calls in the first run read the engine's source, including the canvas, its shader and the font module. Seven did in the second, and those three files were not opened. It still read `arcade.rs`, `overlay.rs`, the scenario format and the manifest reader. The stack paragraph tells it to read `arcade*`, and the starter's `gamewright.json` and `route.json` sent it looking for what they require.
- **The last digit.** Both gamewright sessions spent calls reproducing the worked example to the last decimal: 11 in the first run and 18 in the second. The plain Rust session spent one and the Godot session none. The judge allows 0.6 units, so none of this was needed. In the second run the cause was `serde_json`, which by default reads a long decimal one step off.
- **Checking its own work.** The second session wrote a second implementation in Python and compared 3,300 generated scripts, and compared pictures pixel by pixel. That is about 490 lines kept outside the project, on top of the lines in the table. The first session checked far less.
- **Size.** The project itself is 42% smaller: 954 lines at the end against 1,646. The picture code no longer carries its own pixel arithmetic and colour conversion.

So reading source was never the larger part of the gap: it was 9 of 52 calls. With one run each, the difference between two gamewright runs (52 and 68 calls) is as large as the difference this test was built to find. The numbers are in `results/summary.json` under `gw-run2`, and the project is `projects/gw-run2`.

## Third gamewright run, pointed at the reference

Two things changed before a third session. The stack paragraph now says to start with the project's `ENGINE.md` and `README.md`, and to read engine source only where they leave a question open (`stacks.md`, "gamewright, from the third run on"). And `ENGINE.md` gained two sections: how to keep numbers exact (`f64` rules, `serde_json`'s `float_roundtrip`), and which of the starter's files a game may delete. The brief and the change request were the same.

| Run | Round | Time | Tool calls | Model turns | Output tokens | Lines | Hidden observations | Picture probes |
|---|---|---|---|---|---|---|---|---|
| Second | 1 | 24.7 min | 68 | 56 | 97k | 677 | 174 / 174 | 2 / 2 shots |
| Third | 1 | 13.9 min | 31 | 23 | 56k | 865 | 174 / 174 | 2 / 2 shots |
| Second | 2 | 12.8 min | 19 | 17 | 50k | 954 | 779 / 779 | 3 / 3 shots |
| Third | 2 | 7.1 min | 16 | 13 | 43k | 1,209 | 779 / 779 | 3 / 3 shots |

Over both rounds the third session made 47 tool calls and wrote 98k output tokens. The plain Rust session made 36 and wrote 83k, the Godot session 55 and 82k, and the two earlier gamewright sessions 71 and 135k, then 87 and 146k. Times still do not compare: this session also ran alone at low priority, beside engine builds.

Where round one's calls went, from the transcript:

- **Engine source.** Four calls: a listing of the source folder, then `arcade.rs`, `overlay.rs` and `font.rs`. The scenario format and the manifest reader were not opened, and the session deleted `gamewright.json`, `route.json` and the starter's art file early, as the page says it may.
- **The last digit.** One call at most. The session read numbers with `float_roundtrip` from the start and matched the worked example on its first comparison.
- **Checking its own work.** As heavy as the second run: a second implementation in Python compared on 860 scripts in round one and 700 in round two, and a pixel painter. That is 555 lines outside the project.

The session also reported one error in the page: it said text is placed by its top-left corner, and the engine places it by its baseline. That is corrected.

This is one run. The first two gamewright sessions differed by 16 calls in round one with little changed between them, and this one differs from the second by 37, so the direction is probably real and the size is not known. The numbers are in `results/summary.json` under `gw-run3`, and the project is `projects/gw-run3`.

## Protocol

1. Three fresh assistant sessions get `brief.md` word for word, followed by one paragraph from `stacks.md`.
2. Each session works alone in its own folder with one worked example, `example1/`. It may not open a window, read the other folders or see the hidden checks.
3. When a session reports it is done, `python3 judge.py PROJECT 1` runs five hidden input scripts through the project's `./check` and compares every observation with `reference.py`. It also runs `./shot` twice and probes the picture for the right colour at the player, the warden, each wall and the gate.
4. The same session then gets `change.md` and `example2/`: levels from a file, wardens that douse lanterns, and a dash. No result from step 3 is passed on. `python3 judge.py PROJECT 2` runs eight hidden scripts, three of them on `level2.json`, which the session never saw, and three pictures.
5. Recorded per session and round: wall time, tool calls, output tokens, hidden observations matched and picture probes matched.

`python3 make.py` regenerates `scripts/` and `expected/` from the reference rules. The projects under `projects/` are copies without build output or lockfiles. The gamewright project's `Cargo.toml` points at the checkout it was built against.

## What this can and cannot show

- One run per stack is an anecdote. A second run could reorder the times.
- The three sessions ran at once on one laptop, so wall time is the weakest number. Tool calls and output tokens are steadier.
- The task is small, 2D and fully specified, with machine-checked output and a picture made without a display. A perfect score from all three means the task was too easy to separate them on correctness.
- It says nothing about 3D, art pipelines, editors or long projects, where an engine is expected to earn its keep.
- `./play` was never opened, so whether each window works is not measured.
- The same model built all three. It has seen far more Rust and Godot than gamewright, which exists only in this checkout.

## What to try next

- A task where the engine should matter: a 3D room with a character, collisions, a camera and sound.
- More gamewright sessions with the third run's inputs, to learn how much of its saving repeats.
- Three runs per stack, one at a time.
