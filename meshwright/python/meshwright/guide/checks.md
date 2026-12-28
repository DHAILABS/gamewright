<!--
meshwright guide source: chapter "checks", served by guide(topic="checks").
title: Checks, reports and views: the sheet, single views, the command line and MCP options, report.json and pitfalls
guard: 1822
names: locate

Maintainers: new text on sheet tiles and render modes, command-line and MCP options, report.json keys, warning codes and general pitfalls belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Checks, Reports, and Views

**Use this when** reading any build's result: every sheet tile and single view, the render modes,
the command-line and MCP options, every key of `report.json` and every warning code, and the
pitfalls that cause most warnings. The core summarises it; checks that belong to one topic are
also explained in that topic's chapter.

<!-- section: views -->
## Multi-View Sheet, Single-Tile Renders, CLI and MCP

Every build with `--render sheet` (the default) writes `<name>.png` (768×768) and
`<name>_sheet.png` (1536×1024 base; **+1 column** each for joints, `cutaway`, a far form, `tile=`
(`tiled`) and a reference picture beside it (`reference`)),
all 512×512 tiles at one shared scale:

| | Col 1 | Col 2 | Col 3 | Moved *(joints)* | Cut *(cutaway)* | Far *(if `far()`)* |
|---|---|---|---|---|---|---|
| **Row 1** | **front left** — 3/4 view showing front & own left (35°/30°) | **front** — ortho of front (+Z; own left on picture's right) with grid | **left** — ortho of own left side (+X; front on picture's left) with grid | **moved: front left** — joints at `max` | **cut: front left** — clipped above `cutaway` | **far** — near & far at ~60 m (hard pixels) |
| **Row 2** | **back right** — opposite 3/4 showing back & own right (215°/30°) | **top** — ortho from above (+Y; front at bottom, own left on right) | **parts** — legend strip (up to 16 + `+N more`), flat colours, socket crosses & bones overlay | **moved: left** — ortho own left, joints at `max` | **cut: top** — ortho top, clipped above `cutaway` | **far: outline** — front & left silhouette overlap |

**How to use the sheet:**
- Read **front** and **left** against the 0.1 m / 1 m grid and dark `y = 0` ground line for exact
  dimensions and grounding.
- Read **parts** (dedicated left legend strip never overlaps the asset) to verify part placement
  and socket positions (marked with small crosses).
- Read **moved: front left** and **moved: left** to verify every hinge swings the intended way,
  every slider moves the right distance, and moving parts do not clip or detach.
- Read **cut: front left** and **cut: top** when `cutaway` is set: everything above `cutaway` metres
  is removed, exposed back faces are shaded darker so cut walls read as solid thickness bands, and
  interior parts seen in the cut tiles count as visible for `hidden_parts`.
- Read **far** and **far: outline** when the asset has a far form: `far="auto"` on the asset, an
  asset made only of `mw.rock`s, or a `def far(seed: int = 0) -> mw.Asset:` next to `build()`. Every build writes `<name>_far.glb`, enforces `far`'s own triangle budget, and
  warns if front or left low-res silhouette IoU drops below `0.80` (`far_outline`) or average
  silhouette colour diverges (`far_colour`, sRGB RMS ≥ `0.12`).

