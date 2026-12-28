<!--
meshwright guide source: chapter "creatures", served by guide(topic="creatures").
title: Creatures and animation: bones, skeletons, lofted bodies, skinning, poses, clips, walk cycles, filmstrips, fur, hair, feathers, whiskers
guard: 1180
names: Bone Skeleton Section Pose Leg Clip PoseTurn PoseValue bone skeleton section loft pose clip
  leg walk .on .skin Groom FurPatch Feather groom fur_patch feather feather_row whiskers .fur
  .hair .feathers

Maintainers: new text on bones, skeletons, sections and lofts, skinning, poses, clips, legs and
walk cycles, filmstrips and the creature workflow belongs here (blended organic bodies go in
organic.md). Never edit docs/GUIDE.md: run `uv run python -m meshwright._guides` after editing.
Raise `guard:` by exactly the words you add; add new public names to `names:`. See core.md's header.
-->
# Creatures and Animation

**Use this when** making a character, creature, or asset with a skeleton or keyframed clips
(a rocking beam, a waving flag on bones, a walk cycle). For smooth blended
bodies read `organic` too; for blend shapes (morph targets) read `export`. Examples:
`examples/strider.py`, `examples/pump_jack.py`, `examples/toad.py` (library entry `toad`),
`examples/skeleton_duel.py` (two skeletons). For a person or a four-legged animal, `rigs` fits a
standard rig, binds the body and gives ready-made clips.

<!-- section: bones -->
## Bones, lofts, skinning, and clips

- `mw.bone(name, head, tail, parent=...)` (a `Bone`) and `mw.skeleton(name, *bones)` (a `Skeleton`): a rest-pose hierarchy,
  each bone from pivot `head` to `tail` (`bone.at(f)`: `0` head to `1` tail). Parts and bones share
  one namespace: call them `head_mesh` and `head_bone`. Exports glTF bone nodes and a `skin`.
- `shape.on(bone)` binds a `Part`, `Group` or `Socket` rigidly to `bone` (feet, armour, heads, jaws).
- `mw.loft(sections)` through `mw.section(at, width, height, round=...)`s (a `Section`; `round` `0` a
  chamfered rectangle to `1` an ellipse): a closed tube in place through non-crossing sections.
  **w runs along the asset's left-right, unless the path runs left-right (then it lies flat across
  the path).** `section(..., w_along="front")` names another direction.
- `loft.skin(*bones, blend=0.15)` weights a loft along a bone chain, blending within `blend` m of the
  joints; skinned and `.on()` parts of a skeleton export as one skinned mesh.
