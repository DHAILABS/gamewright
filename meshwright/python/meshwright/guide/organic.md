<!--
meshwright guide source: chapter "organic", served by guide(topic="organic").
title: Smooth organic forms: blended shapes, subdivision surfaces and quad remeshing
guard: 482
names: BlobShape sphere ellipsoid capsule rounded_box torus cone blob cage .subdivide_smooth
  .remesh .quad_ratio .quad_count .face_count

Maintainers: new text on blended SDF shapes (mw.blob and its primitives), subdivision cages and remeshing belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Smooth Organic Form — Blended Shapes, Subdivision Surfaces, and Quad Remeshing

**Use this when** building creatures, limbs, fruit, bread, mushrooms, or smooth organic forms where lathes and lofts would look faceted or leave hard seams between limbs and torso. See `examples/toad.py` (library entry `toad`) and `examples/bread_loaf.py` (library entry `bread_loaf`).

```python
body = mw.blob(
    mw.ellipsoid(0.06, 0.04, 0.07).move(up=0.05).on(torso_bone),
    mw.capsule((0.04, 0.03, -0.04), (0.07, 0.03, 0.01), radius=0.022).on(torso_bone),
    mw.sphere(0.03).move(up=0.04, front=0.06).on(throat_bone),
    blend=0.015, minus=[mw.capsule((-0.03, 0.05, 0.08), (0.03, 0.05, 0.08), radius=0.004)],
    detail=0.007, budget=1350, material=mat_skin, crease=65.0, name="toad_body",
)
cap = mw.cage(0.28, 0.10, 0.28, divisions=(2, 1, 2), taper=0.6, material=mat_cap).subdivide_smooth(
    levels=2, crease={"bottom": 1.0}
)
even_body = body.remesh(target=900, quads=True)
```

## Blended Shapes (`mw.blob`)

**Use this when** joining a creature's torso, head, legs, throat, eyes, or warts into one seamless closed mesh, or cutting crisp grooves and flat bases into an organic solid.

- **SDF primitives:** `mw.sphere(r)`, `mw.ellipsoid(rx, ry, rz)` (radii along left, up, front), `mw.capsule(start, end, radius=, end_radius=)` or `mw.capsule(path, radius=, end_radius=)`, `mw.rounded_box(w, h, d, radius=0.0)`, `mw.torus(major_r, minor_r, about="up")`, and `mw.cone(r, h, top_radius=0.0, round=0.0)`. Every `BlobShape` supports `.move()`, `.place()`, `.turn()`, `.scale()`, `.mirrored()`, `.blend(r)`, `.on(bone)`, and `.displace(amount, scale=, kind=)`.
- **Blending, CSG, and detail:** `blend=` sets smooth union radius (`0` keeps sharp edges); per-shape `.blend(r)` overrides it. Pass `minus=[...]` and `intersect=[...]` (with `minus_blend=`, `intersect_blend=`) and `noise=` / `noise_kind="smooth"|"ridged"|"cellular"|"layered"`. Dual Contouring extracts a watertight mesh at `detail=` (metres), reduces to `budget=` with `bake_from(high)` attached, and unwraps automatically.
- **Skinning:** tag shapes `.on(bone)` inside `mw.blob(...)` for automatic smooth per-shape bone weights, or bind a blob, cage or remeshed part to a rig with `rig.bind(part)` (`part.skin(*bones)` takes lofts only).

**A tree:** a tapered `mw.tube` trunk on a `mw.path` and a crown of blended spheres (builds clean;
branches are more tubes, `curves`; leaf cards are `creatures`' `feather_row` or a `scatter` of small parts):

```python
trunk = mw.tube(mw.path((0, 0, 0), (0.05, 1.2, 0), (0, 2.2, 0)), 0.16, end_radius=0.07, color="#5a4030", name="trunk")
lumps = [mw.sphere(0.8).move(up=2.7)] + [mw.sphere(0.55).move(up=2.5, left=0.55 * math.sin(a), front=0.55 * math.cos(a))
                                         for a in (0, 1.26, 2.51, 3.77, 5.03)]
crown = mw.blob(*lumps, blend=0.25, budget=2500, color="#4f7a3a", name="crown").displace(0.08, scale=0.4)
```

## Subdivision Surfaces (`mw.cage`, `subdivide_smooth`)

**Use this when** shaping smooth domed caps, helmets, hulls, or organic shells from a coarse box or polygon cage while keeping chosen rim edges sharp.

- `mw.cage(w, h, d, divisions=(nx, ny, nz), taper=)` builds a quad box cage; `mw.cage(vertices, faces)` builds any custom quad/polygon cage.
- `part.subdivide_smooth(levels=2, crease={"bottom": 1.0})` runs Catmull-Clark subdivision on any `Part` or `Group` (cages, boxes, lofts, remeshed meshes). `crease` accepts `"bottom"`, `"top"`, `"left"`, `"right"`, `"front"`, `"back"`, `"top_front"`, `"angle"`, `"all"`, `(u, v)` indices, or `(point_a, point_b)` pairs with weights `0..1` (`1.0` stays razor sharp).

## Quad Remeshing (`remesh`)

**Use this when** a sculpted, reduced, or blended part needs even, mostly-quad topology (`part.quad_ratio`, `part.quad_count`, `part.face_count`) before bone bending or further `subdivide_smooth()`.

- `part.remesh(target=1200, quads=True, feature_deg=38.0)` rebuilds the surface with uniform edge lengths, preserves sharp feature creases, pairs faces into mostly quads, and preserves bone skinning. Pass `quads=False` for an even isotropic triangle mesh.
