<!--
meshwright guide source: chapter "joints", served by guide(topic="joints").
title: Moving parts and attachments: hinges, sliders, spinning parts, sockets
guard: 900
names: Socket socket .hinge .slider .spin

Maintainers: new text on joints (hinge, slider, spin), sockets and their export belongs here.
Never edit docs/GUIDE.md: run `uv run python -m meshwright._guides` after editing. Raise `guard:`
by exactly the words you add; add new public names to `names:`. See core.md's header.
-->
# Moving Parts and Attachments: Joints and Sockets

**Use this when** a part opens, slides or turns (doors, lids, flaps, drawers, gates, wheels, sails)
or the asset carries attachment points for a game (lanterns, loot, handles, riders). Example: the
cabinet below (library entries `cabinet`, `loot_chest`, `gate`, part `hinged_lid`).

<!-- section: joints -->
## Joints (moving parts)

Attach at most one joint to any `Part` or `Group`. The shape as built is the pose at `0`. Moving,
placing, or turning a jointed shape afterwards carries its joint pivot and axis along with it.
Joints nest: a hinged part inside a hinged group moves with it (a lamp's shade on its arm).

- `shape.hinge(at, about, *, max, min=0) -> Self`
  Declares that the part or group rotates about the line through Point `at` along direction `about`
  (one of the six direction words), from `min` to `max` degrees (`max > min`), using `turn()`'s
  right-hand sign rule (positive = counter-clockwise looking from `about` back at the part). `at`
  becomes the glTF node's pivot origin.
  - **Choosing `about`:** Use the right-hand thumb rule—point your right thumb along `about` and
    your fingers curl in the positive direction.
    - A vertical side-hinged door on the **left** edge opening outward toward front: `about="up"`.
    - A vertical side-hinged door on the **right** edge opening outward toward front: `about="down"`.
    - A flap hinged along its **top** edge swinging outward toward front: `about="right"`.
    - A flap hinged along its **back** edge swinging up and back: `about="right"` (or `about="left"`
      to swing down). A chest's lid (checked by a build):
      `lid = lid.hinge(at=lid.at("bottom_back"), about="right", max=100)`.
  - **Always check the `moved: front left` and `moved: left` tiles** on the sheet—the hinge sign is
    easy to get backwards, and the moved tiles show the exact open pose immediately.
- `shape.slider(toward, *, max, min=0) -> Self`
  Declares that the part or group slides along direction word `toward`, between `min` and `max`
  metres (`max > min`) from its rest pose (e.g. a drawer: `.slider("front", max=0.20)`). Its glTF
  node pivot is its bounds centre.
- `shape.spin(at, about) -> Self`
  Continuous 360° rotation about the line through `at` along direction `about` (no `min`/`max`).
  Exports a looping 1-second `<node>_spin` animation (`extras.meshwright.joint.loop = true`),
  shows a quarter-turn (90°) on the `moved` tiles, and checks contact at 90°, 180°, 270°, and 360°.
- **glTF export:** pivoted nodes store their translation relative to their parent and local
  vertices relative to that pivot, carry `extras.meshwright.joint`, and get a 1-second linear
  animation, `<node name>_open` for a hinge or slider.

<!-- section: sockets -->
## Sockets

- `mw.socket(name, at, *, facing="up") -> Socket`
  An immutable named attachment point with zero size and a `facing` direction word (for games to
  attach lanterns, loot, handles, riders, etc.). Sockets go into `mw.group(...)` and
  `mw.asset(...)` alongside parts, move with their parent group and its joint, and support `.at()`,
  `.move(...)`, `.place(...)`, `.turn(...)`, and `.named(...)`. Socket names share the asset's
  unique namespace with parts and groups.
- **glTF export:** empty node at `at` rotated so local `+Y` points along `facing`, with
  `extras: {"meshwright": {"socket": true}}`. Marked with a small cross on the `parts` tile and
  listed in the legend as `socket <name>`.

<!-- section: pitfalls -->
## Pitfalls

- **Verify hinge direction on the moved tiles.** A flipped `about` swings a door *into* the frame
  instead of outward. Keep sliding drawers short enough in `max` that they stay touching the frame
  when open (`floating_when_moved` otherwise).
- **Keep hinge pivots on the shape and sockets inside/on the asset.** A hinge pivot > 1 cm outside
  its shape triggers `hinge_off_part`; a socket > 1 cm outside the asset triggers `socket_outside`.
  A pivot over 5 cm from its part, or a slider travelling far past its own length, gives `joint_far`.
- **A part that should swing free on its own** (a chain link, a hanging sign) and is reported
  `floating_when_moved`: put it in `mw.group(name, ..., loose=True)`.

<!-- section: example -->
## Example: Cabinet with hinge, slider, and socket (`examples/cabinet.py`)

```python
"""Wall cabinet with a hinged door, sliding drawer, interior shelf, and top socket."""

import random
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    rng = random.Random(seed)
    open_deg = 90.0 + rng.uniform(-10.0, 15.0)
    pal = mw.palette({
        "oak_frame": "#7a5434", "oak_panel": "#926842",
        "oak_inner": "#6b492c", "brass": "#c8a246",
    })

    width, height, depth = 0.56, 0.76, 0.30
    board, back_t, door_t, drawer_h = 0.022, 0.015, 0.020, 0.16
    side_h, inner_w, inner_d = height - 2 * board, width - 2 * board, depth - back_t

    base = mw.box(width, board, depth, color=pal.oak_frame, name="base").place("bottom", at=mw.ORIGIN)
    side_left = mw.box(board, side_h, depth, color=pal.oak_frame, name="side_left").place(
        "bottom_left", at=base.at("top_left")
    )
    side_right = mw.box(board, side_h, depth, color=pal.oak_frame, name="side_right").place(
        "bottom_right", at=base.at("top_right")
    )
    top = mw.box(width, board, depth, color=pal.oak_frame, name="top").place(
        "bottom_left", at=side_left.at("top_left")
    )
    back = mw.box(inner_w, side_h, back_t, color=pal.oak_inner, name="back").place(
        "bottom_back", at=base.at("top_back")
    )
    divider = mw.box(inner_w, board, inner_d, color=pal.oak_frame, name="divider").place(
        "bottom_front", at=base.at("top_front").move(up=drawer_h)
    )
    cupboard_h = top.at("bottom").y - divider.at("top").y
    shelf = mw.box(inner_w, board, inner_d - 0.02, color=pal.oak_inner, name="shelf").place(
        "back", at=divider.at("top_back").move(up=cupboard_h * 0.5, front=back_t)
    )

    door_panel = mw.box(width, cupboard_h + board, door_t, color=pal.oak_panel, name="door_panel").place(
        "top_back", at=top.at("top_front")
    )
    door_knob = (
        mw.cylinder(0.016, 0.024, sides=8, color=pal.brass, name="door_knob")
        .turn(90, about="left")
        .place("back", at=door_panel.at("front_right").move(left=0.055))
    )
    door = mw.group("door", door_panel, door_knob).hinge(
        at=door_panel.at("back_left"), about="up", max=open_deg
    )

    drawer_box = mw.box(
        inner_w - 0.004, drawer_h - 0.004, inner_d - 0.01, color=pal.oak_inner, name="drawer_box"
    ).place("bottom_front", at=base.at("top_front"))
    drawer_front = mw.box(width, drawer_h + board, door_t, color=pal.oak_panel, name="drawer_front").place(
        "bottom_back", at=base.at("bottom_front")
    )
    drawer_pull = mw.box(0.11, 0.018, 0.022, color=pal.brass, name="drawer_pull").place(
        "back", at=drawer_front.at("front")
    )
    drawer = mw.group("drawer", drawer_box, drawer_front, drawer_pull).slider("front", max=0.18)

    top_mount = mw.socket("top_mount", top.at("top"), facing="up")
    carcass = mw.group("carcass", base, top, side_left, side_right, back, divider, shelf)
    return mw.asset("cabinet", carcass, door, drawer, top_mount, budget=300, palette=pal)
```
