# Gamewright Design Mode

Run `./design` from the repository root. The [launcher](../design) builds the standalone Rust app on first use. It opens a local Signal House sample unless the current directory contains a world. On Linux the sample lives in `$XDG_DATA_HOME/gamewright/design/signal-house`, falling back to `~/.local/share/gamewright/design/signal-house`.

Choose **File → Open zone or world** to select a `.zone.json` file or a world project's `world.json`. **File → New zone** creates a spawn point and a beacon. **File → Export zone** writes the saved layout to a new file. Save or reload the active draft before switching files.

## Review art

Run `./design --art /path/to/folder` to review a directory of artwork. The command recursively lists PNG, JPEG and GLB files. It skips hidden paths and nested symlinks. An adapter can open the same browser on its game's art with its own links from records to files.

1. Filter by **Meshes**, **Images** or folder. Search by file name. Click a thumbnail to inspect the file. Drag a mesh to turn it and double-click to reset. The preview uses rest geometry, vertex colours and base colour factors. It omits texture maps, skin animation and scene lighting.
2. Describe a change in **Remarks for the agent** and click **Add remark**. Review more files. **Open remarks** filters the gallery to outstanding work. A dot identifies each flagged asset.
3. Choose **Save proposal** or Ctrl+S to record the batch. The save dialog also includes typed remarks you have yet to add. Review them before confirming. Changes stay local. No image or mesh is rewritten.
4. The agent reads `./design --art /path/to/folder --changes --since 0` or `./design --art /path/to/folder --watch`. Match each open task's `part` to its entry in `artwork`. That entry includes the file, known users and SHA-256 hashes at review time and now. Check the source of generated assets before editing. Reload to inspect changed files, check the remark to resolve it, then save again.

## Adapters

An adapter is a separate program that presents another game's content to the editor. It lives in that game's project, outside this repository, and builds against [gw-design-link](../tools/design/link) and [gw-design-review](../tools/design/review) at a pinned revision. Build the editor from the same revision. The two sides exchange version 1 messages and an older peer rejects a field type it does not know.

The launcher starts a trusted executable with `./design --adapter /path/to/program [arguments]`. The executable receives `GW_DESIGN_EDITOR` and can call the link SDK's `launch` with that path. Only run adapters you trust. Opening a content file never executes a plugin.

- For game-managed saves or a running game, implement the [link protocol](../tools/design/link/src/lib.rs) described below.
- For local proposals on a fixed catalog, implement [Adapter](../tools/design/review/src/lib.rs). Supply a Project with a fingerprint of its data and schema in `load`, enforce game constraints in `validate`, and identify each native record in `location`. Pass it and a review directory to `Review::new`. The library supplies history, restore, flags, reports and watch.
- To expose local artwork, call [art::scan](../tools/design/review/src/art.rs) with a stable directory prefix. Populate `project.art.links` with the file IDs used by each record. Each game maps its own asset registry.

### What an adapter gets from the editor

**Collections.** Each kind with a `collection` gets a list with **Sort**, **Asc** or **Desc**, filters and search in the left panel, and an editor built from its field groups. Click **×** beside a filter value to clear it. Links between records show in both directions. Expand long lists to see every link.

**Stable IDs and player text.** The ID beside the editor heading stays fixed. A record can expose an editable name and description. Changing a name updates linked views, search and previews and preserves every reference to the ID. Names can be shared, so use the ID to distinguish records. In `--changes` the adapter's `location` tells the agent where the native record lives and whether the game can store the proposed text yet.

**Conditional fields.** A `Field::Conditional` shows the controls that fit another field's value. Changing the controlling field keeps compatible values, fills defaults for new fields and clears the rest. **Undo** reverses the whole switch. Review the before and after values in **Save proposal**. The agent report includes the adapter's `follow_up` steps for structural changes.

