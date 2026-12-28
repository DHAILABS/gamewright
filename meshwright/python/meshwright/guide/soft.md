<!--
meshwright guide source: chapter "soft", served by guide(topic="soft").
title: Soft goods: cloth, stuffed shapes, coils and ropes
guard: 658
names: cloth stuffed rope .pin .pin_to .drape_over .settle .tear .fray .cut_edge

Maintainers: new text on cloth, stuffed shapes, coils, ropes and settling belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Soft Goods: Cloth, Stuffed Shapes, Coils, and Ropes

**Use this when** an asset holds cloth (curtains, tablecloths, banners, awnings, capes, hammocks),
stuffed shapes (pillows, cushions, sacks, bundles) or cords that lie, hang or drape (ropes, hoses,
cables). Each section below has its own use-this-when line.

## Cloth (`mw.cloth`)

**Use this when** an asset includes hanging curtains, drapes, tablecloths, hammocks, awnings, or capes that hang from pins or drape over solid geometry.

```python
cloth_mat = mw.material("linen", tint=pal.ivory, wear=0.08, grime=0.08, seed=seed)
drape = (
    mw.cloth(width=1.12, height=1.12, thickness=0.005, density=0.056, material=cloth_mat, seed=seed, name="cloth_drape")
    .turn(90, about="left")
    .place("bottom", at=tabletop.at("top").move(up=0.005))
    .drape_over(tabletop, pedestal)
    .settle(gravity=1.0, stiffness="linen")
)
```

- **Pinning and draping:** call `.pin("top" | "bottom" | "left" | "right" | "top_left" | ... | (u, v), at=...)` to lock edges, corners, or UV points, `.pin_to(bar, along="top", every=0.14)` to attach along a rod or spreader bar, and `.drape_over(part_or_group, ...)` so the cloth wraps around solid parts without penetrating them (covered `drape_over` parts are exempt from `hidden_parts`).
- **Settling and fabrics:** `.settle(gravity=1.0, stiffness="linen", wind=None, steps="auto", floor=0.0)` runs deterministic PBD relaxation; `steps=N` is at most, stopping at rest. Cloth hanging past `drape_over` rail ends stretches round them: end the cloth at the rails. Named stiffness presets match the fabric bases (`silk`, `linen`, `cloth`, `wool`, `canvas`, `burlap`, `leather`)—or pass a number `0..1`. Every cloth builds a closed watertight shell (`thickness`, default `4 mm`) with metre-scale flat-pattern UVs and realistic/painted weave + fine wrinkle detail.
- **Ageing and shaped hems:** `.tear(at=(u, v), size=0.12, seed=0)` opens a jagged hole, `.fray(edge="bottom", depth=0.04, seed=0)` roughens an edge, and `.cut_edge("bottom", shape="tails" | "point" | "scallop" | "battlement")` (`"tails"`, the default, is a swallowtail) shapes the hem. All three stay watertight and work before or after `.settle()`.

## Stuffed Shapes (`mw.stuffed`)

**Use this when** modelling pillows, cushions, bolsters, or tied cloth bundles that inflate and slump onto a surface or stack in a pile.

```python
pillow = mw.stuffed(
    mw.rect(0.42, 0.30),
    fill=0.90, thickness=0.12, slump=0.45,
    settle_on=hammock, material=pillow_mat, seed=seed, name="pillow",
)
```

Pass either a 3D `Part` (with optional `tie="top"` or another side, `open=True`, `seam="side"`) or a 2D outline (`mw.rect`, `mw.circle`, with `thickness`); the form needs no colour of its own. `fill` (`0..1.2`) scales inflated volume, `slump` (`0..1`) controls gravity sag, and `settle_on` accepts `"ground"`, a `Part`, a `Group`, or a list of parts (including earlier stuffed shapes so piles nestle without passing through).

## Coils and Settling Ropes (`mw.path.coil`, `mw.rope`, `mw.tube`)

**Use this when** building coiled hoses, cables, mooring hawsers, bridle cords, or wires that lie flat on a surface, hang in loops on a hook, or drape under gravity.

```python
coil_path = mw.path.coil(turns=4.5, radius=0.22, rise=0.0, lying_on=pad, center=(0.28, 0.06), seed=seed)
hung_loops = mw.path.coil(turns=3.25, radius=0.18, hung_on=hook_saddle, about="front", seed=seed)
bridle = mw.rope([p0, p1, p2], radius=0.0085, twist=3, settle=True, slack=0.02, over=[rail, pad], material=cord_mat, name="cord")
```

- `mw.path.coil(..., rise=0.0)` lays touching spiral turns flush on `"ground"` or a `Part`; positive `rise` stacks turns; `hung_on=hook` winds vertical loops over a hook that sag into overlapping teardrops when the rope made from it has `settle=True`.
- `mw.rope(..., settle=True, slack=0.08)` (and `mw.tube(..., settle=True)`) relaxes a 1D chain over `over=` supports; query exact settled tips with `.at("start")` / `.at("end")`. `twist=3` (default `0`, a plain cord) bakes helical laid strands into realistic normals and painted strokes at standard quality and models watertight helical strands at `--quality final`.

## Pattern View, Checks, and Soft-Goods Recipe

- **`pattern` view:** sheets with cloth automatically add a `pattern` column (`pattern` flat-cut outline + `pattern: strain` stretch heatmap). Inspect it alone via `--render pattern`.
- **Checks:** `cloth_through` (cloth or stuffed shape penetrates a part or folds through itself), `cloth_floating` (unpinned cloth not resting on anything), `cloth_stretched` (stretch exceeds 10%—add slack or widen cloth between pins), `rope_floating` (suspended rope without support), and `settle_incomplete` (names a change that helps; usually leave `steps` out or support it).
- **Soft-goods recipe:** never hand-shape cloth—place it clear of supports, pin it (`pin`/`pin_to`) or pass `drape_over`, let `.settle()` run to rest, check `pattern: strain` is green, then add tears, fray, or cut edges. See `examples/tablecloth.py`, `examples/hammock.py`, and `examples/garden_hose.py`.