**CLI and MCP options (including variants, forms, and reference images):**
- `meshwright build SCRIPT [--seed N | --seeds 0-3] [--forms a,b] [--out DIR] [--render MODE] [--style S] [--look L] [--quality Q] [--only NAMES] [--beside IMAGE] [--print FORMAT ...]` (`--help` lists all) <!-- local-only -->
- `meshwright library search|show|add ... [--library DIR]` <!-- local-only -->
- `meshwright guide [--topic TOPIC | --pack P --style S | --packs]` prints the core, a chapter, a pack, or everything (`--topic all`). <!-- local-only -->
- MCP: `build(script, seed=0, seeds=None, forms=None, out_dir=None, render="sheet", style=None, quality="standard", look=None, only=None, print=None, ...)`: `script` is the path of the `.py` file; the tool's description gives the rest. <!-- local-only -->
- MCP tools: `build`, `guide(topic=None, pack=None, style=None)`, `search_library`, `get_entry`, `add_to_library`, `handoff`, `looks`, `look_lab`, `house_style`, `house_style_check`, `import_model`, and `import_image` (local).
- An MCP `build` reply ends with `read` (each code's guide section, as
  `guide(topic="shapes/seating")`) and `next` (the first problem's fix). `handoff(asset)` returns one
  block (request, purpose, style, pack, script, last report, notes, next step) for a fresh
  conversation or subagent to pick the asset up; start scripts with `# request:`, `# purpose:` and
  `# style:` lines.
- Passing `--seeds` / `seeds=[0, 1, 2, 3]` builds every seed (including clips if present), writes
  `<name>_s<seed>.glb` (plus `<name>_s<seed>_far.glb` if `far()` exists), one
  `<name>_s<seed>_report.json` per seed, a `<name>_lineup.png` showing all seeds side by side at
  one shared scale (`--lineup-view` / `lineup_view`: `'front'` default, `'front left'`, or `'top'`
  to show snow or top detail), and a summary `report.json` flagging any seed with errors or warnings.
- `MODE` can be `"sheet"` (default), `"view"` (the 768 px preview only), `"none"`, `"film <clip>"`, `"focus: <part>"`
  (frames one part or group close-up in the active sheet style with mm bounds in the caption), or
  **any single tile name**
  (`"front left"`, `"front"`, `"left"`, `"back right"`, `"top"`, `"parts"`, `"moved: front left"`,
  `"moved: left"`, `"cut: front left"`, `"cut: top"`, `"far"`, `"tiled"`, `"uv front left"`;
  underscores allowed) to render that view alone at **1024 × 1024**. In `toon`, `painted` and
  `realistic` a single view (and in every style `"none"`) skips the checks that need the sheet's views
  (`hidden_parts`, `glow_unlit`; in toon `outline_gap`, `toon_banding`) and lists them in
  `checks_skipped`; `"sheet, front left"` runs them and adds the view.
  A comma-separated list (`"film walk, film attack"`, `"sheet, focus: knob"`) renders each.
  `"focus: microwave from back"` (`front`, `left`, `right`, `back left`, `top`, `below`, ...)
  looks from that side, cutting away what stands in front of the part's bounding sphere (a part
  right against it, such as a box under its lid, stays: add `only="lid"` to draw the part alone); `"inside at=(0,1.6,2)
  look=(0,1.2,-1.7)"` stands the camera inside a room. A list's pictures are in `files["views"]`,
  named by what they show.
  Use `--render "uv front left"` to inspect the 0.25 m UV checker (numbered every metre).
  Views that belong to one topic are in its chapter: `maps`, `pbr front left` (`realistic`),
  `atlas` (`painted`), `pattern` (`soft`), `materials`, `collision`, `lod`, `morphs` (`export`), `dial: <dial>`, `looks` (`looks`).
- **`--only "skull, jaw*"`** (or `only=`; `*` and `?` are wildcards; with `--render "film <clip>: 8"` it films a small moving part) builds and renders only those
  parts or groups, for close-ups of a crowded asset; `report["only"]` marks the partial build. On a
  script with FORMS it builds the first form, or the one form `forms=` names (`report["only_form"]`).
- **`--beside IMAGE`** (or `beside=`) puts a reference PNG or JPEG beside your render: on a sheet it adds a right-hand column (`reference` + `--beside-view`, default `"front left"`); on a single tile, filmstrip, or `--seeds` lineup it places the reference picture side by side. <!-- local-only -->
- To choose or check a look, call `look_lab` before building (`looks`).

<!-- section: notes -->
## Notes on a Model

The user can click a spot on a model on the website and leave a note. Open notes for an asset
come with every `build` reply for that asset name (passed as `locate=` and `marks=`), and
`report["located"]` answers each (`id`, `text`): the `part` (`source_part` inside a merged
part; on a rig, `bone`), its `group` and `joint`, `material`, `side` (`"top"`, `"front left"`),
and `script`, the line that made the part as it is now (`asset.py:40`, or
`asset.py:12 -> library/table/asset.py:40` through a helper or library entry). `rest_point` is
the point in the rest pose for a note made mid-clip; `stale: true` means the note no longer
touches the model (the nearest part is still named).

To act on a note, go to its `script` line, change that part and keep its name, so the note's
`anchor` still finds it. Build with `marks=` (the notes, or `{"anchor": ...}`) to check the
change: numbered pins on the sheet, filled where seen, hollow where hidden; `"focus: mark 2"`
frames one, and `report["marks"]` lists where each is seen. `notes(asset)` shows them with the
pictures of what the user saw. Close each one with `close_note(note_id, reply)` when done.
- Locally: `mw.locate("asset.py", points)` or `meshwright locate asset.py --points notes.json`. <!-- local-only -->

<!-- section: pitfalls -->
## Pitfalls and Reading `report.json`