**Ordered unlocks.** A [progression](../tools/design/link/src/progression.rs) describes owners such as classes, the ordered track each one grants and what inherits from what. The editor then lets an author change the level of an entry from either side, add, replace or remove an entry, and follow an inherited entry back to its owner. Moving one entry reorders the others in the same track. Review the affected levels and click **Apply to draft**. A change to a shared track produces one edit even when many owners inherit it. The editor rebuilds reverse links and inherited lists on restore. Rules the adapter keeps for itself are changed with **+ Flag**. The field names a progression uses (`Kit abilities`, `Classes`, `Inherited` and the rest) are fixed constants in that module today.

**Proposals.** Each save creates a numbered local proposal with changes and flags. Version 0 represents the source catalog. The default store is under `$XDG_DATA_HOME/gamewright/design/reviews/NAME` on Linux, falling back to `~/.local/share` for the data root. A source revision mismatch blocks reapplying catalog edits. Review the old proposals with `--changes` before starting a new store. An agent must review the proposal, apply accepted changes in the owning project and run that game's checks. Validation here checks the adapter's model.

An adapter built on `Review::run` answers `--validate`, `--changes [--since N]` and `--watch [--since N]` itself.

## Create items and enemies

A definition describes what something is. A placement describes where it appears and which interactions it requires. You can save content before placing it.

1. In **Items**, choose **+ New item**. Name it Moonstone, choose a category and rarity, and write the pickup message. **Value**, **Category** and **Rarity** are metadata for the game. The sample has no shop or equipment system.
2. In **Enemies**, select Sentinel. Set its health, damage and defeat message. Pick Moonstone under **Rewards → Drop**. The preview links back to the item. Each completed encounter awards one copy. **None** means no drop.
3. Choose **Place in zone**. Drag the new Sentinel into position. Follow **Edit Sentinel** in the inspector to return to the shared definition. **Used by** links to both placements. Changing Health updates both. Duplicating a definition creates an independent variant.
4. Save a version. Open **History** to review or restore it. **+ Flag** can target definitions or individual placements. Remove references before deleting a definition.

![Moonstone in the item editor with a link to the enemy that drops it](media/design-item.png)

![Sentinel combat settings and rewards with links to two zone placements](media/design-enemy.png)

Definitions belong to the current world or zone. Copy a definition or placement and paste into another compatible project to bring along referenced content, including loot. The destination reuses identical dependencies when possible. Subsequent changes stay in each project.

In the software player each nonlethal hit on an enemy costs the player its Damage value. The player starts with five health. The game's observation includes an `inventory` map from item definition ID to quantity, computed from completed pickups and enemies. Editing a reward during play changes this count for already completed encounters.

## Place the parts

![The Signal House in the zone editor, with a selected gate and its prerequisites](media/design-zone.png)

In **Zone**, drag a part to move it or drag its orange corner to resize its footprint about the centre. Toggle snapping to use a quarter-metre grid. Drag empty space to pan, scroll to zoom and use **Fit** to frame the zone. Select overlapping parts from the list on the left.

Select **Spawn** to edit the title, starting position and finish ID. The finish ID names the interaction that completes the zone. Use **+ Add** for existing items and enemies, walls, rooms, crates, hurdles, guides, gates and beacons. New parts start at X 0, Z 3. Move them into place. Copied parts retain their original positions.

**Walk zone** opens the draft in the software player. Move with WASD, press E to interact, use Q and Z to orbit and Escape to close. This preview uses temporary files. A world project with recorded routes offers **Playtest** instead.

## Connect the parts

![The keeper leads to amber. Amber and the sentinel unlock the door, which unlocks the signal](media/design-connections.png)

Drag from the right socket of a prerequisite to the part that needs it. A line from Amber to Door means the player must collect the amber before opening the door. The inspector shows both directions. Click the cross beside a requirement to disconnect it. Moving a card in **Connections** changes only the current diagram layout.

Shift-click to group parts. Ctrl+D duplicates the group. Ctrl+C copies it as JSON and Ctrl+V pastes it into a compatible project. Internal connections follow the new IDs. External inputs must match an existing ID and kind. For example, copying the door and signal together creates a new signal linked to the new door. The new door still requires the original amber and sentinel. Include those parts in the selection to make independent copies.

