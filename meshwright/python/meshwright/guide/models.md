<!--
meshwright guide source: chapter "models", served by guide(topic="models").
title: Existing models: import, kitbash and reference
guard: 400
names: ModelMissingError Reference mesh reference

Maintainers: new text on importing models, mw.mesh, lib.mesh and mw.reference belongs here. Never edit docs/GUIDE.md: run
`uv run python -m meshwright._guides` after editing. Raise `guard:` by exactly the words you add;
add new public names to `names:`. See core.md's header.
-->
# Existing Models — Import, Kitbash, and Reference

**Use this when** a model already exists (a scanned statue, a bought prop, another tool's glb) and you want it in an asset, or want to rebuild it procedurally and measure how close you came. See `examples/shrine.py` and `examples/saint_fit.py`.

On the command line: `meshwright model import statue.glb --name carved_figure --source "made by ... (licence)" --scale 0.01` <!-- local-only -->

The file (glb or OBJ) is copied into `./models` with `carved_figure.json` (source, SHA-256, triangles, size, open edges, problems) and `carved_figure_check.jpg`; builds look for `models/` beside the script, so run it from the scripts' folder or pass `--to`. Over MCP use `import_model(name, data=<base64>, source=...)` (`path=` with a local server). Nothing is ever downloaded.

**From a photo:** there is no photo-to-3D. A photo can stand beside the sheet to compare by eye (with the local tools; `checks`), or become a texture or decal (`pictures`); build the shape from primitives, measuring off the photo. `mw.reference` compares against a 3D model only. Pass `--scale` or `--size` when the file is not in metres (the json's `mesh_scale` problem says so).

```python
figure = mw.mesh("carved_figure", name="figure", size=0.44,
                 materials={"stone": limestone, "gilt": brass}).place("bottom", at=niche.at("bottom"))
roof = mw.library().mesh("shrine_roof", name="roof")   # a library entry as one mesh
mw.reference("carved_figure", scale=0.01)             # ghost only, never exported
```

- **`mw.mesh(model, ...)`** returns an ordinary part: place, turn, `.material(...)` and `.reduce(...)` all work. `size=` sets the longest side in metres, `scale=` multiplies; with neither, the json's scale applies. `origin="center"` (default: half of it is below ground until you `.place("bottom", at=...)` it) or `"model"` (the file's own origin); `node=` picks one node of the file. The file's materials are kept as named slots (textures become vertex colour); `material=` replaces all, `materials={"file_name": mat}` replaces some. `triangles=` reduces.
- **`lib.mesh(entry)`** bakes a library asset into one part, for when you will not edit its pieces.
- **`mw.reference(model, place="ground" | "center" | "model", at=...)`** draws the model as a cyan ghost on every sheet view and reports `report["reference"]`: silhouette `overlap` per view (1.0 is a perfect match), `overlap_min`, `worst_view` and `size_ratio`. Fix the worst view first. It returns an `mw.Reference` (`name`, `sha256`, `triangles`, `size`: the file's own, before `scale=`).
- **Checks:** `mesh_open` (holes), `mesh_scale` (file not in metres), `mesh_heavy` (more triangles than the budget allows), `mesh_nonmanifold`, `mesh_inside_out`, `mesh_degenerate`; a missing file is the error `model_missing` (in the script, `mw.ModelMissingError`, a `FileNotFoundError`). `report["models"]` lists every model used with its hash and source.