- **Contact is checked on real triangles (1 mm tolerance).** Overlapping bounding boxes are not
  enough—a sloping rod must physically meet the part it attaches to, or you get `floating_parts`.
  Things meant to stand apart (a still life, letters): `mw.asset(..., apart=True)` holds every item
  of the asset that stands on the ground (y = 0), or `apart=["group"]` that group's items. A piece
  off the ground, or part of an item, still floats.

- **Never remove detail to silence a warning.** Fix the underlying geometry/UV cause or state an
  explicit allowance with `mw.allow(check, part, reason=...)`.
- **Pieces that part on purpose when moved** (`floating_when_moved` on a loose skeleton or chain):
  `mw.allow("floating_when_moved", part, reason=...)`, or `loose=True` on the clip or group.
- **How to read `report.json`:**
  - `ok` / `clean`: `ok` is `true` when `errors == []`; `clean` is `true` only when both `errors`
    and `warnings` are empty. `render="none"` skips the checks that need pictures and names them in
    `checks_skipped`: build with a sheet before trusting `clean`. On error, previous build files are deleted and only `report.json` is
    written. MCP `build` replies put `ok`, `clean`, `errors`, and `warnings` first and compact
    repeats with a pointer to `report.json`.
  - `errors`: the common ones are `script_error` (the traceback's line), `over_budget`, `render_error`,
    `model_missing`, `image_missing`, `expectation_failed`, `clip_loop`, `out_of_memory`.
    `over_budget` names the triangles, the budget and `"budget_that_passes"`. Typical counts in the
    examples: a small prop (barrel, tin, bucket) 300–2,500; a large prop (bench, chest, well, stall)
    2,500–10,000; a building 600–5,000; a rigged character 12,000–50,000.
  - `warnings`: every warning carries `"class": "defect" | "fixable" | "advice"`. Fixable
    (`scatter_short`: clearly fewer copies than asked, with the reason; `cards_sparse`: fur too
    thin to cover a small part, with the density to ask for; `texel_density` when a set is so big its
    sheet collapses, naming the largest parts: raise `texture_size=`, lower their weights, or split
    the set; otherwise it is advice) blocks the library like a defect. Defects (`not_grounded`,
    `sunk_too_deep`, `floating_parts`, `floating_pieces`, `floating_when_moved`, `hinge_off_part`, `joint_far`,
    `socket_outside`, `inside_out`, `repeated_geometry`, `coplanar_overlap`, `tips_over`,
    `sweep_pinch`, `clip_below_ground`, `clip_foot_slide`, `cloth_through`, `cloth_floating`,
    `rope_floating`, `settle_incomplete`, `collision_missing`, `lightmap_uv_overlap`, `glow_unlit`,
    `glass_thin`, `transparent_inside`, `decal_off_surface`, `bake_miss`, `tile_seam`) block the
    library unless allowed with `mw.allow(..., reason=...)`. Every other code is advice, for example (`uv_stretch`,
    `texture_budget`, `atlas_seam`, `painted_flat`, `painted_value`, `off_palette`, `hidden_parts`,
    `faceted_curve`, `metal_tint`, `far_outline`, `far_colour`, `cutout_fringe`, `outline_gap`,
    `toon_banding`, `split_tiny`, `cloth_stretched`, `image_*`, `decal_stretched`,
    `collision_loose`) never blocks the library, but stops `clean`: a part hidden on purpose (a nail head under a prop) takes `mw.allow("hidden_parts", part, reason=...)`. Aim for `clean: true`. Print warnings (class `"print"`) never block the library either. `sunk_too_deep` fires past a third of a part's own height (a wheel 25 mm into the ground passes); over terrain,
    it measures a part from the ground under it, not from `y = 0`.
  - `expectations` / `allowances`: per-assertion `passed` and `measured_m`, and every declared
    allowance with its `reason` and `used` flag.
  - `notes`: optional informational notes (e.g. `metal_tint_blacking` when a dark tint on a metal base is promoted to a `blacking` film).
  - `parts`: `name`, `path`, `triangles`, `color` (`{"name", "hex"}`), `visible` (`true`/`false`/`null`), `bounds_m`.
  - `size_m`, `bounds_m`, `triangles`, `budget`, `files`, `timings_ms`, and `library` (the entries this build loaded).
  - Topic keys are in their chapters: `joints`, `sockets` (`joints`), `clips`, `rig` (`creatures`, `rigs`), `far` (`stone`), `toon`, `omitted_parts` (`toon`), `textures`, `atlas` (`realistic`, `painted`), `print` (`printing`).