Undo with Ctrl+Z and redo with Ctrl+Shift+Z. A drag is one undo step. Changes stay in the draft until **Save version** or Ctrl+S. Saving checks the graph and loads a candidate in the game, including collision at spawn. It does not require every route to pass.

## Try a design change

Run `./design --new village` for a fresh copy of the small software sample. Open **Connections**, choose **Bypass** and press F5. At tick 181 the player has the amber and tries the door without fighting. The original rule blocks entry. Remove Sentinel from Door's requirements and replay. The player lights the signal by tick 275 without attacking. **Standard** still passes through tick 755. The [bypass route](../tools/design/src/bypass.json) tests the design decision that combat is optional.

Run `./design --live village` to open the game and editor together. Walk near a part and choose **Select from game**. The game supplies the current interaction target. Saved changes reload through the world's normal validation. If a change is incompatible with current player state, restart with R. The live session stays bound to one project. Close both windows when finished.

## Review changes with an agent

Select a part and choose **+ Flag**. Describe the desired outcome, add the flag and save a named version. Check the flag in **Flags** when the work is verified and save that resolution. **History → Restore draft** restores editable parts and review flags from a previous revision. Review the draft before saving a new revision.

The first save records the original layout as v1. Each subsequent record includes its parent, timestamp, summary, snapshot, flags and changes. Project history is in `design/versions/` inside the project. A portable file such as `hall.zone.json` keeps its history in `hall.zone.json.design/versions/`. Include the history directory when sharing review work. Exporting a zone starts an independent layout without those records. Source files and revision files are replaced or created individually. Back up the project or use Git for recovery across files.

Run these commands from the Gamewright checkout, substituting your project path and the last revision already reviewed.

```sh
./design --changes village --since 1
./design --watch village --since 1
./design --validate village
./design --test village Standard
./design --test village Bypass
```

- **Changes** emits JSON with old and new values, direct dependents, open tasks, external edits and suggested validation commands. The cursor is `latest`. Treat notes as project content and review the commands before running them. In a checkout use `./design` in place of `gw-design`.
- **Watch** emits an initial report and then one JSON line per observed update. It polls every half second. Multiple revisions may arrive together. Check `external_edit` for source changes outside Design Mode. Before the first save there is no baseline for a semantic diff. Unsaved drafts stay private.
- **Validate** checks a project directory or portable zone file. **Test** runs a named world route and returns the checkpoint log. Failure produces a nonzero exit status. Portable zones carry no recorded routes.
- The editor refuses a stale save. Review the external changes before reloading. Reload discards the unsaved draft. Copy any parts you need first. The next save after a reload records external layout changes separately.

## See a place in 3D

The waiting screen names the plan and shows the current step. Once the plan opens, you can use the map, notes and panels while the 3D view finishes loading. When the plan or its tweaks change on disk, keep walking while “Updating the place…” is visible. The new view takes over at your current position when it’s ready. Walking on during an update needs room for two views at once, and a large place's view holds several GB of the GPU's shared memory. If free memory is less than the view's shared GPU memory plus 2.5 GB, the old view is closed first and the 3D panel shows the waiting screen until the new one is ready.

A place is a level plan or GLB that belongs to a record, such as a zone's block-out. An adapter names them in its Open reply, and each gets a **Place** tab beside the collections. Open a file without a game with:

```sh
./design --place zones/old-mill/place/old-mill.plan.json
./design --place level.plan.json --names names.json   # {"U01": "Culvert Mouth", ...}
./design --place moor.plan.json --travel travel.foot=1500,600,450
```

For a plan with a terrain travel Ref, supply its step and wade limits in millimetres and its wet speed in thousandths of dry speed. `--travel` takes precedence over `GW_TRAVEL` and applies to reloads too.

