# Cooking model and effect textures

[Download the interactive comparison](media/compass-review.zip) (627 KB). Extract the HTML file and open it locally. Drag the divider across the compass or use the slider’s arrow keys. Difference view brightens changed pixels sixfold.

![A brass and enamel compass on stone rendered from four DDS textures](media/compass-dds.png)

The [texture tool](../tools/world-viewer/src/bin/texture.rs) builds mipmaps and encodes GPU blocks without opening a window. It takes PNG, JPEG, BMP and TGA inputs. The [DDS reader](../tools/world-viewer/src/paint/dds.rs) can upload an entire chain without decompressing it on a compatible device. These tools are in the current source checkout, after the original [Alpha 3 preview](SHATTERED.md).

## Convert a texture

From the repository root, choose new output paths. The tool refuses to overwrite a source, output or preview.

```sh
cargo run --locked --manifest-path tools/world-viewer/Cargo.toml --bin texture -- \
  docs/media/room-lighting.jpg hall.dds --preview hall-mip.png --mip 2
```

The JSON result reports the dimensions, mip count, compression mode, colour space, byte counts and alignment. The optional preview decodes a level from the finished file. Level zero has the original dimensions. The last level is 1 × 1. Use `--release` before `--manifest-path` for bulk conversion.

| Input | Option | Stored data | Filtering |
|---|---|---|---|
| Albedo, painted overlays, emission | `--usage colour` (default) | sRGB BC1 for opaque images, BC3 for alpha | Average linear radiance weighted by opacity. Keep straight alpha. |
| Packed occlusion, roughness and metalness | `--usage orm` | Linear BC1 or BC3 | Average squared roughness in green, then take its square root. |
| Other numeric data | `--usage linear` | Linear BC1 or BC3 | Average each channel independently. |
| Tangent normals | `--usage normal` | Linear BC5 | Normalize each mip, store X and Y and reconstruct positive Z after sampling. |

Supply opaque, positive-Z normal maps with green pointing up. Flip the green channel in the source if your art pipeline uses the opposite convention. The cooker rejects normals that would lose alpha or a negative Z component. BC1 and BC3 use a shared colour palette within each 4 × 4 block. Inspect fine detail and unrelated packed channels before switching an asset. Keep lossless sources for masks that require exact values.

## Prepare imported models

Call [`cook_materials`](../tools/world-viewer/src/paint/dds/model.rs) on a loading thread before creating GPU batches. The same function accepts the material and texture tables of a skinned model.

```rust
use world_viewer::{landscape::Batch, paint::dds::cook_materials};

let mut model = gw_assets::rigid::import_painted(glb).map_err(anyhow::Error::msg)?;
let stats = cook_materials(&mut model.materials, &mut model.textures, Some(cache_dir))?;
// On the render thread
let batch = Batch::painted(renderer, &model)?;
```

The call rebuilds the image table using only referenced slots and updates indices together. A failed conversion leaves the original tables intact. Keep a copy if your game retains external texture indices. One image shared by a colour and a numeric slot gets separate encodings. Roughness and occlusion can share a packed map. The renderer reuses matching uploads across rigid and animated batches while any batch keeps them alive.

The optional local cache keys products by encoded source, role and cooker version. On a hit, preparation skips image decoding and block encoding. A damaged checksum triggers a rebuild. A failed cache write still returns the cooked texture. Use `None` to skip disk access. Cache checksums detect accidental damage. Use only a trusted local cache.

For an individual material, parse trusted bytes with `Dds::parse(bytes)?`, then use `file.upload(renderer, [Wrap::Repeat; 2])?` in a `Look`. Query `Paint::is_compressed()` and `Paint::bytes()` on the resulting handle. `Paint::decode` and `paint::decode_all` return the largest image as RGBA. Use `paint::load` or the batch helpers to retain the original mip chain.

## Reproduce the comparison

```sh
python3 -B tools/texture_review.py compass.html
```

