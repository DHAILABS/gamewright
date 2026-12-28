# Character acceptance ledger

17 December 2026 · [Runtime baseline](PRODUCTION.md) · [Engine checks](ENGINE-CHECKS.md) · [Thresholds](../tools/character_checks.py)

**All eight measured areas and the automated ten-minute tavern replay passed together.**
The baseline at `83c2317` had 14 relevant tests and no qualified areas.
The targets below are unchanged. [Play The Copper Hart](COPPER-HART.md),
[compare two camera angles](hart-review.html), [inspect the ferry](media/night-crossing.html)
or read the [review records](character-reviews/). The [archived report](character-run.json)
contains all 14 stages, timings, trace digests and checkpoint hashes. The
report refers to local artifact paths. Rerun the check to create new footage.
The source digest precedes a whitespace cleanup on a blank line of the
tavern shader. After rebuilding, the full front-camera trace and all 21
saved frames matched the archived run byte for byte.

## Results on 17 December

| Area | Observed in the native run | What the result covers |
|---|---|---|
| Rendering | Four independent rigs, zero mismatches in eight solo comparisons | Two poses swapped while two remained fixed, with a removal and a respawn |
| Locomotion | 556 foot plants, 3.79 mm maximum slide | Six bodies, a rotating and translating support, steps, slope and teleport. A saved schedule checks for lost contacts |
| Face | 59 ms p95, 61 ms maximum across 47 marks on ten held-out lines | 21 stressed vowels plus 26 closures and releases in synthesized English |
| Interaction | 30 handoffs, six cancellations, zero ownership errors, 0.00 mm measured socket error | Wrist sockets during held contact. The solver does not fit each finger to the mug |
| Secondary motion | 132 simulated seconds, zero unstable frames or persistent penetrations | Combined time at 30, 60 and 90 Hz. Checks constrained points against body capsules |
| Residents | 288 interruptions, zero duplicate claims or stuck residents | Interruptions count individual residents responding to 16 disturbances |
| Direction | 16 branch runs, zero cue errors or camera collisions | Authored conversation branches and a head and torso clearance test |
| Crowd | 32 visible rigs in every measured frame, at least 39 pixels per rig | 1,800 measured frames after 32 warm-up frames, with a second pass for opaque visibility |
| Tavern | 36,000 ticks compared, 60 successful restores, zero divergences | 20 scripted visits, 80 threshold crossings and 20 deliveries. A separate 24-second input tape exercises a blocked approach and cancellation |

### Crowd timings

Radeon 680M on Linux, 1280×720 Economy with 58% internal width and height.
The viewer package used optimization level 2. The process peaked at 112.3 MiB
resident memory. GPU allocations are outside that figure. CPU and GPU work overlap.

| Time in ms | Median | p95 | p99 |
|---|---:|---:|---:|
| Frame | 8.09 | 12.64 | 15.26 |
| CPU submission | 4.48 | 6.99 | 8.90 |
| GPU passes | 6.90 | 10.56 | 11.91 |

An earlier unoptimized run exceeded both frame budgets at 41.3 ms p95 and
55.8 ms p99. A later camera passed projection checks while a bystander hid a
resident for 89 frames. The check now repeats the camera and joint trace with
[rig colours](media/hart-ids.png) and counts pixels after depth testing. The
wide shot measures all 32 actors together. The separate player route exercises
close approaches and detail changes.

### Review scope

The [review page](hart-review.html) shows a corrected camera collision at
frame 450 and a cloth shading fault at frame 540. Both 20-second takes played
at normal and quarter speed in Chrome. Visual inspection used sampled frames,
including close inspection of the turns, contacts and cuts. The player film
uses two alternating input routes with the free camera. No person independently
played for ten minutes. The [additional inspection](../examples/hart-inspect.py)
checks the delivered recording and samples the interior of each visit since
the 30-second checkpoints land at the door. Both streams ran for 600 seconds.
All 18,000 video frames decoded, with no identical consecutive frames in the
80×45 luma check. See the [100 interior samples](character-interiors.json)
and [20 visits at the transfer tick](media/hart-visits.jpg). The alternating
turn often takes the cup out of view. Use the two directed cameras to inspect
the grip. The tall tower rig also drives
[an independent moving-deck example](../examples/crossing/).

The results apply to these scenarios. They leave natural speech, finger-level
contact, cloth self-collision and arbitrary crowd navigation unqualified.

## Reproduce

