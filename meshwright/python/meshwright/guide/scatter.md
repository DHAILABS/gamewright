<!--
meshwright guide source: chapter "scatter", served by guide(topic="scatter").
title: Scatter: many copies over a surface, the ground or along a path
guard: 438
names: scatter

Maintainers: new text on placing many copies (scatter, its filters, instances and checks) belongs
here. Never edit docs/GUIDE.md: run `uv run python -m meshwright._guides` after editing. Raise
`guard:` by exactly the words you add; add new public names to `names:`. See core.md's header.
-->
# Scatter: Many Copies Over a Surface

**Use this when** an asset needs many small copies of a few things: mushrooms on a log, pebbles, ferns or leaves on the ground, books along shelves, studs over a panel. One `mw.scatter(...)` spaces, filters, turns, sinks and shares them; never place dozens of copies in a loop. See `examples/mossy_log.py` (library entry `mossy_log`) and `examples/bookshelf_filled.py`.

```python
fungi = mw.scatter([big, small], over=log, facing="sides", mask="not cover",
                   clusters=(4, 0.12), count=32, scale=(0.75, 1.25), align=0.35, seed=seed)
pebbles = mw.scatter(pebble_kinds, region=1.0, avoid=log, count=30, merge=True, seed=seed)
books = mw.scatter(books, along=[line_1, line_2], over=[shelf_1, shelf_2], turn=0, sink=0)
```

- `mw.scatter(items, *, over=None, region=None, at=None, along=None, density=None, count=None, spacing=0.0, facing=None, within=45, height=None, slope=None, mask=None, avoid=None, scale=1.0, align=1.0, turn=180, tilt=0, sink=0.02, clusters=None, weights=None, merge=False, name=None, seed=None, pile=False) -> Group | Part`
  - Where: `over=part` (or a list) on its surface; `region=(width, depth)` or `region=radius` on the ground round `at`; `along=path` (or a list) one after another, +X along the path, resting on `over`.
  - How many: fills (Poisson disc) unless `count=` or `density=` (per m², per m along a path). `spacing` is the gap between footprints (seen from above: a tree's crown, not its trunk), so copies never meet at `spacing >= 0`; below 0 they overlap and `scatter_overlap` says so. For fruit heaped in a crate use `pile=True` (with `over=`): each copy drops onto those below. `weights` picks among `items`.
  - Filters: `facing` (a direction or `"sides"`) within `within`°, `height=(lo, hi)` (world `y`, m), `slope=(lo, hi)`°, `mask="cover"|"stain"|"not cover"|"not stain"` or an `mw.image` seen from the top (white keeps), `avoid=` parts (no copy inside or under them, judged up a tall copy's height), `clusters=(n, radius)`.
  - Each copy turns to the surface by `align` (0 upright, 1 along the normal), spins up to `turn`°, leans up to `tilt`°, takes one of four sizes in `scale=(lo, hi)`, and sinks `sink` of its height (more where it overhangs a curve).
  - Copies share one mesh per item and size (glTF instances); the budget counts each mesh once (`report["scatter"]`). `merge=True` returns one Part: use it for `mw.rock` pebbles, which never instance. Alike parts of a group item are joined into one mesh. `report["budget_triangles"]` is what the budget judges.
  - Same seed, same copies; the default seed comes from `name` (default `<over>_scatter`). Copies are named `<name>_<item>_<n>`.

Checks: `scatter_floating` (a copy off its surface), `scatter_overlap` (copies through each other), `scatter_empty` (under half placed; says which filter took them), `scatter_short` (under 90% placed), `hidden_parts` (only copies hidden whole, one line per scatter). The parts tile lists one line per scatter. A ground scatter makes the ground hold what rests on it (`floating_parts`). Toon outlines every copy: raise `outline_budget=`.
