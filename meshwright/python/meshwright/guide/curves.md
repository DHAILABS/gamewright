<!--
meshwright guide source: chapter "curves", served by guide(topic="curves").
title: Curves: paths, tubes, sweeps, bends, twists and copies along a path
guard: 524
names: Path path arc ring helix hang tube sweep circle rect .along .bend .twist .surface_at

Maintainers: new text on paths, tubes, sweeps, 2D outlines, bend/twist/along and advice for curved
objects belongs here. Never edit docs/GUIDE.md: run `uv run python -m meshwright._guides` after
editing. Raise `guard:` by exactly the words you add; add new public names to `names:`. See
core.md's header.
-->
# Curves: Paths, Tubes, Sweeps, and Bends

**Use this when** a part follows a curve: pipes, spouts, handles, railings, chains, cables, bent
brackets, scrolls, rings, coils, or copies set along a curve. Examples: `examples/teapot.py`,
`examples/street_lamp.py`, `examples/garden_gate.py`. Ropes and hoses that settle under gravity
are in `soft`.

## Paths, tubes, sweeps, deformations, and stamps

- **Paths** (`Path`, immutable, metres):
  - `mw.path(*points, smooth=True, closed=False)` — smooth Catmull-Rom curve (`smooth=False` for
    sharp corners) through 3D points (`Point` or `(x, y, z)`).
  - `mw.arc(start, through, end)` — circular arc through three non-collinear points.
  - `mw.ring(center, radius, *, about="up")` — closed circle perpendicular to `about`.
  - `mw.helix(center, radius, height, turns, *, about="up")` — spiral rising `height` along `about`
    from `center` (the bottom of the coil).
  - `mw.hang(start, end, *, sag)` — catenary curve sagging `sag` m below the middle of the
    straight line between its ends.
  - Methods: `p.then(other)` joins paths (start matches previous end within 1 mm), `p.at(t)`
    returns `Point` at fraction `t` in `[0, 1]`, `p.direction(t)` returns the unit tangent as a `Point`,
    `p.length` gives arc length in metres.
- **2D outlines:** `mw.circle(radius)` and `mw.rect(width, height, *, round=0.0)` for `sweep`/`extrude`.
  Swept round a `ring`, `width` runs along its axis and `height` outward (a tyre: `rect(0.07, 0.02)`).
- `mw.tube(path, radius, *, end_radius=None, sides=None, caps=True, color, name=None) -> Part`
  Circular cross-section swept along `path` (tapers linearly to `end_radius` if given; `caps=False`
  leaves ends open). Sampling follows `asset.detail`. `path.at(t)` matches the tube's curve and
  parameter; call `tube.surface_at(t, angle=0.0) -> Point` for a point (with `.normal`) on the outer
  surface at arc fraction `t` and azimuth `angle` degrees.
- `mw.sweep(outline, path, *, twist=0.0, caps=True, color, material=None, name=None) -> Part`
  Sweeps a 2D `outline` along `Path` `path`, twisting `twist` degrees in all. Uses parallel
  transport so vertical paths never flip. For a taper, use `mw.tube(..., end_radius=)` or `mw.loft`.
- **Deformations & stamps** (on `Part` or `Group`, immutable):
  - `shape.bend(degrees, *, along="front", toward="up", at=None)` — bends `along` span by `degrees`
    `toward` a perpendicular axis (subdivides cleanly so straight faces curve without crinkling).
  - `shape.twist(degrees, *, along="up")` — linearly twists by `degrees` along `along`.
  - `shape.along(path, *, count=None, spacing=None, align=True, start=0.0, end=1.0, name=None) -> Group`
    Places copies along `path` (provide `count` or `spacing`; `align=True` turns each copy's front
    along the path tangent).

## Building curved objects

**Curved objects:**
1. **Draw the path first, then sweep or tube it.** Compose clean centre-lines with `path`, `arc`,
   `ring`, `helix`, `hang`, and `.then(...)`; anchor brackets or finials with `path.at(t)`.
2. **Let the engine choose detail.** Omit `sides=` and tune `detail` on the asset (`shapes`); use
   explicit `sides=` only when a specific polygon count is deliberate (e.g. a hex bolt).
3. **Smooth only what is round.** Keep timber, stone, and boxes crisp flat-shaded; apply
   `.smooth(crease=40)` to curved vessels, metalwork, tubes, lofts, and rounded trim.
4. **Watch the curve checks:** `faceted_curve` flags smoothed curved parts that turn over 30° per segment and
   whose radius is over 5% of the asset's height (raise `detail` or `sides`), and `sweep_pinch` reports the 3D `point_m` where a sweep folds on a tight
   turn (broaden the bend or narrow the cross-section). A tight bend whose fold stays inside the
   tube is clean and not reported.