[Prepare the assets and native viewer](COPPER-HART.md#prepare-a-clean-checkout).

Run the dedicated check from the repository root.

```sh
python3 -B tools/check-engine.py --characters
```

The command exits nonzero while work remains. Read `character_issues` and
`checks` in the printed archive under `target/engine-check/history/`. Each
invocation starts fresh. A normal engine test run does not confer character
qualification.

## What must work

Use the same engine APIs for the test fixture and the game. Exercise a short,
an average and a very tall hunched Meshwright body where applicable. Run each
route in both directions and vary the order of interruptions. Keep a separate
input recording that was never used for tuning.

| Area | Scenario and failure to expose | Minimum evidence |
|---|---|---|
| Rendering | Pose four characters independently, including two copies of one mesh. Freeze one, animate the other, swap their draw order, hide one, then respawn it. Inspect skin, eyes, hair, morphs, shadows and motion history. | Four independent rigs. Zero frames where one actor changes another’s pose. |
| Locomotion | Start, turn, stop, back up and change speed on stairs, slopes and a moving platform. Interrupt a turn and teleport. | At least 100 planted intervals. At most 20 mm of slide per plant in support space. Use annotated contact intervals so dropping a lock cannot hide drift. |
| Face | Generate lip motion from unseen voice recordings. Compare closures and releases with independently timed reference marks. Interrupt speech and redirect the gaze. | Ten held-out lines. The 95th percentile of absolute timing error is at most 100 ms. Missing expected marks fail the scenario. |
| Interaction | Transfer a mug between characters of different heights. Move it during the reach, cancel at contact, drop it and pick it up. Also test a door, a chair and a two-handed grip. | 30 completed transfers plus cancellation cases. At most 15 mm error at held contact points and zero duplicate or lost owners. |
| Secondary motion | Turn, sprint, sit, change wind and collide while wearing a cloak, hair and equipment. Vary the frame rate and teleport. | 120 simulated seconds. No unstable frames or body penetration deeper than 10 mm lasting over 100 ms. |
| Residents | Interrupt work, compete for the last chair, block a doorway, react to breaking glass and resume after a reload. | 30 interruptions. No duplicate reservations or residents left without progress or an explicit fallback after 10 seconds. |
| Direction | Interrupt a line, choose another speaker, walk into a shot, skip during a cut and regain control. Test branching dialogue, captions and camera clearance. | 12 branch runs. No omitted, duplicated or late-cancelled cues and no camera collisions. |
| Crowd | Move through 32 visible animated people. Change detail levels and approach the nearest actor. Check for frozen faces, gait jumps and sudden changes in clothing. | 1,800 measured frames after warmup at 1280×720 Economy on the Radeon 680M. Frame time p95 ≤ 33.34 ms and p99 ≤ 50 ms. Report CPU, GPU and peak memory separately. |

## Original failure at 83c2317

[Torvald](TOWER.md) uses a 56-joint GLB, including the root. The humanoid
map omits that root. Originally, both instances of one mesh read the same
joint indices from a shared 96-matrix pose within a submission. The
[world shader](../tools/world-viewer/src/cinema/world.wgsl) now passes an
instance-specific palette offset to [skin](../tools/world-viewer/src/cinema/geometry.wgsl).

With the tower assets prepared, run `python3 games/tower/check.py captures/tower`
in the NumPy environment. At frames 120 and 369 the rig-local right hand
positions differ by 391 mm. This is a measurement of the 841-pose source track.
The rendering test must display both poses concurrently, measure each against
its own single-actor reference, and repeat with one pose held fixed. Moving
both hands together must fail even if the distance between the actors is right.

## Closing an area

1. Record the gap, the relevant approach in other engines and the intended API.
   Capture a failing input. Preserve it as a regression case. Show that the
   check detects an intentionally broken result such as a released foot lock.
2. Implement the behaviour in the engine. Drive it from a second scene with
   different assets. Provide an editable example and document its limits.
3. Register a `cast-<area>` stage in the character selection in
   [check-engine.py](../tools/check-engine.py). The stage runs the scenario,
   checks the invariants above and returns the named measurements in
   [TARGETS](../tools/character_checks.py). Hash the deterministic motion trace
   as `motion_sha256`. Archive distinct camera checkpoints with `verify_png`.
   Retain the inputs, trace, timing data and uncut footage alongside the run.
4. Inspect the whole movement at normal speed and quarter speed from multiple
   angles, including an uncontrolled player camera. Record defects with frame
   numbers, correct them and repeat the same input. Compare before and after.
5. Write `docs/character-reviews/<area>.json` with the stage's `captures` map
   and `motion_sha256`. Include observations in `normal_speed` and `slow_motion`,
   a `failure_case` with reproduction steps, the second consumer under `reuse`,
   remaining `limitations` and an `open_issues` list. New captures or changed
   motion invalidate the review. An unresolved defect keeps the area open.

The checker enforces measurements and the presence and currency of review
records. Visual judgement, scope and whether a second game can use the API
still require inspection. Report those findings alongside the numbers. If a
budget changes, document the reason and retain the previous result.

## Final integration

The separate `cast-tavern` scenario requires ten minutes of free play with
player-controlled movement and camera. Enter in the rain, interrupt a drink
order, move a chair, disrupt a conversation, drop a glass, leave and return.
Save and restore during a handoff, a dialogue choice and a crowd reaction.
Replay the inputs and require zero gameplay state divergences. Apply the same
review process to the whole run. The batch stays open until all eight areas
and the tavern pass together on stable sources.
