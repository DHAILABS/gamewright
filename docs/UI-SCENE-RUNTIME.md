# Gamewright UI scenes

Start with the [inventory](../examples/ui/inventory.ui.json), its reusable
[row](../examples/ui/row.ui.json) and the [rare variant](../examples/ui/rare.ui.json).
The [integration test](../tools/world-viewer/tests/ui_scenes.rs) supplies the
theme, fonts, generated icon art and a complete offscreen render.

## Load once

A game registers named resources in `world_viewer::widgets::scene::Assets`.
Icons are atlas layer numbers. Frames use the existing nine-slice `Image`,
fonts use static `Type` references, and colours are linear RGB. Register
the same layers on the rendering surface. The inventory example needs the
registry in the test's `assets()` function. This smaller scene runs with
defaults.

```rust
use world_viewer::widgets::scene::{Assets, Template, Action};

let template = Template::compile(serde_json::json!({
    "type":"Control", "id":"hud", "children":[
        {"type":"Button", "id":"bag", "text":"Inventory",
         "size":[180,52], "place":{"anchor":"top_right","offset":[-24,24]}}
    ]
}), &Assets::default())?;
let mut scene = template.instantiate();
```

For files use `Scene::load(root, "inventory.ui.json", &assets)?` or cache
`Template::load` and instantiate independent copies. Paths are relative to
the supplied asset directory throughout. Each file declares `version: 1`
and one of `root` or `extends`. An instance supplies its own id. Overrides
address descendants by slash-separated id, with `.` naming the root.
They can change properties, including individual style fields. Structural
changes belong in the original tree. Loading rejects missing assets,
invalid paths, cyclic dependencies and duplicate sibling names.

For inventories built from game data, pass a generated root node to
`Template::from_root(root, value, &assets)?`. Its children can include
`{"id":"slot_47","instance":"row.ui.json","overrides":{"amount":{"text":"× 3"}}}`.
Use stable item ids so events remain meaningful when the order changes.
`Template::compile` takes an already expanded root without reading files.

## Route input and paint

1. Call `scene.layout(ui.layout())` before input and after mutations. Outside
   drawing, use `Layout::new(width, height, interface_scale)` with the same
   physical dimensions and scale. Unchanged layout is cached.
2. Convert physical positions once with `ui.pixel(position)`. Send
   `pointer_move`, `pointer_down`, `pointer_up` and `scroll(position, delta)`
   in logical units. Positive deltas move down the list. Forward unconsumed
   input to the old HUD or world. Call `cancel()` on lost capture.
3. Map keyboard and gamepad actions to `navigate(Navigation::Next)`,
   `Previous`, `Left`, `Right`, `Up`, `Down`, `Submit` and `Cancel`.
   Explicit focus links can be absolute tree paths or relative like
   `../use`. A modal confines navigation and consumes outside clicks.
4. Drain events and update game state. A release over the original button
   emits `Pressed`, activation by navigation emits `Submitted`, and modal
   cancel requests `Closed`. The game decides whether to hide the modal.
   Tabs and splitters emit `Changed` with the selected index or ratio.
5. Call `scene.draw(ui)` inside the Canvas or Landscape overlay callback.
   It refreshes layout and restores the full scissor for later drawing.

```rust
let open_bag = scene.events().fold(false, |open, event| {
    open || (event.path == "hud/bag"
        && matches!(event.action, Action::Pressed | Action::Submitted))
});
```

Use `set_text`, `set_icon`, `set_visible`, `set_enabled`, `set_tab` and
`set_paint_scale` to update existing nodes. Collect events before mutating
the scene. `rect`, `hit_test`, `focused` and `inspect` expose laid-out state.

## Layout and state

- Control and Panel allow free children. Choose `place`, fractional `anchors`
  with signed offsets, or a `preset` such as `center`, `top_wide` or
  `full_rect`. After layout, `set_preset` accepts `PresetMode::KeepSize` or
  `KeepOffsets`. Wide axes stretch. A movable title can detach from a dock.
- VBox, HBox, Grid, Flow, Tabs and Split own their child slots. Margin,
  Aspect and vertical Scroll each take one child. Set `custom_minimum` and
  per-axis `size_x` or `size_y` flags for expansion, ratio, fill and shrink.
- Theme, variation and local style apply in that order over parent values.
  Labels and buttons support `ellipsis`, `wrap` and `shrink`. Use `centre`
  for text alignment. Direction `rtl` reverses horizontal layout and logical
  begin/end. The game supplies translated strings and appropriate fonts.
