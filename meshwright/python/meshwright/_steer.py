"""Slice 36: build replies that steer. Every error and warning code maps to the guide's chapter (and
section) that explains its fix, with the fix in one line.

This is the one place the map is kept. `read_for(code)` gives the guide call to make,
`fix_for(code)` the one-line fix, and `next_step(report)` the one `next:` line of a build reply.
The packs' checklists (`meshwright._packs`) and the handoff (`meshwright._handoff`) read it too.
`tests/test_slice36_packs.py` checks that every code in the `checks` chapter and every code the
Rust side emits is here, and that every home is a chapter or a marked section that exists.

A home is `"chapter"` or `"chapter/section"` (a `<!-- section: name -->` in the chapter's
source); `guide(topic=home)` serves exactly that text.
"""

from __future__ import annotations

from typing import Any, Mapping

# code -> (home, one-line fix)
CODES: dict[str, tuple[str, str]] = {
    # --- errors (the build stopped, or failed what the script stated) ---
    "script_error": ("core", "Read the traceback in the message and fix the script line it names."),
    "bad_return": ("core", "`build()` must return `mw.asset(name, *parts)`."),
    "no_build": ("core", "Define `def build(seed: int) -> mw.Asset:` in the script."),
    "script_not_found": ("core", "Pass the path of a script file that exists."),
    "no_make": ("library", "A part's script must define `make()`, every argument with a default."),
    "render_error": ("checks/views", "Use a render mode the `checks` chapter lists; `render=\"sheet\"` always works."),
    "timeout": ("checks/views", "Build less at once: fewer copies or parts, `quality=\"draft\"`, or `only=` for a close-up."),
    "out_of_memory": ("checks/views", "Build less at once: fewer copies, a smaller `texture_size=`, or `only=`."),
    "invalid_only": ("checks/views", "`only=` names parts or groups that exist (`*`, `?` wildcards) and builds one "
                     "asset: no `seeds`; with FORMS, one form or the first."),
    "invalid_forms": ("buildings/forms", "Ask only for forms the script's `FORMS` lists."),
    "invalid_notes": ("checks/notes", "Pass notes as a list of `{\"id\", \"point\": [x, y, z], \"text\"}`."),
    "invalid_house_style": ("looks/house", "Name a saved house style (a library entry or house_style.json), or pass house_style=\"none\"."),
    "house_style_drift": ("looks/house", "Use `mw.house(\"<role>\")` for colours and drop the script's own `look=`/`style=`."),
    "over_budget": ("checks/pitfalls", "Fewer triangles: fewer segments, `mw.merge`, a simpler far form, or a larger `budget=` if the request allows."),
    "clip_loop": ("creatures/bones", "Make a looping clip's last key match its first, or set `loop=False`."),
    "expectation_failed": ("shapes/seating", "Move the parts until the stated `mw.expect_*` holds; correct the expectation only if it was wrong."),
    "image_missing": ("pictures", "Import the picture first (`import_image`) and use the name it was given."),
    "model_missing": ("models", "Import the model first (`import_model`) and use the name it was given."),
    # --- slice 29: printing (class "print", only when printing) ---
    "invalid_print": ("printing/files", "Use print options the `printing` chapter lists (a clip the asset has, height_mm or scale)."),
    "print_thin_wall": ("printing/checks", "Thicken the named parts to the process's minimum wall, print larger, or pick a finer process."),
    "print_small_detail": ("printing/checks", "Make the named detail at least the minimum detail (wider, taller), print larger, or drop it."),
    "print_floating": ("printing/checks", "Join the named pieces to the body, or allow `floating_parts` to print each as its own object."),
    "print_trapped_volume": ("printing/checks", "Give the hollow a way out (`drain_holes=` when hollow), or fill it in the script."),
    "print_overhang": ("printing/checks", "Advice: supports will be added; slope the named faces to 45 degrees or less to avoid them."),
    "print_bump": ("printing/checks", "Advice: cut the named part into the surface if a recess is meant (it prints as a bump)."),
    "print_open_parts": ("printing/files", "Give the named open parts thickness in the script, or keep them thickened to the minimum wall."),
    "print_coarse_grid": ("printing/files", "Advice: pass `resolution_mm=` or print smaller for the finest detail."),
    "print_not_solid": ("printing/checks", "The engine's fault: report it with the script."),
    # --- slice 29b: print shops, fits, holes, text ---
    "print_too_big": ("printing/shop", "Print smaller (`height_mm=`), split the model, or pick an offer with a larger maximum size."),
    "print_fit_fuses": ("printing/shop", "Widen the hinge's gap to the material's minimum gap (`clearance_mm=`), or pick a finer material."),
    "print_fit_apart": ("printing/shop", "Advice: model the fitted parts touching; the print makes the gap."),
    "print_small_hole": ("printing/shop", "Advice: make the hole at least the material's minimum hole, or drop it and drill after printing."),
    "print_text_small": ("printing/shop", "Advice: make the letters' strokes and relief what the report asks, print larger, or pick a finer material."),
    # --- imported models (import_model's problems) ---
    "mesh_open": ("models", "The model has holes: expect gaps in contact checks, or close it before importing."),
    "mesh_nonmanifold": ("models", "Edges shared by more than two faces: repair the model or use it as a reference only."),
    "mesh_inside_out": ("models", "Faces point inward: flip the model's normals before importing."),
    "mesh_degenerate": ("models", "Zero-area triangles: clean the model, or ignore if it looks right."),
    "mesh_heavy": ("models", "The model has more triangles than the budget allows: `triangles=` on `mw.mesh` reduces it."),
    "boolean_missed": ("shapes/cuts", "The cutter does not touch the part: move it into the part before `cut`/`union`/`intersect`."),
    "text_overflow": ("shapes/cuts", "The letters do not fit the face: a smaller `height`, fewer letters, or a larger face."),
    "shape_overflow": ("shapes/cuts", "The shape does not fit the face: make it smaller or move `at=` onto the face."),
    "mesh_scale": ("models", "The model's size looks wrong for metres: pass `size=` or `scale=` to `import_model`."),
    # --- placement and contact ---
    "not_grounded": ("shapes/seating", "Rest the lowest part on y = 0: `.place(\"bottom\", at=mw.ORIGIN)` or `.seat(...)`."),
    "sunk_too_deep": ("shapes/seating", "Raise the part so it rests on the ground or its support instead of sinking into it."),
    "floating_parts": ("checks/pitfalls", "Make the part touch what holds it (real triangles, 1 mm): `.seat`, `.place`, a longer rod; `apart=True` for things that stand apart."),
    "floating_pieces": ("shapes/mirroring", "A merged part has a loose piece: move it into contact or make it its own part."),
    "floating_when_moved": ("joints/pitfalls", "Hinge or bone the piece with what it moves with; for a loose chain, `loose=True` or `mw.allow(..., reason=...)`."),
    "coplanar_overlap": ("checks/pitfalls", "Two faces share a plane and flicker: inset or raise one by a millimetre or two."),
    "repeated_geometry": ("checks/pitfalls", "Two identical parts sit in the same place: remove the duplicate."),
    "inside_out": ("checks/pitfalls", "A part's faces point inward: a negative size or a mirrored copy; build it the right way round."),
    "tips_over": ("checks/pitfalls", "The centre of mass is outside the footprint: widen the base or move weight down."),
    "split_tiny": ("stone/checks", "Fewer pieces in `split()`: each at least 2% of the volume."),
    "hidden_parts": ("checks/pitfalls", "A part no view can see: remove it, or show it with `cutaway`, an opening or `mw.allow`."),
    # --- joints and sockets ---
    "hinge_off_part": ("joints/pitfalls", "Put the hinge axis on the part's edge (`at=part.at(\"bottom_back\")`), not in empty space."),
    "joint_far": ("joints/pitfalls", "The joint's pivot is far from its part: give the pivot at the part's edge."),
    "socket_outside": ("joints/pitfalls", "Put the socket on or inside the part that carries it."),
    # --- curves ---
    "sweep_pinch": ("curves", "The path bends tighter than the outline's size: widen the bend or shrink the outline."),
    "faceted_curve": ("curves", "Raise `detail` or `sides` on that curved part."),
    # --- creatures and rigs ---
    "clip_below_ground": ("creatures/bones", "Raise the pose or shorten the stride so no bone goes below y = 0 during the clip."),
    "clip_foot_slide": ("creatures/bones", "Plant the feet: match the stride to the body's speed, or use `mw.walk`."),
    "cards_sparse": ("creatures/fur", "Ask for the density the warning names, or give the small part a fur-coloured base."),
    "skin_unweighted": ("rigs", "Move the rig's landmarks so every part of the body is near a bone, then `rig.bind` again."),
    "beyond_human": ("rigs/fit", "Advice: one or more mw.person dials are pulled past the human range; pull them inside the named range for realistic proportions."),
    "adult_only_dial": ("rigs/fit", "Advice: use anatomy=True for nipple and areola dials or the male penis dial. Bust shape dials apply to women."),
    "garment_pokes_through": ("rigs/fit", "Bind fitted clothing with `p.bind(part, follow_skin=True, over=...)` or raise `clearance=` so no point sits inside skin or a layer beneath."),
    "rigid_part_bends": ("rigs/fit", "Bind rigid metal/wood fasteners (brooches, buckles, pins) to a single bone with `p.bind(part, follow_skin=False, bone=...)` instead of `follow_skin=True`."),
    "stiff_part_stretches": ("rigs/fit", "Reduce stiff leather stretch across flexing joints (bind rigid uppers/belts to one bone or add ease across the bend)."),
    "attachment_slips": ("rigs/fit", "Bind the rigid attachment and its supporting surface to the same bone (`p.bind(part, follow_skin=False, bone=..., seat=...)`) so it stays seated within 3 mm."),
    "skin_stretches": ("rigs", "Move the joint to where the body bends, or add a bone there."),
    "skin_crosses_gap": ("rigs", "Bind with `rig.bind`; if it still fires, separate the limbs in the rest pose."),
    "limb_through_body": ("rigs", "Widen the stance or turn the arms out so limbs clear the body during the clip."),
    "joint_bends_backward": ("rigs", "Fit the rig with knees and elbows pointing the right way."),
    "foot_slides": ("rigs", "Fit the feet on the ground in the rest pose; match the clip's stride to the body."),
    "foot_sinks": ("rigs", "Put the feet at y = 0 in the rest pose."),
    "finger_intersection": ("rigs/fit", "Ease the curl or spread the named fingers at the reported frame."),
    # --- buildings, terrain, scatter, soft goods ---
    "tile_seam": ("buildings/forms", "Make the piece's edges match across the tile: same profile at both ends."),
    "scatter_short": ("scatter", "Under 90% placed: fewer or smaller copies, a larger area, or a smaller `spacing`, as the reason says."),
    "scatter_empty": ("scatter", "Under half placed: loosen the filter the warning names, or scatter over a larger surface."),
    "scatter_floating": ("scatter", "Scatter over the surface the copies rest on (`over=`), not near it."),
    "scatter_overlap": ("scatter", "Raise `spacing` to 0 or more."),
    "cloth_through": ("soft", "Give the cloth more clearance from the solid or more settle steps."),
    "cloth_floating": ("soft", "Lower the cloth onto what holds it, or pin it there."),
    "cloth_stretched": ("soft", "Add slack, or widen the cloth between pins."),
    "rope_floating": ("soft", "Let the rope rest on what it lies on: `settle=True` with `settle_on=\"ground\"` or `over=` supports, or a lower start."),
    "settle_incomplete": ("soft", "Leave `steps` out (auto), or hold the cloth or rope up (`pin`, `drape_over`, `over=`)."),
    "collision_missing": ("export/game", "Add `collision=\"auto\"` on `mw.asset`, or `.collide(...)` / `mw.collider(...)` on the parts a player touches."),
    "collision_loose": ("export/game", "Fit the shape closer: `.collide(\"convex\")` or a hand-made `mw.collider` that hugs the part."),
    "lightmap_uv_overlap": ("export/game", "Overlapping islands in `lightmap_uv=True`: give shared copies their own parts, or split large parts."),
    # --- looks and styles ---
    "off_palette": ("shapes/palettes", "Use a palette colour name (or add the colour to the palette)."),
    "outline_gap": ("toon", "The outline is too thin to read on that part: `part.outline(<the width the warning names>)`, or a thicker part."),
    "outline_budget": ("looks/fine", "Thinner outlines on fine parts, `detail(\"fine\")` on small ones, or a larger budget."),
    "toon_banding": ("toon", "The part reads as one flat band: bevel, curve or turn it so light falls across it."),
    "glow_unlit": ("toon", "The glowing part is hidden inside other geometry: move it where it is seen, or open what hides it."),
    "painted_flat": ("painted", "Add value contrast: darker crevices, a lighter top, brushwork."),
    "painted_value": ("painted", "Spread the values: make darks darker and lights lighter."),
    "atlas_seam": ("painted", "Fewer, larger UV islands on that part, or a larger `texture_size=`."),
    "uv_stretch": ("realistic/views", "Split that part into simpler parts, or bend, twist or displace it less."),
    "texel_density": ("realistic/views", "Raise `texture_size=`, lower the part's `texels(weight=)`, or split the set."),
    "tile_repeats": ("painted", "Use `tile=\"auto\"` on tiled images, a larger tile `size=`/`scale=`, or break big faces into `mw.boards`/`mw.blocks`."),
    "text_unreadable": ("pictures", "Emboss the letters (`emboss(mw.text(...))`), raise the part's `texels(weight=)`, or build with `texture_size=` and `quality=\"final\"`."),
    "texture_budget": ("realistic/views", "Lower `quality=`, or raise the asset's `textures=` to the size wanted."),
    "metal_tint": ("realistic/views", "Tint metals lightly; for blackened iron use a `blacking` coating."),
    "metal_tint_blacking": ("realistic/views", "A note: the dark tint became a `blacking` film. Nothing to fix."),
    "bake_miss": ("stone/checks", "Keep `bake_from(high)` close around the low mesh, so its rays hit `high`."),
    "cutout_too_fine": ("realistic/views", "Raise the `cutout=` pattern's `scale=`."),
    # --- glass, pictures ---
    "glass_thin": ("glass", "Make the glass part at least 2 mm thick."),
    "transparent_inside": ("glass", "Put something opaque behind or inside the glass (the liquid or the contents the request implies)."),
    "cutout_fringe": ("glass", "Match the masked material's edge colour to its opaque colour."),
    "decal_off_surface": ("pictures", "Place the decal on the part's surface (`seat` it), not in the air."),
    "decal_stretched": ("pictures", "Match the decal's aspect to the picture's, or place it on a flatter area."),
    "image_lit": ("pictures", "The picture has baked light: use a flat, evenly lit picture or `delight`."),
    "image_blurry": ("pictures", "Use a sharper or larger picture."),
    "image_repeats": ("pictures", "A tile repeats visibly: use a larger tile or break it up."),
    "image_seam": ("pictures", "The tile's edges do not match: make it seamless before importing."),
    # --- far forms ---
    "far_outline": ("stone/natural", "Use `far=\"auto\"`, or make `far()`'s silhouette follow the near form's."),
    "far_colour": ("stone/natural", "Give the far form the near form's main colours."),
}