- `mw.clip(name, seconds, keys, loop=True)` (a `Clip`) maps times to `mw.pose(...)`s (a `Pose`):
  `mw.pose(arm=("right", 30), spine=[("up", 5), ("left", 4)], root=mw.Point(0, 0.02, 0))`. Each keyword
  takes a `PoseValue`: one `PoseTurn` (direction and degrees), a list of them, or a `Point`
  move (the root's in asset axes, another bone's in its parent's turned frame: `pelvis=[("right", 10),
  mw.Point(0, -0.04, 0)]` crouches). The word names the axis turned about (right-hand rule), not the
  tip's path: `("front", 95)` raises an A-pose left upper arm, `("up", 95)` swings it back. Turns
  apply at each bone's head; `pose.merge(other)` combines. With `loop=True`, omit the end key or
  match the start (`clip_loop` otherwise); pass via `mw.asset(..., clips=[...])`.
- `pose.plant(feet=["foot_l", "foot_r"], root=mw.Point(0, -0.15, 0)) -> Pose` **Use this when** a
  crouch, lunge or swing must keep the feet on the ground: it bends each foot's two-bone leg so the
  foot stays where it stands at rest (or moves it: `feet={"foot_l": mw.Point(0, 0, 0.3)}`). Clips
  add planted in-between keys.
- `mw.clip(..., loose=True)` or `mw.group(..., loose=True)`: pieces that part a little when moved
  (a skeleton's bones, chain links); allows `floating_when_moved` for that clip or group, with a
  reason if you pass a string.
- `mw.walk(skeleton, legs=[mw.leg(upper, lower, foot)], seconds=..., stride=..., lift=..., lands=...)`
  (each an `mw.Leg`, of bones or bone names): an in-place looping walk (24 keys/s, `.keys`/`.with_keys()`) by two-bone IK in
  each leg's rest plane. It moves only the legs (and `body_bob`, `body_roll`); a
  standard rig's `rig.clip("walk")` swings the arms too:
  - **`lands`**: a dict from each leg's upper bone name to its footfall fraction: `{"thigh_l": 0.0, "thigh_r": 0.5}`; for four legs 0, 0.25, 0.5, 0.75.
  - **`down`**: `0.55`–`0.70` keeps ground support while planted feet track back at `stride / seconds`.
  - **`stride`**: keep `0.5 * down * stride` inside leg reach so IK never clamps or slides.
- **Several characters:** `mw.asset(..., rigs=[rig_a, rig_b])` adds skeletons that no group
  carries; each has its own root and bone names (prefix them), and one clip may key bones of all.
  A skeleton inside a group moves, turns and scales with the group. A second copy of a figure:
  `examples/skeleton_duel.py`.
- Parts on bones or moved by clips cast no baked occlusion onto static parts (a figure walks away
  from its shadow); `mw.asset(..., bake_onto_static=True)` bakes it anyway.
- Viewers frame the rest pose, so a clip that jumps or travels needs a floor under the whole path
  or a wider frame.

<!-- section: fur -->
## Fur, hair, feathers and whiskers

**Use this when** making fur, hair, a mane, beard or bird: cards (small
alpha-cut strips) grown over a body part. Example: `examples/fox.py` (library entry `fox`).
- `body.fur(length, density, *, groom=None, color, tip=None, width=None, segments=None, patches=None, only=None, alpha="mask", seed, name)`
  A new part of `density` cards per m² (each `length` m, 2 to 4 segments) rooted on `body`, `color`
  at the root and `tip` at the tip; add it to the asset beside `body`. `only=[patches]` grows cards
  in those patches alone (a mane). Cards follow the body's bones. Tint the body darker than
  the fur so gaps read as depth. 10,000 to 15,000 cards per m² with `segments=2` covers a fox.
  Parts under 6 cm need density × length × width ≥ 3 (2 for hair)
  (`cards_sparse` names the density); give smaller parts a fur-coloured material instead.
- `body.hair(...)`: the same with long, narrow, drooping strands (a head of hair, a mane). On a
  small root (a plume's stalk) the strands follow `flow` and `droop` rather than its surface.
- Card parts move with `part.deform(lattice)`, each card kept whole on its root; other deformers
  (bend, twist) break them: reshape the body before growing, or comb with `groom(along=)`.
- `mw.groom(flow="down", *, lift=0.3, clump=0.3, curl=0.0, droop=0.0, spread=14.0) -> Groom`
  Combs cards toward a direction word or vector, or `away=`/`toward=` a point, or `along=` a
  path (a tail). `lift` 0 lies flat, 1 stands up; `clump` draws tips together.
- `mw.fur_patch(at, radius, *, length=1.0, density=1.0, color=None, tip=None, flow=None) -> FurPatch`
  In `patches=[...]`: a round region with factors of length and density (`density=0.0` leaves a
  nose bare), its own colours (a white chest, black stockings) or its own flow.
- `mw.feather(length, width, curve=0.0, *, color, tip) -> Feather`, then `body.feathers(feather, density, groom=...)`
  for overlapping feathers over a body, or `mw.feather_row(feather, along=path, count, toward="back", up=None, lengths=(1.0, 0.6), fan=0.0, on=None, lift=0.0)`
  for a wing edge or tail fan. `toward` is the way every feather points; `up` turns its face about
  that axis (default: away from the centre line); `fan` spreads
  feathers in the plane of their faces, in degrees across the row. `on=body` lays the row along
  the body's surface and binds it to its bones; `lift` (0 to 1) stands it off by up to 90°.
- `mw.whiskers(at, *, toward="left", count=5, length=0.06, spread=24, droop=0.25)`: thin tapered
  tubes, mirrored across x = 0; put them `.on(head)`.
- Styles: realistic and painted draw cards with an alpha-tested strand atlas (`alpha="blend"`
  for soft edges at a sorting cost); toon and flat draw a few large outlined tufts, which on a furry body read as scales (use painted for fur); neutral exports
  the alpha mask only. The budget counts card triangles; `report.json`'s `"cards"` lists each card
  part's count and lengths.

**Filmstrips & making a creature:**
- Each clip writes `<name>_<clip>_film.png` (ortho-left frames over front-left frames, times
  printed). Clips never appear on the sheet; `--render "film <clip>"`
  renders one alone and MCP `build` returns paths in `files["films"]`. `"film strike: keys"` shows
  the clip's key times and `"film strike: 16"` 2 to 32 even frames, in rows of eight.
- **Creature workflow:** for people or quadrupeds start from `rigs`; by hand, build the skeleton and body loft first and check the sheet; add legs (knees
  bent slightly in their rest plane) and rigid `.on(bone)` head/foot parts overlapping joints; then
  add `walk` and `stand` clips and check the filmstrips.
