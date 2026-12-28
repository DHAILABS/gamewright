# MaterialX in Gamewright

Gamewright reads a real-time subset of [MaterialX 1.39](https://materialx.org/Specification.html), compiles typed nodes to WGSL in Rust and validates the result with Naga. An agent can submit a compact JSON graph, inspect types and costs, or make a small JSON edit to an existing `.mtlx` file. The runtime needs no Python, MaterialX installation or visual editor.

[Watch the 18-second reel](media/material-studies.mp4) · [Browse the editable graphs](../examples/materialx/) · [Inspect the node signatures](../tools/world-viewer/src/materialx/ports.json)

![Sixteen materials on vessels, rings, spheres, blocks and knots](media/material-studies.jpg)

[Shared material packages](SURFACES.md) add named instances, masks, inheritance, refractive surfaces, diagnostics and asynchronous native reload. [Start with the 19-slot package](../examples/materialx/surfaces.json).

## One authoring loop

From the repository root, build the desktop viewer's shader tool. Validation, editing, inspection and export work without a graphics device. Preview uses the same offscreen wgpu device as the renderer. A software adapter works.

```sh
cargo build --locked --manifest-path tools/world-viewer/Cargo.toml --bin shader
shader=tools/world-viewer/target/debug/shader
examples=examples/materialx

"$shader" nodes > ports.json
"$shader" validate "$examples/jade.json"
"$shader" export "$examples/jade.json" > jade.mtlx
"$shader" inspect jade.mtlx
"$shader" preview jade.mtlx --output seam --shape sphere -s mask.png
"$shader" preview jade.mtlx --shape vase --width 1200 --height 1200 -s vase.png
"$shader" compile jade.mtlx > material.wgsl
```

The WGSL output is a library with a `gw_material` function. A host supplies the input geometry, uniform values, optional image and lighting. Pass `--output NAME` to isolate a graph branch. The tool renders scalar values as grey and maps the first three vector components to RGB. Use `--shape flat` for a direct colour and emission view. Available forms are sphere, ring, vase, block, knot, fluted and flat.

Try a single patch. Keep the input file and the destination separate, since a shell opens redirected output before launching the command.

```sh
echo '{"nodes":{"jade":{"fg":[0.04,0.12,0.89]},"seam":{"high":0.10}}}' |
  "$shader" edit jade.mtlx - > lapis.mtlx
"$shader" preview lapis.mtlx --shape vase -s lapis.png
"$shader" preview "$examples/caldera.mtlx" --shape ring --time 0.5 --set gw_spell=5 -s ring.png
"$shader" preview "$examples/aurora.mtlx" --shape fluted --frames 72 --fps 24 --turns 1 -s frames
```

A JSON document has a `nodes` object keyed by stable names. Every node has `op`, `type` and named input ports. Values can be numbers, arrays, strings or links such as `"@stone"`. Use `{"type":"vector3","value":[1,0,0]}` to disambiguate a literal. The [jade example](../examples/materialx/jade.json) shows a complete graph. The `edit` command merges JSON objects recursively. Arrays replace existing values and null removes a field or node. An invalid change fails before export.

## Engine integration

Pass one or more programs to `Landscape::with_materials`. The last argument lists graphs by slot. Each painted draw can use one slot or the original materials. Here `renderer`, `vertices`, `indices` and `maps` are the usual landscape inputs.

```rust
use world_viewer::{landscape::Landscape, materialx::Graph, paint::Parameters};
use std::{fs, path::Path};

let dir = Path::new("examples/materialx");
let source = fs::read_to_string(dir.join("caldera.mtlx"))?;
let fire = Graph::parse(&source)?.compile(None)?;
let scene = Landscape::with_materials(
    renderer, vertices, indices, maps, false, false, &[&fire],
).map_err(anyhow::Error::msg)?;
let surface = fire.surface(renderer, dir, 0)?;
let mut live = fire.defaults();
fire.set(&mut live, "gw_spell", 2.8)?;
surface.set(renderer, Parameters { custom: live, ..Default::default() })?;
```

Attach the surface to a painted batch. `Program::surface` loads the optional image and sets the declared parameter defaults. For an existing surface use `surface.material_slot(renderer, Some(0))` and set the custom values. Use `None` to return to ordinary paint. Switching slots leaves the current image and parameters in place. A slot index outside the loaded library falls back to ordinary paint. The API rejects indices of 16 and above.

Up to four scalar constant nodes named with a `gw_` prefix become live inputs, sorted by name. The ordinary MaterialX values give external readers useful defaults. Bind gameplay signals explicitly, for example `gw_weather`, `gw_damage`, `gw_audio` or `gw_proximity`. The `time` node reads the scene clock. Parameter updates reuse the compiled pipeline. For a structural change build a replacement program and landscape first, then swap after success. Cinema also supports [native asynchronous replacement](SURFACES.md#bind-and-edit) on request.

## Reusable graph functions and variants

Use a separate `Library` for each set of function definitions. Name the public pins with an `arg_` prefix. Each pin is a constant in the definition and callers can override its default with a literal or a typed link. Register definitions in dependency order. The expanded graph is ordinary data and can be inspected, validated and exported.

```rust
use world_viewer::materialx::{Library, Quality};

let mut library = Library::default();
library.define("double_signal", r#"{"nodes":{
    "arg_x":{"op":"constant","type":"float","value":0.25},
    "out_value":{"op":"add","type":"float","in1":"@arg_x","in2":"@arg_x"}
}}"#)?;
let source = r#"{"nodes":{
    "clouds":{"op":"fractal3d","type":"float","octaves":6},
    "wind":{"op":"double_signal","type":"float","x":"@clouds"}
}}"#;
let program = library.compile(source, Quality::Economy)?;
assert_eq!(program.report.noise_evaluations, 3);
```

`Library::compile` caches up to 64 validated programs by canonical document and quality. Compilation removes unreachable nodes and shares identical expressions. The cache lives in memory and stores compiled material code. The render host still owns device pipelines. Economy limits fractal noise to three octaves. Select it with `--quality economy` on the shader CLI.

`Library::link` makes named WGSL functions for vertex, surface, particle, volume and post-processing stages. The host supplies entry points and bindings. Use `link` for procedural inputs. `link_maps` also links image reads in every stage and returns an ordered binding manifest. Binding 1 is the sampler and bindings 2 through 9 hold up to eight distinct file and color-space pairs across the linked module. The five-map limit still applies to each graph on that path. Cinema reserves 12 texture bindings that a single graph can use or several graphs can share. [Lowline](LOWLINE.md) shows a shared pass family, instance overrides, texture cutouts, skinned motion and temporal reconstruction. Vertex programs reject derivative-based bump and normal maps. Naga checks the combined module. [Solstice](SOLSTICE.md) includes the complete render host, nine programs and a reproducible GPU timing capture.

## Bake a material and keep two controls live

The following example samples an animated material at half a second. Baking evaluates a front-facing unit UV square and writes 8-bit PNGs. Base color with alpha and emission use sRGB. Normal and packed occlusion, roughness and metallic (ORM) preserve raw channel values. HDR emission clips at one. The result is a planar sample of the graph, so a model using object coordinates or a non-planar UV unwrap can look different.

```sh
shader=tools/world-viewer/target/debug/shader
out=captures/inlay
"$shader" bake examples/materialx/caldera.mtlx --dest "$out" --size 1024 --time 0.5 --set gw_spell=1.05
cp examples/solstice/inlay.json "$out/"
"$shader" inspect "$out/inlay.json"
"$shader" preview "$out/inlay.json" --angle 12 --set gw_energy=0.7 --set gw_depth=0.006 --save "$out/stone.png"
```

The [inlay graph](../examples/solstice/inlay.json) reads emission in two ways, as a color and as raw height, then applies a parallax offset to the four textures. These use five independent texture bindings. The height lookup takes up to 12 reads. `gw_energy` controls the glow. `gw_depth` changes apparent relief without changing the silhouette.

## What travels between renderers

- The [signature table](../tools/world-viewer/src/materialx/ports.json) contains 99 node families. It groups inputs by operation, result type and overload. Uniform inputs require literals. Three operations are engine extensions. `gw_view` reads the view vector, `gw_normalblend` reorients tangent-space detail normals and `gw_parallax` performs a height search. Other readers need definitions for these extensions.
- The XML reader supports named links, graph outputs, literal interface inputs and the common split outputs of `separate3`, `separate4` and default `gltf_colorimage`. It flattens scopes using a double underscore. Use simple ASCII identifiers. Editor layout, comments and arbitrary attributes are lost on export.
- Shading models include `gltf_pbr` with all 29 inputs, `standard_surface`, `open_pbr_surface`, `UsdPreviewSurface` and `disney_principled`. These are MaterialX nodes. The graph importer has a different scope from a glTF file loader.
- The full path approximates clearcoat, brushed highlights, thin film, sheen, transmission, absorption, dispersion and subsurface color with real-time lighting. Advanced models share a set of lobes. Some scattering distances, anisotropy, detailed layer interactions and thin-wall parameters have no independent effect. The preview studio can trace the back surface of an implicit shape. Landscape samples the environment for transmission. Compact lighting uses color, normal and glow.
- Use `Program::surface` to bind the declared maps and select alpha handling. In glTF graphs mode 0 is opaque, 1 masks by threshold and 2 blends. Masks affect depth and shadows. The Landscape and preview renderers use up to five distinct file and color-space pairs per material. Color outputs read sRGB and vector or scalar outputs read raw data. Image reads use UV0 or a graph-provided projection, with per-node addressing and nearest or linear filtering through one shared sampler. Image paths must stay in the material directory.
- Document limits are 1 MiB, 256 nodes and dependency depth 64. Programs allow 32 texture reads and 128 noise evaluations, including fractal octaves. Landscape accepts 16 programs and 768 reachable nodes in total. Static costs exclude the host shader, overdraw and screen coverage.

## Independent import check

The [compatibility ledger](materialx-compatibility.csv) covers the 50 unchanged [ASWF 1.39.6 examples](https://github.com/AcademySoftwareFoundation/MaterialX/tree/v1.39.6/resources/Materials/Examples). All 50 passed SDK validation. The package importer compiled all 66 material roots in those documents and retained 19 look assignments. This checks library loading, typed graph lowering and WGSL validation. It excludes texture decoding and visual equivalence. The earlier 42/50 result measured the single-graph command.

| Family | Documents compiled |
| --- | ---: |
| Disney Principled | 5 / 5 |
| glTF PBR | 6 / 6 |
| OpenPBR | 10 / 10 |
| Standard Surface | 22 / 22 |
| USD Preview Surface | 6 / 6 |
| Simple Hair | 1 / 1 |

Use `shader import` to inspect an entire document and select individual materials. The explicit root must contain the source documents and their image references. The importer follows local XML includes, reads named geometry assignments, isolates connected roots, and expands typed single-output definitions. It supports hex tiling, melanin and color absorption, Chiang roughness outputs and a real-time hair BSDF approximation. Arbitrary shader implementations, remote includes, selections using collections and unrestricted MaterialX graphs remain outside the profile.

```sh
# Use a local checkout of the v1.39.6 tag and the matching MaterialX Python package.
root=/path/to/MaterialX/resources
"$shader" import --root "$root" Materials/Examples/StandardSurface/standard_surface_chess_set.mtlx
"$shader" import --root "$root" Materials/Examples/StandardSurface/standard_surface_chess_set.mtlx --material M_Bishop_B
python3 tools/audit_materialx.py --root "$root" "$root/Materials/Examples" > audit.csv
python3 tools/check_materialx.py examples/solstice
```

## Reproduce the checks

```sh
cargo test --locked --manifest-path tools/world-viewer/Cargo.toml --lib materialx
cargo test --locked --manifest-path tools/world-viewer/Cargo.toml --test paint
python3 tools/material-studies/render.py captures/material-studies
```

The last command uses the debug shader executable and FFmpeg to generate 50 stills, a silent six-shot film, an interactive HTML gallery and the editable ZIP. Its `--only` options are `images`, `samples`, `movie` and `page`. Serve the output on localhost or HTTPS for live WebGPU on compatible browsers. Stills, source inspection, downloads and video work offline.

For an independent check, install `MaterialX==1.39.6` in an isolated Python environment. Run `python tools/check_materialx.py` against the base examples or supply the extracted ZIP directory as the first argument to check all 50. To refresh the checked-in signatures use `python tools/world-viewer/src/materialx/ports.py` with that same SDK. The signature data comes from the [ASWF MaterialX node libraries](https://github.com/AcademySoftwareFoundation/MaterialX/tree/v1.39.6/libraries) under [Apache 2.0](https://github.com/AcademySoftwareFoundation/MaterialX/blob/v1.39.6/LICENSE).