- Serialize `scene.positions()` with serde and call `restore(&positions)?`
  on load. Detached panels retain their placement. Attached panels follow
  the current file's dock. Call `reload(root, file, &assets)?` after a file
  change. Failure preserves the live scene. Success retains surviving focus,
  scroll, tabs, split ratios and placement by path. Reapply game-owned data.
- Clipping uses axis-aligned scissors in the existing overlay pass. Each
  change of clip can add a draw call. Long lists retain every row and skip
  painting fully clipped nodes. Layout still visits the tree on scrolling.

## Inventory cards, rows and shortcuts

These nodes can be siblings under a free `Control`.

```json
[
  {"id":"card","type":"Panel","themed_frame":true,"size":[300,180]},
  {"id":"row","type":"Button","size":[260,29],"accessible_name":"Craft",
   "place":{"anchor":"top_left","offset":[20,56]},
   "style":{"surface_alpha":0.9,
            "shade":[[0.11,0.08,0.04],[0.04,0.03,0.02]],
            "bevel":[[0.6,0.4,0.1],[0.01,0.01,0.01]]}},
  {"id":"key","type":"KeyCap","text":"K","hot":false,"size":[24,22],
   "place":{"anchor":"top_left","offset":[25,59]}},
  {"id":"caption","type":"Label","text":"Craft","baseline":77,
   "place":{"anchor":"top_left","offset":[58,0]},"mouse_filter":"ignore"},
  {"id":"mark","type":"Diamond","size":[8,8],
   "place":{"anchor":"top_left","offset":[140,90]}}
]
```

`themed_frame` uses `Theme::frame`, including corners and the outer shadow.
It takes precedence over nine-patch artwork. Both use their own painting
rules. Plain panels and buttons without artwork support `surface_alpha`
from zero to one, a top and bottom `shade` pair and a light and dark
`bevel` pair. Colours are linear RGB. The frame and `Theme::key` use
`style.button` for the raised colour. The key uses the node font.
A diamond uses `style.accent` and fits the shorter edge of its rectangle.

An explicitly sized empty button without a built-in shortcut skips the
text and padding minimum. Explicit minimums and container sizing still
apply. On a free, top-aligned label, `baseline` sets the first baseline
from the parent content top, replacing the vertical placement offset.
Horizontal placement still applies. The line ascent is 0.79 times the
effective line height. Labels, button captions and tabs default to a
16 physical pixel minimum. Set `assets.text_floor_px = Some(14.)` before
loading or compiling to match immediate overlay text. The floor must be
positive and finite. Key caps already use the overlay's 14 pixel floor.

After routing input, update the separate caption and shortcut together.

```rust
let hot = scene.hovered() == Some("pack/row");
let down = hot && scene.pressed() == Some("pack/row");
scene.set_hot("pack/key", hot || down)?;
scene.set_text_color("pack/caption", if down { ink } else if hot { gold } else { normal })?;
scene.set_surface("pack/row", if selected { selected_fill } else { normal_fill })?;
```

Press capture survives moving outside until release or cancellation.
The pressed look applies while the pointer is over the captured button.
Dragging off restores its normal look. Returning before release restores
the pressed look. Releasing outside sends no action.
Colour setters affect only the addressed node. An explicit text colour
overrides disabled and pressed caption colours. Setting a surface replaces
its gradient with a solid fill, preserving alpha and bevel. Buttons still
use their hover and pressed fills. Reapply overrides after a scene reload.

## Button states and fractional edges

A plain panel or button accepts `style.border_alpha`. Set it to zero to
skip the stroke entirely. Bevels and keyboard focus indicators remain
independent. Set the normal button fill with `button`, then override any
combination of fill, border and opacity per state.

```json
{
  "id": "slot", "type": "Button", "size": [398,36], "use_button_art": false,
  "style": {
    "button": [0.05,0.04,0.03], "border_alpha": 0, "border_width": 1,
    "hover": {"fill": [0.12,0.09,0.04], "border": [0.8,0.5,0.1], "border_alpha": 1},
    "pressed": {"fill": [0.24,0.14,0.03], "border": [1,0.7,0.2], "border_alpha": 1},
    "disabled": {"fill": [0.03,0.03,0.03], "surface_alpha": 0.8}
  }
}
```

In Rust, `Style.hover`, `Style.pressed` and `Style.disabled` each hold a
`ButtonLook`. Properties inherit individually. Disabled takes priority over
pressed, then hover. Without overrides, hover uses the normal border
colour, pressed uses the accent and disabled halves the usual fill opacity.
Explicit state opacity replaces that result. Alpha values range from zero
to one. A custom state border moves the focus ring inward so both show.
Button artwork still uses its own states. Set `"use_button_art": false`
on an individual Button to use its plain style while `ui.buttons` is set.
Other buttons and key caps keep the shared artwork in the same draw.