The [review tool](../tools/texture_review.py) builds the example and both commands, generates the four [compass maps](../tools/world-viewer/examples/decal_maps.rs), converts them and renders the same VFX recipe with each set. It also checks that `vfx --check` accepts the four DDS inputs and rejects a normal map in the face slot or a colour map in the normal slot. The default width is 1600 pixels. Use `--width 560` to reproduce the small download or `--bin-dir` to reuse an existing build. The finished file works offline.

| 1024 × 1024 compass texture | Format | Blocks, 11 levels |
|---|---|---:|
| Translucent face | BC3 | 1,398,128 bytes |
| Normal | BC5 | 1,398,128 bytes |
| Occlusion, roughness and metalness | BC1 | 699,064 bytes |
| Emission | BC1 | 699,064 bytes |
| **Total** | | **4,194,384 bytes** |

The corresponding RGBA8 chains total 22,369,616 bytes. The compressed payload is **81.25% smaller** for these four model maps on a BC-capable device. This comparison excludes headers and driver overhead. Source PNGs can occupy less disk space than DDS files. [Projected decals](VFX.md#texture-maps) decode the largest level, then rebuild shared arrays with premultiplied colour. They retain the same array allocation with either input.

In the 1600 × 900 Linux renders, the 640 × 520 region at (480, 240) around the compass measured **44.15 dB RGB PSNR** between the PNG and DDS versions. This excludes alpha and much of the unchanged stone background. Check the magnified difference view for local changes along the brass rim.

## Format and limits

The cooker writes one two-dimensional texture per file using a [DDS header](https://learn.microsoft.com/en-us/windows/win32/direct3ddds/dds-header) and the [DX10 extension](https://learn.microsoft.com/en-us/windows/win32/direct3ddds/dds-header-dxt10). It uses the [UNORM and sRGB format identifiers](https://learn.microsoft.com/en-us/windows/win32/api/dxgiformat/ne-dxgiformat-dxgi_format) for BC1, BC3 and linear BC5. Legacy DXT1 and DXT5 imports assume sRGB colour. Arrays, cubemaps, volumes, partial pyramids and trailing bytes are rejected. The maximum side is 8192 pixels. The device must support the base dimensions.

For tools that cannot read these DX10 files, use the cooker’s `--preview` option to export PNG. In the Linux check, FFmpeg decoded all four compass files. Pillow 12.1.1 rejected the sRGB BC1 example with an unsupported DXGI format 72 error.

Native block upload requires both base dimensions to be divisible by four. Smaller levels use padded blocks. Other base sizes and devices without BC support expand the supplied mip levels to RGBA8, keeping the logical dimensions intact. The existing raw `Paint::compressed` interface requires aligned dimensions. The cooker uses lossy encoding and does not optimise cutout coverage for a specific alpha threshold.

## Verification

```sh
python3 -B tools/check-engine.py --gl --only painted --only opengl
cargo test --locked -p gw-assets
```

[CPU tests](../tools/world-viewer/src/paint/dds/tests.rs) cover colour, alpha, packed data, edge weights, normal directions, deterministic output, invalid files, cache recovery and atomic remapping. [CLI tests](../tools/world-viewer/tests/texture_cli.rs) exercise all four source formats. [Rendered tests](../tools/world-viewer/tests/paint.rs) check actual sampled pixels, transparent cutouts, normal lighting, unaligned fallback, resident sizes and the same material on a rigid and a skinned GLB.

On 15 December the Linux Radeon run passed all 58 asset tests, seven CPU paint tests, two CLI tests and three DDS render tests on each of Vulkan and OpenGL. Repeating the renderer, lighting, painted models, UI scenes and ability effects checks with `--identical` matched all 48 captures on the same machine.

The hosted desktop checks passed the paint, CLI and DDS rendering tests on macOS Metal and Windows Direct3D 12. These runners use virtualised graphics on macOS and software rendering on Windows. Physical desktop validation is tracked [separately](DESKTOP.md).
