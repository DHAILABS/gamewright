<!--
meshwright guide source: chapter "rigs", served by guide(topic="rigs").
title: Standard rigs: humanoid and four-legged skeletons from landmarks or a size, automatic skinning, ready-made clips and motion checks
guard: 766
names: rig person Person

Maintainers: new text on the standard rigs (mw.rig), automatic weights (rig.bind, part.skin(rig)),
the ready-made clips and their dials, and the motion and skin checks belongs here; hand-made bones,
lofts, poses and clips stay in creatures.md. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Standard Rigs

**Use this when** a person, monster or quadruped should move: fit a rig, bind, take clips (or `mw.person`). Hand-made bones: `creatures`. Examples: `examples/rig_troll.py`, `examples/rig_elf.py`, `examples/rig_wolf.py` (library `rig_troll`, `rig_elf`, `rig_wolf`).

<!-- section: fit -->
## Fit a rig

- Rigged `Person` (`mw.person`): `mw.asset("smith", p, clips=[p.clip("walk")])` (`p.body`, `p.rig`). Adults only. `age` defaults to 25 and must be at least 18, including in shape keys. Anatomy is off by default. Enable it with `anatomy=True` (`penis=` 0..1; `areola_size=`, `nipple_size=`, `nipple_projection=`, `nipple_ratio=`, `areola_color=`, `nipple_color=`). Women: `pregnancy=`, `bust_shape=` (`"round"`, `"teardrop"`, `"conical"`, `"torpedo"`, `"slender"`, `"shallow"`, `"wide-set"`, `"close-set"`, `"east-west"`) or `bust_*` dials, `bust_asymmetry=`, `seed=`. `regions=` pulls regions (`size`, `width`, `length`, `depth`, `girth`, `move`), e.g. `regions={"head": {"width": 1.6}}`; past-range: `beyond_human`.
- Face dials (`regions=`, 39-point `p.face_landmarks`): `forehead`, `brows`, `cheekbones`, `chin`, `eyes`, `nose_bridge`, `nose_tip`, `nostrils`, `lips`/`lip_upper`/`lip_lower`, `mouth_corners`, `ear_lobes`, `ear_tips`, plus `angle`, `curve`, `square`, `fold`, `point`, `flare`, `fullness`; group `move` mirrors `x`.
- Expressions (`expressions="standard"` default; `"vrm"`, `"none"`, or list): 15 sparse keys (`happy`, `angry`, `sad`, `relaxed`, `surprised`, `afraid`, `disgusted`; `blink`, `blinkLeft`, `blinkRight`; `aa`, `ih`, `ou`, `ee`, `oh`) on bodies and `follow_skin=True` parts (`report["person"]["face"]["expressions"]`). `p.face_rig` gives eye centres and forward axes in `Head` (`±30°` yaw, `20°` up, `25°` down; ~1/3 upper-lid follow). Dialogue: set feeling `0..1`, timer `blink`, drive `aa`–`oh`, turn `LeftEye`/`RightEye` to camera.
- Clothes: `p.bind(part, follow_skin=True)` pushes outside skin and skins it (`over=`, `regions=`, `push=`, `push_limit=`, `bone=`, `seat=`/`anchor=`, `covers=`/`side=`). `p.fit(garment, clips=...)` reports `by_clip`, `by_key`, `worst_simultaneous`, `distortion`, `coverage`, `push`, `seat`, `ground`; warnings `garment_pokes_through`, `rigid_part_bends`, `stiff_part_stretches`, `attachment_slips`. `mw.asset(..., fit=report)` reuses fits.
- Shape keys: `morphs={name: {setting: value}}` takes layout-preserving `person()` settings (refuses `sex`, `anatomy`, `detail`, `fingers`). `morphs="stepped"` creates eight keys for age, weight and muscle. `follow_skin=True` parts inherit keys. Moved bones export `extras.joint_offsets`; `report["person"]["keys"]` logs bytes, symmetry, offsets.
- `p.hand("right", "grip", diameter=0.03)`: fingers-only (`"fist"`, `"open"`, `"point"`, `amount=`). `p.clip("prayer")`; `p.clip("kneel", side="right", rear_foot="toes"|"flat")`.
- `mw.rig.humanoid(*, height=None, build="average", pose="T", name="rig", <landmarks>=None, mirror=True) -> Skeleton`
  Pass `height=` or landmarks (`hips`, `neck`, `head`, `shoulder`, `elbow`, `wrist`, `knee`, `ankle`, `toe`, `hip`, `thumb`, `fingers`). Godot `SkeletonProfileHumanoid` bones under `Root`: `Hips`, `Spine`, `Chest`, `UpperChest`, `Neck`, `Head`, `LeftEye`, `RightEye`, `Jaw`, `Left...`/`Right...` `Shoulder`..`Toes`. Left (+X) mirrors right; `build=` (humanoid: `"average"`, `"slender"`, `"stocky"`, `"heavy"`) fills omitted landmarks; `thumb=`/`fingers=` add fingers; `pose="T"|"A"`.
- `mw.rig.quadruped(*, height=None, build="average", name="rig", <landmarks>=None, mirror=True) -> Skeleton`
  (alias `four_legged`; `height=` at withers, `build=` `"average"`, `"slender"` or `"heavy"`; landmarks in `guide(topic="rigs/landmarks")`): head +Z; `Root`, `Hips`, `Spine1`..`Chest`, `Neck1`..`Head`, `Jaw`, `Tail1`..`Tail4`, `Left...`/`Right...` hind/front legs.