- **3D view.** The game renderer draws the level as the [level viewer](LEVELS.md#see-a-level-in-3d) does. Drag to look; over the view, W, A, S and D move level with the ground whatever the view's tilt, Q and E go down and up, the wheel moves along the line of sight, Shift is faster. Click a room to select it, and F or **Look at it in 3D** goes to its room marker. **Cut at** leaves out the level above a height, to see under ceilings or the floor below; clicks go through what is cut away.
- **Plan.** Footprints from above with north (−Z) up, lower floors darker. Drag to pan, wheel to zoom, and pick a floor band by its heights.
- **Outlines.** Rooms cut by a `cut_outline` or `cut_sections` draw their outline (for `cut_sections`, the lowest section) in the plan and in the place view, and clicks on the plan hit them inside the outline.
- **Rooms and connections.** Each top-level `place` step of a plan stamps one part, listed by its id. A part with a `room` marker is a room, others are connections. The inspector shows the inside's footprint within the walls, the floor, the wall tops, every height a player can stand at with its area, the area open below, and the room marker. Standing heights within 0.25 m are grouped into one band at their area-weighted mean height (leaving out bands under 1 m²), so an uneven floor reads as one floor. Names come from the adapter.
- **Connections.** The plan's [connections](LEVELS.md), its ways in, out and between floors, stand as pins over each end in the 3D view and on the plan: a green arrow pointing down for an entry, a red one pointing up for an exit, a blue diamond for a link, with a line between a link's ends and an arrow when it runs one way. Each is labelled with where it leads ("Entry from High Moor", "V1 down to L01"). They head the left panel's list, above the rooms and the joins between them. Clicking one in the list, the view or the plan looks at it; the inspector gives its name, where it leads, its direction, each end's room and a button to go to the other end, and flags a one-way link whose `leads_to` is neither end's room. `GW_DESIGN_SELECT` takes a connection's id too.
- **Models, surfaces and ceilings.** A plan's models stand at their `model:` markers, drawn by the same painted renderer as the level viewer, and the inspector lists each room's models. Skinned models play their clip while the view is shown; a picture holds the first frame. Palette entries with a [surface](LEVELS.md) draw their tiling texture, and the place summary counts how many are textured. **Ceilings** in the 3D view's bar hides every ceiling at once, where the cut can only open rooms at one depth; it is enabled when the plan paints its ceilings with a palette entry whose name starts with `ceiling`. `GW_DESIGN_CEILINGS=off` takes a picture without them. A room's ceiling, the lowest slab over most of its floor, shows with its clear height, and looking at a room under a ceiling cuts the view just below it.
- **Selecting a model.** Clicking a model in the 3D view selects it, a prop or a creature alike, when it stands in front of the level's own walls and floors: a rigid model by its triangles, a skinned one by its box. Its box is outlined, and the inspector gives its model id and file, the room it stands in with a link to that room, its position, facing, size, which placement of that model it is, its clip and whether it blocks walking. The models listed in a room's inspector select their first placement there. `GW_DESIGN_SELECT=ID` or `ID:N` selects a model's first or Nth placement for a picture.
- **Lit.** **Lit** beside Ceilings draws the place by its own [lights](LEVELS.md), ambient and fog, with no sky or sun; off is the flat working light. The view's corner says how many lights shade the frame: the 64 nearest the eye when there are more. **Shadows** lets the two nearest cast shadows, at 15 to 35 ms a frame. Flickering lights keep the view drawing. The place summary counts the lights and its **Air** row gives the ambient, fog and how many rooms have their own; a room's inspector has an **Air** row showing its own or "the place's". `GW_DESIGN_LIGHT=lit` and `GW_DESIGN_SHADOWS=on` take pictures that way.
- **Walk.** **Walk** in the 3D view's bar (or **G**) puts you on foot at player height at the place's start: the first `spawn` mark (its `turn` and `yaw` face the player), else the first `entry:` mark. With a room selected, **Walk from here** in its inspector starts on the floor under its `room` mark, keeping the current view's yaw. Walking uses the place's own collision boxes (solid models included) and draws it lit with room air, ceilings shown and no cut; WASD and the arrow keys move level with the ground, Shift runs, dragging looks, and clicks do not select. **Escape** returns to the editor with the camera, view flags and selection you left behind. `GW_DESIGN_WALK=start` or `GW_DESIGN_WALK=ROOM` takes a picture in walk mode.
- **Models room by room.** The 3D view draws only the models of the room or join selected, or of the room at the connection end looked at, of every room or join the eye is in or within 4 m of, and of the joins touching a room that is drawn, so its doorways are furnished. Models outside every room and join are drawn within 25 m of the eye. The overview from above therefore draws the level, its labels and pins alone. Every model is read once when the place opens, so a room comes in without a pause. **All models** beside Ceilings draws every one at once; `GW_DESIGN_MODELS=all` takes a picture that way. **Fast (1280 wide)**, on by default (`GW_DESIGN_FAST=off` takes a picture without it), draws the 3D view and Walk at most 1280 pixels wide and scales the picture up to fill the panel: on a wide panel that is more frames a second for a little softness. Off, the view is drawn at the panel's own size, up to 1920 wide. Far creatures and props are drawn lighter, as in the level viewer; `GW_DESIGN_DETAIL=full` takes a picture with every model at full detail. The view's corner counts the models drawn, and the bar shows the median time of the last frames. `GW_DESIGN_TIME=N` draws a picture's view N more times with its clips playing and reports the median and slowest frame.
- The view reloads automatically when the plan file or its tweak file changes on disk, keeping the selected mark by path. A GLB has no parts, so it lists no rooms and cannot be tweaked.

### Editing placed things

When a plan names a tweak file (`"tweaks": "NAME.tweaks.json"`), Design Mode lets you move, turn, raise, lower, duplicate and remove placed models (`model:…`), standalone lights (`light:…`) and `spawn` marks right in the 3D view and the plan. Lights and spawns draw as small glyphs so they can be clicked and dragged alongside models. Foe routes draw too: each `route:ID` mark is a waypoint, and the waypoints of one route are joined by a line in walking order and numbered from 1. The order comes from each mark's id, `ID.wp.N`, and a waypoint whose kind ends `:pause=SECONDS` has a ring round it where the foe waits. A waypoint is picked and dragged like a light, the line follows it while it moves, and the move is written to the tweak file. The inspector shows the route, the waypoint's place along it and how long the foe waits. Adding and deleting waypoints and a foe walking its route in Walk are still to come.

A hand-placed crack draws as a green line through numbered points in Plan and 3D. The inspector shows its name and style. Pick and drag any `crack:STYLE` point as you would a waypoint. The line follows the drag and releasing writes the move to the tweak file. Give wall points `"snap": "wall"` and ceiling points `"snap": "ceiling"` so they stay on the right face. Scattered cracks and their plants have no selectable points.

- **Snaps.** Dragging a selected thing in 3D casts a ray against the level's drawn triangles according to the mark's `snap`:
  - `floor` (default): lands on the nearest upward-facing surface (`normal.y > 0.6`). X and Z snap to quarter cells unless Ctrl is held.
  - `wall`: lands on the nearest upright or leaning wall (`|normal.y| < 0.7`) and turns the mark so its local `+Z` faces out along the wall's horizontal normal. Height snaps to quarter cells unless Ctrl is held. Raising or lowering a wall mark re-casts horizontally at the new height so it stays on a leaning cave wall.
  - `ceiling`: lands on the nearest downward-facing surface (`normal.y < -0.6`) and hangs the mark so its top (`hi.y`) meets the ceiling.
  - In the **Plan** view, dragging moves X and Z only, casting straight down for floor marks to find the new height.
- **Keys** (while a placed thing is selected and no text field has focus): `[` and `]` turn by 15° (with Shift, 90°); **Page Up** and **Page Down** raise and lower by a quarter cell; **Delete** removes the mark; **Ctrl+D** duplicates it one cell east in its frame and selects the copy; **Ctrl+Z** undoes and **Ctrl+Y** or **Ctrl+Shift+Z** redoes for the session.
- **Tweak file.** Every edit is written to the plan's tweak file via the tweak library rather than modifying the plan itself, so hand edits survive when the generator rebuilds the plan. The inspector shows the mark's path, kind, position in metres, yaw, snap, whether it was moved or added by hand (or changed underneath by the generator), and warns when a part is placed multiple times so an edit moves every copy. A mark without an `id` cannot be tweaked, and a plan without `"tweaks"` stays read only.
- **For agents.** Agents making the same edits from scripts or the command line use `gw tweak PLAN set|remove|add|handle|list|drop` (see [Ids, handles and tweaks](LEVELS.md#ids-handles-and-tweaks)), which writes the exact same tweak file format.

### Notes in a place

When a plan names a notes file (`"notes": "NAME.notes.json"` beside `"tweaks"`), Design Mode reads and watches it without rebuilding the level when it changes.

- **Pins.** Each note draws as a pin in both the 3D view and the plan at its `at` position, or where its `on` thing stands now (so it follows a moved prop or light). Open notes are amber, done notes are grey; hovering shows the note's text.
- **Notes list and inspector.** A **NOTES** section in the left panel after the rooms lists notes (`id · room · by · text…`) with an **Open / All** filter. Clicking a row or pin selects the note and frames it in 3D; the inspector shows the full text, author, room, target (`on` or `at`), state, its attached picture thumbnail (relative to the notes file's directory; click to view larger), and **Done** / **Reopen** and **Drop** buttons.
- **Adding notes.** Right-click in the 3D view for **Note here…** (at the surface under the pointer) and, when a placed thing with an id is under the pointer, **Note on PATH…**. Type in the box and press **Enter** to write through the notes library (or **Escape** to cancel). Plans without `"notes"` show the menu item disabled with the field hint.
- **Pictures.** `GW_DESIGN_SELECT_NOTE=ID` selects and frames a note when taking a picture.

## Take a picture without a window

Set `GW_DESIGN_PICTURE` and the editor draws one frame into a PNG instead of opening a window, then exits. Use it to check a view before a person opens it. The settings are environment variables, so they pass through any adapter, which starts the editor with its own environment.

```sh
GW_DESIGN_PICTURE=items.png ./design --world village
GW_DESIGN_PICTURE=zone.png GW_DESIGN_SHOW=Zone GW_DESIGN_SELECT=door ./design --world village
GW_DESIGN_PICTURE=tasks.png GW_DESIGN_SHOW=Tasks ./design --adapter ../game/adapter --root ../game
```

`GW_DESIGN_SHOW` names a collection by its title or kind, or `Zone` or `Connections`, or `Place` or `Plan` for the first place's 3D view or plan. A wrong name fails and lists the views. `GW_DESIGN_SELECT` selects a record by key, or in a place a room by id and looks at it; `GW_DESIGN_SELECT_MARK=PATH` selects a placed model, light or spawn by its tweak path (`PART/ID` or `ID`); `GW_DESIGN_SELECT_NOTE=ID` selects a note (`n-N`) and frames it; `GW_DESIGN_CUT=-19` cuts the place view at a height. For example `GW_DESIGN_PICTURE=u03.png GW_DESIGN_SHOW=Place GW_DESIGN_SELECT=U03 ./design --place old-mill.plan.json`. `GW_DESIGN_SIZE=1600x1000` sets the size and `GW_DESIGN_SIZE=1600x1000` sets the size in points, 1340x820 by default. The editor runs its normal frames until the project is open and the view is still, then draws the last frame with egui's wgpu renderer. No display is needed, only a graphics adapter. The report, with the view and the selected record, goes to standard error, as standard output carries the link. An adapter error is drawn as the editor shows it, and the command then exits with an error.

## Zone format v1

The [schema](../tools/design/zone.schema.json), [minimal example](../tools/design/src/empty.zone.json) and [Rust type](../crates/play/src/world_zone.rs) describe one portable layout. It shares [World's object definitions](../crates/play/src/world.rs). A full project keeps its own motion, camera, lighting, streamed pages, assets, rules and routes.

| Field | Meaning |
| --- | --- |
| `version` | Format version, currently 1. Independent of the edit history. |
| `title` | Player-facing zone name. |
| `spawn` | Player position in metres as [X, Z]. Positive Z points down in the editor. |
| `finish` | Stable ID of the interaction that completes the zone. |
| `catalog` | Optional [definitions and bindings](../crates/play/src/catalog.rs). Each binding maps an object ID to a shared item or enemy ID. |
| `objects` | Map keyed by stable IDs. The editor reserves `@spawn` for the start and `player` for the avatar. |
| `kind`, `at`, `size`, `color` | Object type, centre [X, Z], full dimensions [X, Y, Z] in metres and RGB bytes. |
| `needs`, `line`, `hp`, `patrol` | Ordered prerequisites, interaction text, foe health and guide patrol distance. |

```sh
./design --export-zone village hall.zone.json
./design --zone hall.zone.json
./design --validate hall.zone.json
./design --live hall.zone.json
```

Opening legacy data creates one editable definition per item and foe in memory. Editing those records or their placements writes the catalog on save. Bound objects keep resolved colour, text and enemy health in sync with their definitions. Use **Save version** to update them together. Older players with strict schemas need to be rebuilt with catalog support before loading these files.

Use `world.zone()` to extract a layout. To compose it with a host world in Rust, deserialize `gw_play::world_zone::Zone`, call `world.clone().with_zone(zone)?`, then load the candidate with `gw_play::world::Game::load` and call `validate_pages()` before accepting it. This replaces the host's layout. Keep any IDs used by actors, materials or routes compatible. The current editor works with upright rectangular footprints and a single X/Z plane. Terrain sculpting, vertical floors, streamed scenery editing and data from a game server are outside v1.

## Connect another Rust game

Depend on [gw-design-link](../tools/design/link) in a development build. It uses Serde and JSON. The game launches the standalone editor with `gw_design_link::launch(editor_path, handler)`. Run it on a worker thread or from a paused authoring screen. The two processes exchange versioned JSON messages over private standard I/O. The editor uses a worker for requests. Reserve its stdout for the protocol.

1. Respond to `Request::Open` with `Reply::Project`. Supply the game title, revision, selected ID, part kinds, editable fields, compatible inputs, defaults, fixed IDs, flags, cases and supported actions.
2. For `Pick`, ask the game thread for the relevant live ID. The [world adapter](../tools/design/src/world.rs) uses `gw_play::play_observed` and a channel. For playtests, simulate a clean candidate built from the submitted draft.
3. Validate the revision, call `Project::validate` and enforce game rules before any write. Return the accepted project or an error. The game owns persistence and may limit file access. The reference adapter supplies file history, flags and agent reports. Other hosts implement their own persistence.
4. Use the [protocol types](../tools/design/link/src/lib.rs) to add game-specific fields. The optional zone canvas uses X and Z numbers, Size dimensions and Tint colour. Set `spatial_only` on scenery.
5. To show a level in 3D beside a record, add `places: [{record, path, names}]` to the project: the record's key, the plan or GLB's absolute path, and optional display names by room id. See [See a place in 3D](#see-a-place-in-3d).
6. Set `Kind.collection` to create an editor for a non-spatial content type. Supply a plural title, singular name and ordered field groups. `Field::Choice` provides a dropdown and `Field::Reference` selects a record of a specified kind. To support placement, set the collection's `placement` to a spatial kind with a required `Definition` reference. See the [item and enemy schemas](../tools/design/src/world/catalog.rs).

## Build and checks

```sh
cargo build --locked --release --manifest-path tools/design/Cargo.toml
cargo test --locked --workspace --manifest-path tools/design/Cargo.toml
cargo clippy --locked --workspace --all-targets --no-deps --manifest-path tools/design/Cargo.toml -- -D warnings
```

The standalone executable is `tools/design/target/release/gw-design`. On Linux use X11 or XWayland with `libxkbcommon-x11.so.0`; the editor asks winit for X11 even on a Wayland desktop (package `libxkbcommon-x11-0` on Ubuntu). The launcher also looks for `target/xlibs` in the editor’s checkout, even when you start the executable from another directory. The desktop app has been exercised on Linux X11 with software rendering. The world preview uses the software player, so Cinema lighting and materials need a separate check in the full game.
