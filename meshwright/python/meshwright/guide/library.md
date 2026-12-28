<!--
meshwright guide source: chapter "library", served by guide(topic="library").
title: The asset and part library: search, reuse and add
guard: 608
names: Library library

Maintainers: new text on the library workflow, mw.library() and the library tools belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Asset and Part Library

**Use this when** starting any asset (search the library before writing a script), reusing a part
such as a planked top or a hinged lid, or saving accepted work. The entries are listed in the
core.

A **library** is a folder of accepted **assets** (`build(seed) -> Asset`) and reusable **parts**
(`make(...) -> Part | Group`), each stored with its script, report metadata, and diagnostic sheet.
meshwright finds it from `--library DIR`, else `MESHWRIGHT_LIBRARY`, else `./library` if present. <!-- local-only -->

**Workflow — start from the library, not a blank file:**
1. **Search first.** Call `search_library(query=..., kind=..., tags=..., min_size=..., max_size=..., max_triangles=...)`
   (sizes in metres as a dict, `{"width": [0.5, 1.0]}`) before writing a new script. Part hits include the `make(...)`
   signature and docstring; no images are returned.
2. **Inspect the closest entry.** Call `get_entry(name)` (or `meshwright library show NAME`) to read
   its metadata, full script text, and sheet image. Either import reusable parts directly or adapt the
   closest asset's structure, dimensions, and colours.
3. **Import in your script with `mw.library()`.**
   ```python
   lib = mw.library()                  # the library this build runs with
   make_top = lib.part("planked_top")  # a part entry's make(...) function
   ref = lib.asset("table_square")     # an asset entry's module (build + helpers)
   ```
   Every entry loaded during a build is recorded in `report.json` under `"library"`.
   `mw.library()` returns an `mw.Library` (`.part`, `.asset`, `.mesh`, `.path`, and
   `.used_entries()` naming the entries loaded so far); `lib.mesh(...)` is in `models`.
   - **Use `lib.asset(name).build(seed)`** when you want a whole entry inside your asset with its
     pieces, sockets and joints (below).
   - **Use `lib.part(name)(...)`** for a piece you size with arguments.
   - **Use `lib.mesh(name)`** for one still mesh, when the pieces are not wanted.
4. **Save accepted work back to the library.** Once your build has zero errors and zero unallowed
   `defect` warnings and looks right on the sheet, add it with `add_to_library(...)` (or
   `meshwright library add ...`). Errors, unallowed `defect` warnings, and overwrites without
   `replace=True` are refused; `advice` and `print` warnings never block—they are stored on the entry and shown
   by `get_entry` and `search_library`. **Never remove detail to silence a warning**; fix the cause
   or declare an allowance with `mw.allow(..., reason=...)`. The entry keeps a copy of every model
   and picture the build used, in its own `models/` and `textures/`, so it still builds after the
   originals are gone.

## A Library Asset Inside Yours

`build(seed)` returns an Asset. Give it to `mw.asset(...)` or `mw.group(...)`, or call
`.group("barrel_left")` on it: it becomes a Group that moves, turns, places and scales as any group.
Every name inside gets the group's name as a prefix (`barrel_left_body`, socket `chest_loot`), so give
two copies two names. Colours and materials stay on its parts; your asset's style, look, palette and
budget win. Its joints come along; its `clips=` stay behind. Advice warnings from inside an entry come folded into one per
entry and code (`"from_library": true`); fix only the defects. `apart=True` below says the counter
and barrels stand apart on the ground.

```python
def build(seed: int = 0) -> mw.Asset:
    lib = mw.library()
    frame = lib.part("leg_frame")(width=1.6, depth=0.8, height=0.86, leg_width=0.07)
    top = lib.part("planked_top")(width=1.6, depth=0.8, thickness=0.04, boards=4, seed=seed)
    counter = mw.group("counter", frame, top.place("bottom", at=frame.at("top")))
    barrel = lib.asset("barrel")
    left = barrel.build(seed).group("barrel_left").place("bottom", at=(-1.2, 0, 0))
    right = barrel.build(seed + 1).group("barrel_right").place("bottom", at=(1.2, 0, 0))
    return mw.asset("stall", counter, left, right, apart=True, budget=2000)
```

## Example: Using `lib.part` (`potting_stand`)

```python
import meshwright as mw


def build(seed: int = 0) -> mw.Asset:
    lib = mw.library()
    planked_top = lib.part("planked_top")
    leg_frame = lib.part("leg_frame")

    width, depth, height, top_t = 0.90, 0.50, 0.80, 0.045
    frame = leg_frame(width=width, depth=depth, height=height - top_t, leg_width=0.07)
    top = planked_top(width=width, depth=depth, thickness=top_t, boards=3, seed=seed).place(
        "bottom", at=frame.at("top")
    )
    return mw.asset("potting_stand", frame, top, budget=250)
```