# `image_*` in the checks chapter stands for every image code.
WILDCARDS = {"image_*": "pictures"}

CLEAN_NEXT = "look at the sheet and compare it with the request"


def home_for(code: str) -> str | None:
    """The chapter or `chapter/section` that explains `code`, or None if unknown."""
    hit = CODES.get(code)
    if hit:
        return hit[0]
    for pattern, home in WILDCARDS.items():
        if code.startswith(pattern.rstrip("*")):
            return home
    return None


def read_for(code: str) -> str | None:
    """`guide(topic="...")` for a code, or None if the code is unknown."""
    home = home_for(code)
    return f'guide(topic="{home}")' if home else None


def fix_for(code: str) -> str | None:
    hit = CODES.get(code)
    return hit[1] if hit else None


def _where(issue: Mapping[str, Any]) -> str:
    if isinstance(issue.get("part"), str):
        return f" on {issue['part']}"
    if isinstance(issue.get("parts"), list) and issue["parts"]:
        return " on " + ", ".join(str(p) for p in issue["parts"][:3])
    return ""


def next_step(report: Mapping[str, Any]) -> str:
    """The one `next:` line of a build reply."""
    errors = list(report.get("errors") or [])
    warnings = list(report.get("warnings") or [])
    if errors:
        first = errors[0]
        code = str(first.get("code") or "error")
        fix = fix_for(code) or str(first.get("message") or "read the error's message")
        return f"fix the first error ({code}{_where(first)}): {fix}"
    if warnings:
        first = warnings[0]
        code = str(first.get("code") or "warning")
        fix = fix_for(code) or str(first.get("message") or "")
        return f"fix the first warning ({code}{_where(first)}): {fix}".rstrip(": ")
    if report.get("checks_skipped"):
        return 'build with render="sheet" so every check runs, then ' + CLEAN_NEXT
    return CLEAN_NEXT


def read_lines(report: Mapping[str, Any]) -> dict[str, str]:
    """Once per distinct code (errors first, then warnings): code -> `guide(topic="...")`."""
    out: dict[str, str] = {}
    for item in list(report.get("errors") or []) + list(report.get("warnings") or []):
        code = str(item.get("code") or "")
        if code and code not in out:
            read = read_for(code)
            if read:
                out[code] = read
    return out