Set `Style.border_width = Some(1.)` on a theme or `"border_width": 1` in
a style to match a one-unit overlay stroke on plain panels and buttons.
The width follows node and paint scale, even below one physical pixel.
Zero skips the stroke. Widths are capped at half the shorter edge.
Omitting the width keeps the existing minimum of one physical pixel.

By default drawing uses the nearest ancestor clip. Fractional fills,
bevels and glyphs can extend past the node's rectangle. Set
`clip_contents: true` to clip the node and its children to its bounds.
Scroll always applies this clip. Hit testing and accessibility bounds
stay inside the node's visible rectangle.

## Character sheets and progress

A `Meter` paints its track and fill in scene order. Put the review overlay
after the meters so it covers both parts in the same draw.

```json
{"id":"health","type":"Meter","accessible_name":"Health","size":[251,13],
 "value":75,"cap":100,"fill_inset":2,
 "style":{"surface":[0.002,0.006,0.007],"accent":[0.73,0.17,0.11],
          "border":[0.2,0.32,0.38],"border_width":1}}
```

The track uses the surface style and the fill uses the accent. A meter
has no panel margins. Its stroke defaults to zero unless a width is set
or inherited. For a two-unit row use `"size":[509,2]`, `"fill_inset":0`
and `"border_width":0`. The fill grows from the right in RTL layouts.
Values default to zero with a cap of one. The displayed value is clamped
to the range. A zero cap leaves a read-only track empty. Negative caps and
non-finite inputs are rejected. Updating the value does not invalidate layout.

For an interactive [settings slider](DESKTOP.md#give-a-settings-screen-native-controls),
set a positive `step` no larger than the cap. Values snap to that step and both
endpoints remain selectable. A `Button` with `checked` becomes a checkbox.
Both controls emit `Action::Changed` on user changes. Apply saved settings
with `scene.set_checked(path, enabled)?` or `scene.set_value(path, value, cap)?`
without sending changes back to the game.

```rust
scene.set_value("sheet/health", hp, max_hp)?;
let height = 88. + 37. * (7 - rows.clamp(3, 7)) as f32;
scene.set_size("sheet/card", vec2(533., height))?;
scene.set_offset("sheet/card", vec2(338., 496. - height))?;
scene.layout(layout);
```

Size replaces the authored size at the next layout. Minimums, anchors
and container sizing still apply. Offset preserves the anchor of a
free placement, defaulting to top left. It rejects container slots,
anchored rectangles, movable or docked nodes and baseline-positioned
labels. Reapply game values after reload.

`scene.hit_test_all(point)` iterates paths from front to back, including
pass-through nodes. It respects clipping, modal scope and enabled state,
and skips ignored nodes. It neither changes capture nor dispatches events.
Use `hit_test` for the single control that would receive a press.

For a fixed illustration band, register the cover crop as a frame.

```rust
let image = book.cover_image(0, vec2(882., 70.), vec2(0.5, 0.42)).unwrap();
assets.frames.insert("portrait_band".into(), image);
```

Use `"style":{"frame":"portrait_band"}` on a Panel. Recompute the crop
if its aspect ratio changes. `book.region(index)` returns the original
pixel rectangle before the half-pixel sampling inset. Both helpers
return `None` for an unknown index.

## Verify

From the repository root run

```sh
mkdir -p captures/ui
cd tools/world-viewer
GW_UI_PREVIEWS=../../captures/ui cargo test --offline --locked --test ui_scenes
cargo test --offline --locked --test ui_scenes scene_cost -- --ignored --nocapture
```

The first command in the viewer writes `inventory.png` and checks that
scrolling changes only pixels in the list. The optional timing case measures
warm hover and CPU paint together for 500 and 2,000 buttons in a clipped
list. It excludes layout changes, submission and GPU time.

## Mount a fixed-size overlay inside a panel

Use the same pair of logical rectangles for drawing and hit testing. For a
1008 by 630 sheet, set `base = Rect::new(0., 0., 1008., 630.)`. Choose a
`target` in the parent layout. Preserve the aspect ratio for undistorted text.

```rust
ui.in_rect(base, target, |sheet| draw_sheet(sheet));
let hit = Overlay::pointer_in_rect(base, target, pointer)
    .and_then(|local| Control::hit(&controls, local));
```

Convert device coordinates once with the parent layout first. Drawing clips
to the target and preserves nested clip ranges. Hit testing excludes the
right and bottom edges. Empty rectangles draw nothing and yield no hit.