- Bad landmarks raise `mw.rig.Error`; straight joints nudge toward their fold.

<!-- section: landmarks -->
## Four-legged landmarks

Landmarks `(x, y, z)` scale by `height=` (`x` ×0.85 `slender`, ×1.35 `heavy`; `z` ×1.05/1.1). Give left (+X); right mirrors. `knee` is the hind knee (`stifle`); `carpus` and
`wrist` are one front joint.

| landmark | sets | default |
|---|---|---|
| `hips`, `withers` | `Hips` head, `Chest` tail | (0, 0.95, -0.5), (0, 1, 0.3) |
| `head`, `nose` | skull centre, muzzle tip | (0, 1.08, 0.78), (0, 0.98, 1.06) |
| `tail_root`, `tail_tip` | `Tail1` head, `Tail4` tail | (0, 0.93, -0.64), (0, 0.45, -1) |
| `hip`, `stifle`, `hock`, `hind_foot` | `LeftThigh`, `LeftShin`, `LeftHindFoot`, `LeftHindToes` heads | (0.14, 0.8, -0.52), (0.15, 0.5, -0.38), (0.14, 0.24, -0.62), (0.14, 0.05, -0.58) |
| `shoulder`, `elbow`, `wrist`, `fore_foot` | `LeftUpperArm`, `LeftForearm`, `LeftFrontFoot`, `LeftFrontToes` heads | (0.15, 0.7, 0.4), (0.15, 0.48, 0.3), (0.14, 0.18, 0.36), (0.14, 0.05, 0.38) |

`rig.bone("LeftShin").head` reads a fitted joint.

<!-- section: bind -->
## Bind the body

- `rig.bind(*parts) -> Part | list` (or `part.skin(rig)`): automatic bone-heat weights (≤ 4 bones/vertex, normalised); surface-following separates limbs.
- Rigid pieces: `.on(rig.bone(name))`. Fur/hair cards follow skin.

<!-- section: clips -->
## Ready-made clips

- `rig.clips(names=None, **dials)` / `rig.clip(name, **dials)`.
  Humanoid (`mw.rig.HUMANOID_CLIPS`, `p.clips()`): `idle`, `walk`, `run`, `jump`, `crouch`, `attack`, `hit`, `die`, `sit`, `wave`.
  People (`mw.rig.PEOPLE_CLIPS`, `p.clips("all")`): adds `kneel`, `sit_down`/`sit_idle`/`stand_up`, `sit_drink`/`sit_pour` (`table_height`, `cup_at`/`jug_at`, `cup_path`/`jug_path`), `chop`/`dig`/`hammer`, `talk`, `carry_idle`/`carry_walk`/`carry_one_idle`/`carry_one_walk`, `cast`, `shove`/`pushed`/`pushed_down`/`push_walk`.
  Face (`mw.rig.FACE_CLIPS`, `p.clips("face")`): `blink` (`seed=` jitter), `talk` (`aa`–`oh` + `Jaw`; `face_only=True`), one-shots `smile`, `frown`, `angry`, `sad`, `surprised`, `afraid`, `disgusted`, `look_around`; additive over body clips, writing `extras.meshwright.active_morphs`.
  Quadruped (`mw.rig.QUADRUPED_CLIPS`): `idle`, `walk`, `trot`, `run`, `sit`, `lie`, `attack`, `hit`, `die`.
- Dials: `speed` (0.25..3), `weight` (0..1), `energy` (0..1), `handed`, `travel=True`, `seat_height`/`seat_depth`, `table_height`/`cup_at`/`jug_at`/`steady`, `load_width`, `force`, `direction`, `effort`, `strength`, `seed`.
- `clip.extras` (glTF `animations[i].extras`, `report["clips"]`): `speed_mps`, `grips`, `events`, `seat_point`, `displacement_m`, `cup_path`/`jug_path`, `active_morphs`. Sheets: `--render clips`.
- Ordinary `Clip` (`.with_keys`, `pose.merge`).

```python
import meshwright as mw

def build(seed=0):
    rig = mw.rig.humanoid(height=1.8)
    shapes = [mw.capsule(b.head, b.tail, radius=0.07) for b in rig.bones if b.name != "Root"]
    body = rig.bind(mw.blob(*shapes, blend=0.05, budget=6000, color="#c8a080", name="body").place("bottom", at=mw.ORIGIN))
    hand = rig.bone("RightHand")  # place before .on()
    sword = mw.box(0.05, 0.9, 0.02, color="#b8b8c0", name="sword").place("top", at=hand.at(0.5).move(up=0.1)).on(hand)
    return mw.asset("hero", rig, body, sword, clips=rig.clips(energy=0.7))
```

<!-- section: checks -->
## Motion and skin checks

Every skinned clip is checked (warnings with `clip`, `bones`, `time_s`): `foot_slides`, `foot_sinks`, `limb_through_body`, `joint_bends_backward`, `skin_stretches`, `skin_unweighted`, and `skin_crosses_gap` (use `rig.bind` or separate rest limbs). Messages name the key.
