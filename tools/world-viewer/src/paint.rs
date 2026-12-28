//! Textured materials for model batches. A painted batch keeps its position and
//! colour stream, gains a texture coordinate per vertex and draws in sections, one
//! `Surface` each. A surface is a base-colour image and, optionally, a normal map,
//! a roughness and metalness map, an occlusion map, a glow and an alpha cutoff or
//! see-through blending, all read with the same coordinates. A `Paint` is one
//! image on the GPU with its mipmaps.
use crate::renderer::Renderer;
use anyhow::{Context, Result, ensure};
pub use gw_assets::Wrap;
use std::{cell::OnceCell, collections::HashMap, ops::Range};
use std::sync::{Arc, Weak};
use wgpu as w;
mod blocks;
mod scaled;
pub(crate) use scaled::Store;
mod stepped;
pub(crate) use stepped::{free, Coming, Sent, StepUpload};
pub use blocks::Compression;
pub mod dds;
mod coverage;

const MIPS: &str = "
struct Corner { @builtin(position) clip:vec4f, @location(0) uv:vec2f }
@group(0) @binding(0) var source:texture_2d<f32>;
@group(0) @binding(1) var smooth_edge:sampler;
@vertex fn vs(@builtin(vertex_index) i:u32)->Corner {
    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return Corner(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.),uv);
}
// One bilinear tap at the centre of a half-size pixel averages the four above it.
// An sRGB view decodes and encodes, so colour is averaged in linear light.
@fragment fn fs(p:Corner)->@location(0) vec4f {
    return textureSampleLevel(source,smooth_edge,p.uv,0.);
}";

/// Created once per renderer and shared by every painted batch and landscape.
#[derive(Default)]
pub(crate) struct Shared {
    layout: OnceCell<w::BindGroupLayout>,
    /// Mipmap pipelines for plain numbers and for colour.
    mips: [OnceCell<w::RenderPipeline>; 2],
    white: OnceCell<Paint>,
    plain: OnceCell<Surface>,
    small_maps: Option<Arc<scaled::Store>>,
    pub(crate) tiles: DeviceTiles,
    scenery_side: std::cell::Cell<Option<u32>>,
    mask_fallbacks: std::cell::Cell<u64>,
    skin_side: std::cell::Cell<Option<u32>>,
    /// Rigid models keep their geometry, to be laid in common buffers (landscape/still.rs).
    pub(crate) loose: std::cell::Cell<bool>,
    nothing: OnceCell<w::Buffer>,
}
pub(crate) type DeviceTiles = Arc<std::sync::Mutex<Tiles>>;
impl Shared {
    pub(crate) fn on(tiles: DeviceTiles) -> Self {
        Self { tiles, ..Default::default() }
    }
    /// Stands for a buffer that is still to come.
    pub(crate) fn nothing(&self, d: &w::Device) -> &w::Buffer {
        self.nothing.get_or_init(|| d.create_buffer(&w::BufferDescriptor {
            label: Some("nothing yet"),
            size: 16,
            usage: w::BufferUsages::VERTEX | w::BufferUsages::INDEX,
            mapped_at_creation: false,
        }))
    }
    /// Bind group 1 of the painted pipelines: base colour, sampler, the surface's
    /// numbers, then the normal, roughness, occlusion and glow maps.
    pub(crate) fn layout(&self, d: &w::Device) -> &w::BindGroupLayout {
        self.layout.get_or_init(|| {
            let map = |binding| w::BindGroupLayoutEntry {
                binding,
                visibility: w::ShaderStages::FRAGMENT,
                ty: w::BindingType::Texture {
                    sample_type: w::TextureSampleType::Float { filterable: true },
                    view_dimension: w::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
                label: Some("surface"),
                entries: &[
                    map(0),
                    w::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: w::ShaderStages::FRAGMENT,
                        ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                        count: None,
                    },
                    w::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: w::ShaderStages::FRAGMENT,
                        ty: w::BindingType::Buffer {
                            ty: w::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    map(3),
                    map(4),
                    map(5),
                    map(6),
                    map(7),
                    w::BindGroupLayoutEntry {
                        binding: 8,
                        visibility: w::ShaderStages::FRAGMENT,
                        ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                        count: None,
                    },
                    w::BindGroupLayoutEntry {
                        binding: 9,
                        visibility: w::ShaderStages::FRAGMENT,
                        ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                        count: None,
                    },
                    map(10),
                ],
            })
        })
    }
}

/// One image on the GPU with its mipmaps. Cheap to clone and share.
#[derive(Clone)]
pub struct Paint {
    compressed_bytes: Option<u64>,
    normal_xy: bool,
    pub(crate) view: w::TextureView,
    wrap: [Wrap; 2],
    size: [u32; 2],
}
impl Paint {
    /// Decode PNG, JPEG, BMP or the top mip of a supported DDS on a loading thread.
    pub fn decode(bytes: &[u8]) -> Result<image::RgbaImage> {
        if bytes.starts_with(b"DDS ") {
            return dds::Dds::parse(bytes)?.decode(0);
        }
        Ok(image::load_from_memory(bytes)
            .context("material image")?
            .into_rgba8())
    }
    /// Upload sRGB colour and build its mipmaps. `wrap` is along u, then v. An
    /// image larger than the device allows is scaled down to fit.
    pub fn new(r: &Renderer, image: &image::RgbaImage, wrap: [Wrap; 2]) -> Self {
        Self::upload(r, image, wrap, true)
    }
    /// As `new` for an image that holds numbers, not colour: a normal, roughness
    /// or occlusion map.
    pub fn linear(r: &Renderer, image: &image::RgbaImage, wrap: [Wrap; 2]) -> Self {
        Self::upload(r, image, wrap, false)
    }
    fn upload(r: &Renderer, image: &image::RgbaImage, wrap: [Wrap; 2], colour: bool) -> Self {
        Self::named_upload(r, image, wrap, colour, "direct")
    }
    fn named_upload(r: &Renderer, image: &image::RgbaImage, wrap: [Wrap; 2], colour: bool, source: &str) -> Self {
        let d = r.device();
        let limit = d.limits().max_texture_dimension_2d;
        let fitted;
        let image = if image.width() == 0 || image.height() == 0 {
            fitted = image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]));
            &fitted
        } else if image.width() > limit || image.height() > limit {
            let scale = f64::from(limit) / f64::from(image.width().max(image.height()));
            let side = |v: u32| ((f64::from(v) * scale) as u32).clamp(1, limit);
            fitted = image::imageops::resize(
                image,
                side(image.width()),
                side(image.height()),
                image::imageops::FilterType::Triangle,
            );
            &fitted
        } else {
            image
        };
        let (width, height) = image.dimensions();
        let texture = Self::blank(r.device(), [width, height], colour, source);
        r.upload(image.len(), || r.queue().write_texture(
            texture.as_image_copy(),
            image,
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: None,
            },
            texture.size(),
        ));
        if texture.mip_level_count() > 1 {
            let d = r.device();
            let pipeline = r.paint.mips[usize::from(colour)].get_or_init(|| Self::mip_program(d, colour));
            r.submit(Self::smaller_levels(d, pipeline, &texture, wrap));
        }
        Self::of(&texture, wrap)
    }
    fn blank(d: &w::Device, [width, height]: [u32; 2], colour: bool, source: &str) -> w::Texture {
        let format = Self::format(colour);
        let levels = 32 - width.max(height).leading_zeros();
        d.create_texture(&w::TextureDescriptor {
            label: Some(&format!("paint {source} {width}x{height} {format:?} {levels} mips")),
            size: w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::TEXTURE_BINDING
                | w::TextureUsages::COPY_DST
                | w::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    }
    fn mip_program(d: &w::Device, colour: bool) -> w::RenderPipeline {
        let shader = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("paint mipmaps"),
            source: w::ShaderSource::Wgsl(MIPS.into()),
        });
        d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("paint mipmaps"),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(Self::format(colour).into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        })
    }
    fn format(colour: bool) -> w::TextureFormat {
        if colour { w::TextureFormat::Rgba8UnormSrgb } else { w::TextureFormat::Rgba8Unorm }
    }
    /// The work that fills the smaller levels, to submit once the first one is
    /// written. A driver may prepare programs of its own while this is recorded.
    fn smaller_levels(d: &w::Device, pipeline: &w::RenderPipeline, texture: &w::Texture, wrap: [Wrap; 2]) -> w::CommandBuffer {
        let levels = texture.mip_level_count();
        let level = |mip| {
            texture.create_view(&w::TextureViewDescriptor {
                base_mip_level: mip,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let mode = |w_mode| match w_mode {
            Wrap::Repeat => w::AddressMode::Repeat,
            Wrap::Mirror => w::AddressMode::MirrorRepeat,
            Wrap::Clamp => w::AddressMode::ClampToEdge,
        };
        let smooth = d.create_sampler(&w::SamplerDescriptor {
            address_mode_u: mode(wrap[0]),
            address_mode_v: mode(wrap[1]),
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let mut encoder = d.create_command_encoder(&Default::default());
        for mip in 1..levels {
            let group = d.create_bind_group(&w::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    w::BindGroupEntry {
                        binding: 0,
                        resource: w::BindingResource::TextureView(&level(mip - 1)),
                    },
                    w::BindGroupEntry {
                        binding: 1,
                        resource: w::BindingResource::Sampler(&smooth),
                    },
                ],
            });
            let target = level(mip);
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("paint mipmap"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &target,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::BLACK),
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.finish()
    }
    fn of(texture: &w::Texture, wrap: [Wrap; 2]) -> Self {
        Self {
            view: texture.create_view(&Default::default()),
            wrap,
            size: [texture.width(), texture.height()],
            compressed_bytes: None,
            normal_xy: false,
        }
    }
    /// One white pixel stands in for every map a surface lacks.
    fn white(r: &Renderer) -> Self {
        r.paint
            .white
            .get_or_init(|| {
                let pixel = image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]));
                Self::new(r, &pixel, [Wrap::Clamp; 2])
            })
            .clone()
    }
    /// A surface with this image as its base colour and nothing else.
    pub fn surface(&self, r: &Renderer) -> Surface {
        Surface::new(
            r,
            &Look {
                base: Some(self),
                ..Default::default()
            },
        )
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    /// GPU bytes of the image with its mipmaps.
    pub fn bytes(&self) -> u64 {
        if let Some(bytes) = self.compressed_bytes {return bytes;}
        let [mut width, mut height] = self.size.map(u64::from);
        let mut total = 0;
        loop {
            total += width * height * 4;
            if width == 1 && height == 1 {
                return total;
            }
            (width, height) = ((width / 2).max(1), (height / 2).max(1));
        }
    }
}

/// How a surface's images lie on its faces.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lay {
    /// Repeats per metre laid by world position from three sides, blended by
    /// the normal; 0 lays them by the texture coordinates.
    pub world: f32,
    /// How the repeat is broken (0 not, 1 shifted, 2 courses slide), the most
    /// turn in radians or the courses per picture, the slide step in pictures, large patches per
    /// metre (0 none), their tint, their damp, where a joint between courses
    /// runs (a fraction of the picture from its top), and the zone rock flag.
    pub vary: [f32; 8],
    /// The image, by index in the model's textures, of a coat laid over the
    /// surface by world position, if one has a picture.
    pub layer: Option<u32>,
    /// Up to two coats: which has the picture (0 none, else 1 or 2), its
    /// repeats per metre and two unused; then for each coat its foot and top
    /// in metres, up and noise, and its tint and damp. When `wash[2] > 0.5`
    /// the surface is water instead: `wash[3]` holds world repeats per metre,
    /// `wash[4..8]` hold `[flow.x, flow.y, clarity, ripples]`, `wash[8..12]`
    /// hold `[colour.r, colour.g, colour.b, foam]` and `wash[12..14]` hold
    /// `[reflect, roughness]`. With `wash[0]` at 1 such water has a flow of its
    /// own at every vertex, in the first texture coordinates, and `wash[4..6]`
    /// is the point it is laid out from. Vertices carry height/depth (coats) or
    /// water depth/shore distance (water) in the second texture coordinates.
    pub wash: [f32; 20],
    /// The height picture, by index in the model's textures, for parallax
    /// occlusion mapping.
    pub height: Option<u32>,
    /// Parallax and relief parameters: `[parallax_depth, relief_world,
    /// relief_strength, base_rough]`. `parallax_depth` is apparent depth in UV
    /// units (`depth / size`, 0 = off). `relief_world` is repeats per metre
    /// for world-laid normal/orm/height while keeping `paint_map` on UV0 (0 =
    /// off). `relief_strength` mixes the world-laid relief maps (0 to 1).
    /// `base_rough` is the model's base roughness when `relief_world > 0`.
    pub relief: [f32; 4],
}

/// What a surface is made of. Every map is optional and all share one set of
/// texture coordinates. The wrap mode is the base image's, or else the first map's.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    /// sRGB colour from `Paint::new`, multiplied with the vertex colour.
    pub base: Option<&'a Paint>,
    /// Tangent-space normals from `Paint::linear`, +Y up as glTF stores them.
    pub normal: Option<&'a Paint>,
    pub normal_scale: f32,
    /// Roughness in green and metalness in blue, from `Paint::linear`. With this
    /// map the surface gains a sun highlight. Without it the factors are unused.
    pub rough: Option<&'a Paint>,
    pub roughness: f32,
    pub metallic: f32,
    /// Occlusion in red, from `Paint::linear`.
    pub occlusion: Option<&'a Paint>,
    pub occlusion_strength: f32,
    /// Height picture for parallax occlusion mapping, from `Paint::linear`,
    /// light high.
    pub height: Option<&'a Paint>,
    /// Where the base image's alpha is below this, nothing is drawn and no shadow
    /// is cast.
    pub cutoff: Option<f32>,
    /// Show the colour as it is, without light or shadow on it.
    pub unlit: bool,
    /// sRGB light the surface gives off, from `Paint::new`, times `glow_color`.
    pub glow: Option<&'a Paint>,
    /// Linear light the surface gives off whatever falls on it. Above one it
    /// blooms when bloom is enabled. Visible surfaces can contribute to
    /// [screen-space bounce](crate::lens::Indirect). Use a local light for
    /// illumination that persists outside the camera view.
    pub glow_color: [f32; 3],
    /// Whose word the glow waits for.
    pub glow_by: gw_assets::GlowBy,
    /// How fast the pictures on UV0 run by themselves, in repeats a second.
    pub flow: [f32; 2],
    /// See-through: drawn after everything solid, the farthest first, mixed over
    /// what is behind by the base image's alpha times `alpha`. It casts a shadow
    /// where that is a half or more. `cutoff` is not used.
    pub blend: bool,
    pub alpha: f32,
}
impl Default for Look<'_> {
    fn default() -> Self {
        Self {
            base: None,
            normal: None,
            normal_scale: 1.,
            rough: None,
            roughness: 1.,
            metallic: 1.,
            occlusion: None,
            occlusion_strength: 1.,
            height: None,
            cutoff: None,
            unlit: false,
            glow: None,
            glow_color: [0.; 3],
            glow_by: Default::default(),
            flow: [0.; 2],
            blend: false,
            alpha: 1.,
        }
    }
}

/// Linear multipliers, an optional solid layer and four values for game WGSL.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Parameters {
    pub tint: [f32; 3],
    pub emission: f32,
    pub layer: [f32; 3],
    pub opacity: f32,
    pub custom: [f32; 4],
}
impl Default for Parameters {
    fn default() -> Self {
        Self {
            tint: [1.; 3],
            emission: 0.,
            layer: [0.; 3],
            opacity: 0.,
            custom: [0.; 4],
        }
    }
}
impl Parameters {
    fn floats(self) -> [f32; 12] {
        let [r, g, b] = self.tint;
        let [x, y, z] = self.layer;
        let [a, c, d, e] = self.custom;
        [r, g, b, self.emission, x, y, z, self.opacity, a, c, d, e]
    }
    pub fn blend(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t.clamp(0., 1.);
        Self {
            tint: std::array::from_fn(|i| mix(self.tint[i], other.tint[i])),
            layer: std::array::from_fn(|i| mix(self.layer[i], other.layer[i])),
            emission: mix(self.emission, other.emission),
            opacity: mix(self.opacity, other.opacity),
            custom: std::array::from_fn(|i| mix(self.custom[i], other.custom[i])),
        }
    }
}

/// A material ready to draw. Cheap to clone and share between batches.
#[derive(Clone)]
pub struct Surface {
    _tiles: Arc<[Arc<Paint>]>,
    _sources: Arc<[Arc<Staged>]>,
    parameters: w::Buffer,
    pub(crate) group: w::BindGroup,
    second: bool,
    pub(crate) cutout: bool,
    pub(crate) blend: bool,
    /// Which of the features below the parameters use. Shared by clones, like
    /// the parameters themselves.
    rare: Arc<std::sync::atomic::AtomicU8>,
    /// Surfaces of models with the same number look the same. 0 is not known.
    pub(crate) like: u64,
}
/// Features that need the full model shader. See `rare` in landscape.wgsl.
const RARE_WASH: u8 = 1; // water or coats
const RARE_OPTICS: u8 = 2; // brushed metal or glass
const RARE_GRAPH: u8 = 4;
/// A broken repeat, patches or relief. Not rare, but not in the programs for closed rooms.
const UNEVEN: u8 = 8;
/// Independent response of a lit material to sunlight and its environment.
/// Wrapped diffuse with backlighting approximates thin translucent objects.
/// Anisotropy follows UV0. Transmission refracts local probes or the sky.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Optics {
    pub subsurface: f32,
    pub anisotropy: f32,
    pub transmission: f32,
    pub ior: f32,
}
impl Default for Optics {
    fn default() -> Self {
        Self { subsurface: 0., anisotropy: 0., transmission: 0., ior: 1.5 }
    }
}
impl Surface {
    /// Whether the small model shader would leave something out.
    pub(crate) fn graph(&self) -> bool {
        self.rare.load(std::sync::atomic::Ordering::Relaxed) & RARE_GRAPH != 0
    }
    pub(crate) fn rare(&self) -> bool {
        self.rare.load(std::sync::atomic::Ordering::Relaxed) & !UNEVEN != 0
    }
    /// Whether the programs for closed rooms draw it as it is. See `closed_room` in landscape.wgsl.
    pub(crate) fn suits_closed_room(&self) -> bool {
        self.rare.load(std::sync::atomic::Ordering::Relaxed) == 0
    }
    fn mark(&self, feature: u8, on: bool) {
        use std::sync::atomic::Ordering::Relaxed;
        if on { self.rare.fetch_or(feature, Relaxed); } else { self.rare.fetch_and(!feature, Relaxed); }
    }

    /// Updates all shared clones. Use a blended Look for see-through glass.
    pub fn optics(&self, r: &Renderer, effect: Optics) -> Result<()> {
        ensure!((0.0..=1.0).contains(&effect.subsurface)
            && (-1.0..=1.0).contains(&effect.anisotropy)
            && (0.0..=1.0).contains(&effect.transmission)
            && (1.0..=3.0).contains(&effect.ior), "invalid material optics");
        let values = [effect.subsurface, effect.anisotropy, effect.transmission, effect.ior];
        r.queue().write_buffer(&self.parameters, 128, bytemuck::cast_slice(&values));
        self.mark(RARE_OPTICS, effect.anisotropy != 0. || effect.transmission != 0.);
        Ok(())
    }

    /// Updates every clone of this instance. Construct a fresh Surface from
    /// the same Look for independent animation with shared image storage.
    pub fn set(&self, r: &Renderer, params: Parameters) -> Result<()> {
        let data = params.floats();
        ensure!(
            data.iter().all(|x| x.is_finite())
                && data[..7].iter().all(|&x| x >= 0.)
                && (0.0..=1.0).contains(&params.opacity),
            "invalid material parameters"
        );
        r.queue()
            .write_buffer(&self.parameters, 64, bytemuck::cast_slice(&data));
        Ok(())
    }
    /// Lay the images as `lay` says: by world position or by the texture
    /// coordinates, with the repeat broken and large patches or without.
    /// Shared by clones.
    pub fn lay(&self, r: &Renderer, lay: &Lay) -> Result<()> {
        let mut v = lay.vary;
        let water = lay.wash[2] > 0.5;
        let wash_ok = lay.wash.iter().enumerate().all(|(i, &x)| {
            x.is_finite() && (x >= 0. || (water && matches!(i, 4 | 5)))
        });
        let relief_ok = lay.relief.iter().all(|x| x.is_finite() && *x >= 0.)
            && lay.relief[2] <= 1.
            && lay.relief[3] <= 1.;
        ensure!(
            lay.world.is_finite()
                && lay.world >= 0.
                && v.iter().all(|x| x.is_finite() && *x >= 0.)
                && wash_ok
                && relief_ok,
            "invalid surface layout"
        );
        // The PC's MaterialX layer flag owns scroll.w. Keep the world scale in
        // the last, reserved component of the layout (mottle.w).
        v[7] = lay.world;
        r.queue().write_buffer(&self.parameters, 144, bytemuck::cast_slice(&v));
        r.queue().write_buffer(&self.parameters, 176, bytemuck::cast_slice(&lay.wash));
        self.mark(RARE_WASH, lay.wash.iter().any(|&x| x != 0.));
        self.mark(UNEVEN, lay.vary[0] != 0. || lay.vary[3] != 0. || lay.relief[0] != 0. || lay.relief[1] != 0.);
        r.queue().write_buffer(&self.parameters, 256, bytemuck::cast_slice(&lay.relief));
        Ok(())
    }
    /// Select the zero-based program in Landscape::with_materials, or restore ordinary paint.
    /// Parameters and UV scrolling are independent of the slot.
    pub fn material_slot(&self, r: &Renderer, slot: Option<usize>) -> Result<()> {
        ensure!(slot.is_none_or(|s| s < crate::materialx::MAX_PROGRAMS), "invalid material slot");
        let index = slot.map_or(0., |i| (i + 1) as f32);
        r.queue().write_buffer(&self.parameters, 120, bytemuck::cast_slice(&[index, 0f32]));
        self.mark(RARE_GRAPH, slot.is_some());
        Ok(())
    }
    /// Multiply an imported material by a graph while retaining texture alpha, relief and emission.
    pub fn material_layer(&self, r: &Renderer, slot: usize) -> Result<()> {
        self.material_slot(r, Some(slot))?;
        r.queue().write_buffer(&self.parameters, 124, bytemuck::bytes_of(&1f32));
        Ok(())
    }
    /// Set UV0 displacement from UV units per second and absolute time.
    /// Shared by clones. UV1 stays anchored. Independent of `set`.
    pub fn scroll(&self, r: &Renderer, speed: [f32; 2], seconds: f32) -> Result<()> {
        let offset = speed.map(|v| v * seconds);
        ensure!(offset.iter().all(|x| x.is_finite()), "invalid UV scroll");
        r.queue()
            .write_buffer(&self.parameters, 112, bytemuck::cast_slice(&offset));
        Ok(())
    }
    /// Blend a second colour texture with the base using a unique UV set.
    pub fn layered(r: &Renderer, look: &Look, overlay: &Paint) -> Self {
        Self::mapped(r, look, Some(overlay), false, false, None, None)
    }
    pub fn new(r: &Renderer, look: &Look) -> Self {
        Self::mapped(r, look, None, false, false, None, None)
    }
    pub(crate) fn graph_maps(r: &Renderer, maps: &[Paint], blend: bool, mask: bool) -> Self {
        // The graph applies its own alpha threshold and returns a binary mask.
        let look = Look { blend, cutoff: mask.then_some(0.5), ..Default::default() };
        Self::mapped(r, &look, None, false, false, Some(maps), None)
    }
    /// `layer` is a coat's picture, sampled repeating by world position where
    /// the surface's `Lay` says; it takes the overlay's slot, so a surface has
    /// one or the other.
    #[allow(clippy::too_many_arguments)]
    fn mapped(
        r: &Renderer,
        look: &Look,
        overlay: Option<&Paint>,
        ao_uv1: bool,
        baked: bool,
        extra: Option<&[Paint]>,
        layer: Option<&Paint>,
    ) -> Self {
        use w::util::DeviceExt;
        let d = r.device();
        let white = Paint::white(r);
        let maps = extra.map(|p| std::array::from_fn(|i| p.get(i)))
            .unwrap_or([look.base, look.normal, look.rough, look.occlusion, look.glow]);
        let height = if extra.is_some() { None } else { look.height };
        let wrap = if maps[1..4]
            .iter()
            .chain(std::iter::once(&height))
            .flatten()
            .any(|p| p.wrap == [Wrap::Repeat; 2])
        {
            [Wrap::Repeat; 2]
        } else {
            maps.iter()
                .flatten()
                .copied()
                .chain(height)
                .next()
                .map_or([Wrap::Repeat; 2], |p| p.wrap)
        };
        let mode = |wrap| match wrap {
            Wrap::Repeat => w::AddressMode::Repeat,
            Wrap::Mirror => w::AddressMode::MirrorRepeat,
            Wrap::Clamp => w::AddressMode::ClampToEdge,
        };
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            label: Some("surface"),
            address_mode_u: mode(wrap[0]),
            address_mode_v: mode(wrap[1]),
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            mipmap_filter: w::FilterMode::Linear,
            // Keeps floors and walls seen at a slant from blurring.
            anisotropy_clamp: 4,
            ..Default::default()
        });
        let clamp = (overlay.is_some() || ao_uv1).then(|| d.create_sampler(&w::SamplerDescriptor {
            label: Some("unique unwrap"),
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            mipmap_filter: w::FilterMode::Linear,
            ..Default::default()
        }));
        let alpha = if look.alpha.is_finite() { look.alpha.clamp(0., 1.) } else { 1. };
        // A see-through surface is never cut where it is drawn. The number cuts its shadow.
        let cutoff = if look.blend {
            0.5 / alpha.max(1e-3)
        } else {
            look.cutoff
                .filter(|_| look.base.is_some() || extra.is_some())
                .map_or(0., |v| v.max(0.))
        };
        let flag = |on: bool| if on { 1. } else { 0. };
        let glow = look.glow_color.map(|v| if v.is_finite() { v.max(0.) } else { 0. });
        // The scene's clock starts again after this long, on a whole number of repeats.
        let turn = std::f32::consts::TAU * 10.;
        let flow = look.flow.map(|v| if v.is_finite() { (v * turn).round() / turn } else { 0. });
        let numbers: [f32; 72] = [
            cutoff,
            look.normal_scale,
            look.roughness,
            look.metallic,
            look.occlusion
                .map_or(0., |_| look.occlusion_strength.clamp(0., 1.)),
            flag(look.normal.is_some()),
            flag(look.rough.is_some()),
            flag(look.unlit),
            glow[0],
            glow[1],
            glow[2],
            alpha,
            flag(overlay.is_some()),
            flag(ao_uv1),
            flag(baked && overlay.is_some()),
            flag(look.normal.is_some_and(|p| p.normal_xy)),
            1.,1.,1.,0.,
            0.,0.,0.,0.,
            0.,0.,0.,0.,
            0.,0.,0.,0., // UV0 offset, MaterialX slot and layer flag
            0.,0.,0.,1.5, // optics
            0.,0.,0.,0., // vary: mode, courses, step, patches per metre
            0.,0.,0.,0., // patch: tint, damp, joint, world repeats per metre
            0.,0.,0.,0., // wash: which coat has a picture, its repeats per metre
            0.,0.,0.,0., 0.,0.,0.,0., // first coat: masks, tint and damp
            0.,0.,0.,0., 0.,0.,0.,0., // second coat
            0.,0.,0.,0., // relief: parallax depth, relief world repeats, strength, base rough
            flow[0], flow[1], look.glow_by as u32 as f32, 0., // life
        ];
        let numbers = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("surface"),
            contents: bytemuck::cast_slice(&numbers),
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
        });
        let views = maps.map(|map| &map.unwrap_or(&white).view);
        let view = |i: usize| w::BindingResource::TextureView(views[i]);
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("surface"),
            layout: r.paint.layout(d),
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: view(0),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::Sampler(&sampler),
                },
                w::BindGroupEntry {
                    binding: 2,
                    resource: numbers.as_entire_binding(),
                },
                w::BindGroupEntry {
                    binding: 3,
                    resource: view(1),
                },
                w::BindGroupEntry {
                    binding: 4,
                    resource: view(2),
                },
                w::BindGroupEntry {
                    binding: 5,
                    resource: view(3),
                },
                w::BindGroupEntry {
                    binding: 6,
                    resource: view(4),
                },
                w::BindGroupEntry {
                    binding: 7,
                    resource: w::BindingResource::TextureView(&overlay.or(layer).unwrap_or(&white).view),
                },
                w::BindGroupEntry {
                    binding: 8,
                    resource: w::BindingResource::Sampler(clamp.as_ref().unwrap_or(&sampler)),
                },
                w::BindGroupEntry {
                    binding: 9,
                    resource: w::BindingResource::Sampler(if ao_uv1 {
                        clamp.as_ref().unwrap()
                    } else {
                        &sampler
                    }),
                },
                w::BindGroupEntry {
                    binding: 10,
                    resource: w::BindingResource::TextureView(&height.unwrap_or(&white).view),
                },
            ],
        });
        Self {
            group,
            like: 0,
            parameters: numbers,
            _tiles: Arc::default(),
            _sources: Arc::default(),
            second: overlay.is_some() || ao_uv1,
            cutout: cutoff > 0.,
            blend: look.blend,
            rare: Arc::default(),
        }
    }
    /// No maps: a section without a material keeps its vertex colour alone.
    pub(crate) fn plain(r: &Renderer) -> Self {
        r.paint
            .plain
            .get_or_init(|| Self { like: 1, ..Self::new(r, &Look::default()) })
            .clone()
    }
}

/// Texture coordinates for a batch with no surfaces of its own. They all read
/// the one white pixel, but they differ from vertex to vertex: where they do
/// not change across a triangle, some software renderers (lavapipe in Mesa
/// 25.0) take the mip level of a zero change to be no level at all and sample
/// black, and every untextured creature drew black there.
pub(crate) fn plain_uv(vertices: u32) -> Vec<[f32; 2]> {
    const STEPS: u32 = 4096;
    (0..vertices)
        .map(|i| [(i % STEPS) as f32 / STEPS as f32, (i / STEPS % STEPS) as f32 / STEPS as f32])
        .collect()
}

/// Decode every image of an imported model, in order. Safe on a loading thread.
pub fn decode_all(textures: &[gw_assets::Texture]) -> Result<Vec<image::RgbaImage>> {
    textures.iter().map(|t| Paint::decode(&t.bytes)).collect()
}
/// Upload an imported model's materials. `images` are `textures` decoded, in the
/// same order. An image is uploaded once as colour and once as numbers if
/// materials use it both ways.
// Trim before validating, staging or storing optional PBR images. Maps shared
// with a colour slot still load through the surviving reference.
fn visible_materials<'a>(r: &Renderer, source: &'a [gw_assets::Material]) -> std::borrow::Cow<'a, [gw_assets::Material]> {
    if !r.is_lightweight() { return std::borrow::Cow::Borrowed(source); }
    std::borrow::Cow::Owned(source.iter().cloned().map(|mut m| {
        m.normal = None;
        m.rough = None;
        m.occlusion = None;
        m
    }).collect())
}
pub fn surfaces(
    r: &Renderer,
    materials: &[gw_assets::Material],
    textures: &[gw_assets::Texture],
    images: &[image::RgbaImage],
) -> Result<Vec<Surface>> {
    if r.is_compact() { return Ok(coverage::surfaces(r, materials, textures)); }
    let selected = visible_materials(r, materials);
    let materials = selected.as_ref();
    ensure!(
        textures.len() == images.len(),
        "{} decoded images for {} textures",
        images.len(),
        textures.len()
    );
    for image in materials.iter().flat_map(|m| m.all_images()).flatten() {
        ensure!(
            (image as usize) < images.len(),
            "material names image {image} of {}",
            images.len()
        );
    }
    let mut uploaded = HashMap::new();
    let mut paint = |image: Option<u32>, colour: bool| {
        image.map(|i| {
            uploaded
                .entry((i, colour))
                .or_insert_with(|| {
                    Paint::upload(r, &images[i as usize], textures[i as usize].wrap, colour)
                })
                .clone()
        })
    };
    Ok(map_surfaces(r, materials, &[], &[], &mut paint))
}
fn map_surfaces(
    r: &Renderer,
    materials: &[gw_assets::Material],
    layers: &[Option<u32>],
    heights: &[Option<u32>],
    paint: &mut impl FnMut(Option<u32>, bool) -> Option<Paint>,
) -> Vec<Surface> {
    materials
        .iter()
        .enumerate()
        .map(|(k, m)| {
            let [base, normal, rough, occlusion, glow] = [
                paint(m.base, true),
                paint(m.normal, false),
                paint(m.rough, false),
                paint(m.occlusion, false),
                paint(m.glow, true),
            ];
            let overlay = paint(m.overlay, true);
            let layer = paint(layers.get(k).copied().flatten(), true);
            let height = paint(heights.get(k).copied().flatten(), false);
            Surface::mapped(
                r,
                &Look {
                    base: base.as_ref(),
                    normal: normal.as_ref(),
                    normal_scale: m.normal_scale,
                    rough: rough.as_ref(),
                    roughness: m.roughness,
                    metallic: m.metallic,
                    occlusion: occlusion.as_ref(),
                    occlusion_strength: m.occlusion_strength,
                    height: height.as_ref(),
                    cutoff: m.cutoff,
                    unlit: m.unlit,
                    glow: glow.as_ref(),
                    glow_color: m.glow_color,
                    glow_by: m.glow_by,
                    flow: m.flow,
                    blend: m.blend,
                    alpha: m.alpha,
                },
                overlay.as_ref(),
                m.occlusion_uv1,
                m.includes_occlusion,
                None,
                layer.as_ref(),
            )
        })
        .collect()
}
#[derive(Default)]
pub(crate) struct Tiles {
    entries: HashMap<(String, bool, Option<u32>), (Weak<Paint>, u64)>,
    /// Images on their way up in pieces, shared by every model that waits for one.
    rising: HashMap<(String, bool, Option<u32>), Weak<std::sync::Mutex<stepped::Rising>>>,
    live_bytes: u64,
    peak_bytes: u64,
    decodes: u64,
    uploads: u64,
}
impl Tiles {
    // Reuse the existing eviction pass. No per-frame scan or GPU wait.
    fn prune(&mut self) {
        let mut live = 0;
        self.entries.retain(|_, (p, bytes)| {
            if p.strong_count() == 0 { return false }
            live += *bytes;
            true
        });
        self.live_bytes = live;
        self.rising.retain(|_, p| p.strong_count() > 0);
    }
    fn find(&self, key: &(String, bool, Option<u32>)) -> Option<Arc<Paint>> {
        let get = |k: &(String, bool, Option<u32>)| self.entries.get(k).and_then(|(p, _)| p.upgrade());
        if let Some(p) = get(key) { return Some(p); }
        let limit = key.2?;
        // DDS keys select a particular mip. Other images already smaller
        // than the requested side can use the native upload unchanged.
        if key.0.starts_with("dds/") { return None; }
        let p = get(&(key.0.clone(), key.1, None))?;
        (p.size[0].max(p.size[1]) <= limit).then_some(p)
    }
    // A different scene may have finished the same upload in between.
    fn publish(&mut self, mut key: (String, bool, Option<u32>), paint: Arc<Paint>) -> Arc<Paint> {
        if let Some(first) = self.find(&key) { return first; }
        // Shrinking always fills the requested longest side. Anything
        // smaller was unchanged and may serve every larger size as well.
        if !key.0.starts_with("dds/") && key.2.is_some_and(|side| paint.size[0].max(paint.size[1]) < side) {
            key.2 = None;
        }
        self.insert(key, &paint);
        paint
    }
    fn insert(&mut self, key: (String, bool, Option<u32>), paint: &Arc<Paint>) {
        let bytes = paint.bytes();
        self.entries.insert(key, (Arc::downgrade(paint), bytes));
        self.live_bytes += bytes;
        self.peak_bytes = self.peak_bytes.max(self.live_bytes);
        self.uploads += 1;
    }
}
pub fn peak_tile_bytes(r: &Renderer) -> u64 {
    r.paint.tiles.lock().unwrap().peak_bytes
}
/// Lifetime counters and currently resident images for the automatic model loader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileStats {
    pub decodes: u64,
    pub uploads: u64,
    pub resident: usize,
}
pub fn tile_stats(r: &Renderer) -> TileStats {
    let tiles = r.paint.tiles.lock().unwrap();
    TileStats {
        decodes: tiles.decodes,
        uploads: tiles.uploads,
        resident: tiles
            .entries
            .values()
            .filter(|(p, _)| p.strong_count() > 0)
            .count(),
    }
}
/// Estimated live image payload, including mip levels. Excludes driver
/// overhead, frame targets and images outside the imported model cache.
pub fn resident_tile_bytes(r: &Renderer) -> u64 {
    r.paint.tiles.lock().unwrap().entries.values()
        .filter(|(p, _)| p.strong_count() > 0).map(|(_, bytes)| *bytes).sum()
}

/// Maximum edge for newly loaded scenery. DDS files retain their authored mip tail.
/// Character skins, terrain and UI keep their own sizes.
pub fn limit_scenery(r: &mut Renderer, side: Option<u32>) {
    r.paint.scenery_side.set(side.filter(|&n| n > 0));
}

pub fn scenery_side(r: &Renderer) -> Option<u32> {
    r.paint.scenery_side.get()
}

/// Cap subsequent character texture uploads independently of scenery and UI.
/// Existing models retain their original shared images. None or zero removes the cap.
pub fn limit_skins(r: &mut Renderer, side: Option<u32>) {
    r.paint.skin_side.set(side.filter(|&n| n > 0));
}

pub fn skin_side(r: &Renderer) -> Option<u32> {
    r.paint.skin_side.get()
}

/// Use None while uploading portraits. Nested scopes restore the previous cap,
/// including on early return or unwind. Set this around upload, not preparation.
pub fn with_skin_side<T>(r: &Renderer, side: Option<u32>, load: impl FnOnce() -> T) -> T {
    with_side(&r.paint.skin_side, side, load)
}

/// Temporarily set the limit for a group of models whose textures cover a
/// larger area. Restore the ordinary limit on early return or panic.
pub fn with_scenery_side<T>(r: &Renderer, side: Option<u32>, load: impl FnOnce() -> T) -> T {
    with_side(&r.paint.scenery_side, side, load)
}

fn with_side<T>(cell: &std::cell::Cell<Option<u32>>, side: Option<u32>, load: impl FnOnce() -> T) -> T {
    struct Reset<'a>(&'a std::cell::Cell<Option<u32>>, Option<u32>);
    impl Drop for Reset<'_> {
        fn drop(&mut self) {
            self.0.set(self.1);
        }
    }
    let _reset = Reset(cell, cell.replace(side.filter(|&n| n > 0)));
    load()
}

/// Opt in to persistent, checksummed thumbnails for capped maps up to
/// 512px. The caller owns the cache directory and its lifetime.
pub fn small_map_cache(r: &mut Renderer, dir: Option<std::path::PathBuf>, budget: u64) {
    r.paint.small_maps = dir.map(|path| Arc::new(scaled::Store::new(path, budget)));
}

fn image_key(texture: &gw_assets::Texture) -> String {
    let mut key = gw_assets::fingerprint::Recipe::new("gw.image.v1");
    key.add("encoded", &texture.bytes).unwrap();
    key.id()
}

// Share the first decode across the outfit workers. Once uploaded, the
// surface retains only a small marker. No graphics handles cross devices
// and there is no permanent cache of pixels. A renderer without a matching
// live tile (e.g. after device loss) can always decode the original again.
#[derive(Default)]
struct Staged(std::sync::OnceLock<std::sync::Mutex<Option<image::RgbaImage>>>);

impl Staged {
    fn prepare(id: &str, bytes: &[u8]) -> Arc<Self> {
        use std::sync::{LazyLock, Mutex};
        static LIVE: LazyLock<Mutex<HashMap<String, Weak<Staged>>>> = LazyLock::new(Default::default);
        let source = {
            let mut live = LIVE.lock().unwrap();
            if let Some(source) = live.get(id).and_then(Weak::upgrade) {
                source
            } else {
                live.retain(|_, value| value.strong_count() > 0);
                let source = Arc::new(Self::default());
                live.insert(id.to_owned(), Arc::downgrade(&source));
                source
            }
        };
        // A corrupt input will report the normal contextual error at upload.
        source.0.get_or_init(|| Mutex::new(Paint::decode(bytes).ok()));
        source
    }

    fn take(&self) -> Option<image::RgbaImage> {
        self.0.get()?.lock().unwrap().take()
    }
}

/// The renderer's skin texture settings, captured before starting an import worker.
pub struct SkinImages {
    tier: crate::renderer::Tier,
    side: Option<u32>,
    cache: Option<Arc<scaled::Store>>,
}

impl SkinImages {
    pub fn for_renderer(r: &Renderer) -> Self {
        use crate::renderer::Tier;
        let tier = if r.is_compact() { Tier::Compact } else if r.is_lightweight() { Tier::Lightweight } else { Tier::Full };
        Self { tier, side: skin_side(r), cache: r.paint.small_maps.clone() }
    }
}

enum PreparedMaps {
    Shared(HashMap<String, Arc<Staged>>),
    Bounded(u32, HashMap<String, (image::RgbaImage, bool)>),
}

impl PreparedMaps {
    fn empty() -> Self { Self::Shared(HashMap::new()) }

    fn pixels(&mut self, id: &str, limit: Option<u32>) -> Option<(image::RgbaImage, bool)> {
        match self {
            Self::Shared(maps) => maps.get(id).and_then(|s| s.take()).map(|image| (scaled::shrink(image, limit), false)),
            Self::Bounded(side, maps) if Some(*side) == limit => maps.remove(id),
            Self::Bounded(..) => None,
        }
    }
}

/// Fingerprints travel with the encoded bytes, so an image cannot change
/// after its key is computed.
pub(crate) struct Images {
    textures: Vec<gw_assets::Texture>,
    ids: HashMap<u32, String>,
    sources: PreparedMaps,
}

impl Images {
    pub(crate) fn prepare(textures: Vec<gw_assets::Texture>, tier: crate::renderer::Tier, materials: &[gw_assets::Material]) -> Self {
        Self::prepare_with(textures, tier, materials, None).expect("uncapped image staging is infallible")
    }

    pub(crate) fn prepare_skin(
        textures: Vec<gw_assets::Texture>, settings: &SkinImages, materials: &[gw_assets::Material],
    ) -> Result<Self> {
        Self::prepare_with(textures, settings.tier, materials, Some(settings))
    }

    fn prepare_with(
        textures: Vec<gw_assets::Texture>, tier: crate::renderer::Tier,
        materials: &[gw_assets::Material], settings: Option<&SkinImages>,
    ) -> Result<Self> {
        use crate::renderer::Tier;
        let mut ids = HashMap::new();
        let mut sources = match settings.and_then(|s| s.side) {
            Some(side) => PreparedMaps::Bounded(side, HashMap::new()),
            None => PreparedMaps::empty(),
        };
        if tier != Tier::Compact {
            for (i, texture) in textures.iter().enumerate() {
                if tier == Tier::Lightweight && !materials.iter().any(|m|
                    [m.base, m.overlay, m.glow].contains(&Some(i as u32))) { continue; }
                let id = image_key(texture);
                if !texture.bytes.starts_with(b"DDS ") {
                    match &mut sources {
                        PreparedMaps::Shared(maps) => { maps.insert(id.clone(), Staged::prepare(&id, &texture.bytes)); }
                        PreparedMaps::Bounded(side, maps) => {
                            if !maps.contains_key(&id) {
                                let pixels = scaled::decode_with_store(
                                    settings.and_then(|s| s.cache.as_deref()), &id, &texture.bytes, Some(*side),
                                )?;
                                maps.insert(id.clone(), pixels);
                            }
                        }
                    }
                }
                ids.insert(i as u32, id);
            }
        }
        Ok(Self { textures, ids, sources })
    }

    pub(crate) fn upload(mut self, r: &Renderer, materials: &[gw_assets::Material]) -> Result<Vec<Surface>> {
        let mut surfaces = load_maps(r, materials, &self.textures, self.ids, skin_side(r), &mut self.sources, "prepared skin", &[], &[], None)?;
        if let PreparedMaps::Shared(sources) = self.sources {
            let markers: Arc<[_]> = sources.into_values().collect();
            // A hit on the renderer's existing cache needs no new pixels either.
            for m in markers.iter() {
                drop(m.take());
            }
            for surface in &mut surfaces {
                surface._sources = markers.clone();
            }
        }
        Ok(surfaces)
    }
}

#[test]
fn bounded_skin_preparation_reuses_disk_thumbnails() {
    let dir = tempfile::tempdir().unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(32, 16, image::Rgba([31, 63, 127, 255]))
        .write_to(&mut png, image::ImageFormat::Png).unwrap();
    let texture = gw_assets::Texture { bytes: png.into_inner(), wrap: [Wrap::Repeat; 2] };
    let id = image_key(&texture);
    let materials = [gw_assets::Material { base: Some(0), ..Default::default() }];
    for (budget, hit) in [(4096, false), (0, true)] {
        let settings = SkinImages {
            tier: crate::renderer::Tier::Full,
            side: Some(8),
            cache: Some(Arc::new(scaled::Store::new(dir.path().into(), budget))),
        };
        let mut images = Images::prepare_skin(vec![texture.clone()], &settings, &materials).unwrap();
        let (pixels, reused) = images.sources.pixels(&id, Some(8)).unwrap();
        assert_eq!(pixels.dimensions(), (8, 4));
        assert_eq!(reused, hit);
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// Decode and upload an imported model's materials in one call.
pub fn load(
    r: &Renderer,
    materials: &[gw_assets::Material],
    textures: &[gw_assets::Texture],
) -> Result<Vec<Surface>> {
    load_layered(r, materials, textures, &[])
}
/// As `load`, with each material's coat picture, by index in `textures`.
pub fn load_layered(
    r: &Renderer,
    materials: &[gw_assets::Material],
    textures: &[gw_assets::Texture],
    layers: &[Option<u32>],
) -> Result<Vec<Surface>> {
    load_laid(r, materials, textures, layers, &[])
}
/// As `load`, with each material's optional coat picture and height picture,
/// by index in `textures`.
pub fn load_laid(
    r: &Renderer,
    materials: &[gw_assets::Material],
    textures: &[gw_assets::Texture],
    layers: &[Option<u32>],
    heights: &[Option<u32>],
) -> Result<Vec<Surface>> {
    load_laid_with_progress(r, materials, textures, layers, heights, None)
}

pub(crate) fn load_laid_with_progress(
    r: &Renderer,
    materials: &[gw_assets::Material],
    textures: &[gw_assets::Texture],
    layers: &[Option<u32>],
    heights: &[Option<u32>],
    progress: Option<&crate::waiting::Progress>,
) -> Result<Vec<Surface>> {
    load_maps(r, materials, textures, HashMap::new(), scenery_side(r), &mut PreparedMaps::empty(), "scenery", layers, heights, progress)
}

pub(crate) fn load_skin(
    r: &Renderer, materials: &[gw_assets::Material], textures: &[gw_assets::Texture],
) -> Result<Vec<Surface>> {
    load_maps(r, materials, textures, HashMap::new(), skin_side(r), &mut PreparedMaps::empty(), "skin", &[], &[], None)
}

fn load_maps(
    r: &Renderer, materials: &[gw_assets::Material], textures: &[gw_assets::Texture],
    mut ids: HashMap<u32, String>, limit: Option<u32>,
    staged: &mut PreparedMaps, source: &str, layers: &[Option<u32>], heights: &[Option<u32>],
    progress: Option<&crate::waiting::Progress>,
) -> Result<Vec<Surface>> {
    if r.is_compact() { return Ok(coverage::surfaces(r, materials, textures)); }
    let selected = visible_materials(r, materials);
    let materials = selected.as_ref();
    if let Some(p) = progress { p.total(materials.len()); }
    // Keep ownership on the surfaces so unloading the last batch frees the GPU
    // texture. A changed file gets a new key, even if its URI stays the same.
    r.paint.tiles.lock().unwrap().prune();
    let mut decoded = HashMap::new();
    let mut paints = HashMap::new();
    for (k, m) in materials.iter().enumerate() {
        for (index, colour) in [
            (m.base, true),
            (m.normal, false),
            (m.rough, false),
            (m.occlusion, false),
            (m.glow, true),
            (m.overlay, true),
            (layers.get(k).copied().flatten(), true),
            (heights.get(k).copied().flatten(), false),
        ] {
            let Some(i) = index else { continue };
            if paints.contains_key(&(i, colour)) {
                continue;
            }
            let texture = textures
                .get(i as usize)
                .with_context(|| format!("material names image {i} of {}", textures.len()))?;
            let id = ids.entry(i).or_insert_with(|| image_key(texture));
            let chain = texture.bytes.starts_with(b"DDS ").then(|| dds::Dds::parse(&texture.bytes)).transpose()?;
            let (variant, level) = if let Some(d) = &chain {
                ensure!(d.srgb() == colour, "DDS image {i} has the wrong colour space for its material slot");
                let level = d.first_for_side(limit.unwrap_or(u32::MAX).min(r.device().limits().max_texture_dimension_2d))?;
                (format!("dds/{:?}/{}", d.compression(), id), Some(level))
            } else {
                (id.clone(), limit)
            };
            let key = (variant, colour, level);
            // Never hold the card index while decoding, uploading or reporting progress.
            let (existing, live, peak) = {
                let tiles = r.paint.tiles.lock().unwrap();
                (tiles.find(&key), tiles.live_bytes, tiles.peak_bytes)
            };
            let shared = if let Some(p) = existing {
                p
            } else if let Some(chain) = chain {
                let p = Arc::new(chain.upload_from(r, texture.wrap, level.unwrap())?);
                r.paint.tiles.lock().unwrap().publish(key, p)
            } else {
                let pixels = match decoded.entry(id.clone()) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        let (image, reused) = match staged.pixels(id, limit) {
                            Some(pixels) => pixels,
                            None => scaled::decode(r, id, &texture.bytes, limit)?,
                        };
                        if !reused {r.paint.tiles.lock().unwrap().decodes += 1;}
                        e.insert(image)
                    }
                };
                // A failed allocation used to name only "paint". This digest
                // identifies the encoded asset without exposing a local path.
                let label = format!("{source} {id} live={live} peak={peak}");
                let p = Arc::new(Paint::named_upload(r, pixels, texture.wrap, colour, &label));
                r.paint.tiles.lock().unwrap().publish(key, p)
            };
            paints.insert((i, colour), shared);
        }
        for i in [m.rough, m.occlusion].into_iter().flatten() {
            ensure!(!paints[&(i, false)].normal_xy, "BC5 image {i} needs a normal slot");
        }
        if let Some(p) = progress { p.advance(1); }
    }
    let mut surfaces = map_surfaces(r, materials, layers, heights, &mut |image, colour| {
        image.map(|i| {
            let mut paint = (*paints[&(i, colour)]).clone();
            paint.wrap = textures[i as usize].wrap;
            paint
        })
    });
    for (k, (s, m)) in surfaces.iter_mut().zip(materials).enumerate() {
        let slots = [(m.base, true), (m.normal, false), (m.rough, false), (m.occlusion, false), (m.glow, true), (m.overlay, true),
            (layers.get(k).copied().flatten(), true), (heights.get(k).copied().flatten(), false)];
        // An image that both keep is one and the same as long as either is there.
        let images = slots.map(|(i, colour)| i.map(|i| (Arc::as_ptr(&paints[&(i, colour)]) as usize, textures[i as usize].wrap)));
        let plain = gw_assets::Material { base: None, normal: None, rough: None, occlusion: None, glow: None, overlay: None, ..m.clone() };
        s.like = likeness(&(images, plain));
        // A part cut from a model can outlive the rest. Retain only
        // the maps this material binds, including its coat and relief.
        s._tiles = slots.iter().filter_map(|&(i, colour)| i.map(|i| paints[&(i, colour)].clone())).collect();
    }
    Ok(surfaces)
}

/// A number for what this says of a surface, never 0.
pub(crate) fn likeness(of: &impl std::fmt::Debug) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    format!("{of:?}").hash(&mut hash);
    hash.finish().max(1)
}
/// The texture stream of a painted batch. Clones share the GPU buffer.
#[derive(Clone)]
pub(crate) struct Painted {
    pub(crate) uv: crate::landscape::Stretch,
    pub(crate) sections: Vec<(Range<u32>, Surface)>,
    /// A graph over vertex colours alone, on a private white surface.
    pub(crate) vertex_layer: Option<usize>,
    /// Some section has holes, so its shadow must have them too.
    pub(crate) cutout: bool,
    /// Some section is see-through and waits for the pass after everything solid.
    pub(crate) blend: bool,
}
impl Painted {
    /// The plain surface over a whole batch, for one that has no surfaces of its
    /// own and is shaded by its normals.
    pub(crate) fn plain(r: &Renderer, vertices: u32, count: u32) -> Self {
        let whole = count - count % 3;
        Self::new(r, vertices, count, &plain_uv(vertices), &[], &[(0..whole, None)])
            .expect("a plain surface fits every batch")
    }
    /// `count` is the batch's vertices when unindexed and its indices otherwise.
    pub(crate) fn new(
        r: &Renderer,
        vertices: u32,
        count: u32,
        uv: &[[f32; 2]],
        uv1: &[[f32; 2]],
        sections: &[(Range<u32>, Option<Surface>)],
    ) -> std::result::Result<Self, &'static str> {
        Self::weighted(r, vertices, count, uv, uv1, sections, &[])
    }
    pub(crate) fn weighted(
        r: &Renderer,
        vertices: u32,
        count: u32,
        uv: &[[f32; 2]],
        uv1: &[[f32; 2]],
        sections: &[(Range<u32>, Option<Surface>)],
        wind: &[[f32; 4]],
    ) -> std::result::Result<Self, &'static str> {
        if !wind.is_empty() && wind.len() != vertices as usize {
            return Err("expected one wind vector per vertex");
        }
        use w::util::DeviceExt;
        let coords = Self::coordinates(vertices, count, uv, uv1, sections, wind)?;
        let uv = r
            .device()
            .create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("texture coordinates"),
                contents: bytemuck::cast_slice(&coords),
                usage: w::BufferUsages::VERTEX,
            });
        Ok(Self::with_coordinates(r, uv, sections, !wind.is_empty()))
    }
    /// The coordinate stream as the buffer holds it. Safe on a loading thread.
    pub(crate) fn coordinates<S: Seconds>(
        vertices: u32,
        count: u32,
        uv: &[[f32; 2]],
        uv1: &[[f32; 2]],
        sections: &[(Range<u32>, S)],
        wind: &[[f32; 4]],
    ) -> std::result::Result<Vec<[f32; 5]>, &'static str> {
        if uv.len() != vertices as usize {
            return Err("expected one texture coordinate per vertex");
        }
        if uv1.len() != uv.len()
            && (!uv1.is_empty()
                || sections
                    .iter()
                    .any(|(_, s)| s.second()))
        {
            return Err("expected one TEXCOORD_1 per vertex");
        }
        if !uv.iter().chain(uv1).flatten().all(|v| v.is_finite()) {
            return Err("texture coordinate is not finite");
        }
        if sections.iter().any(|(run, _)| {
            run.start > run.end
                || run.end > count
                || !run.start.is_multiple_of(3)
                || !run.end.is_multiple_of(3)
        }) {
            return Err("section outside the batch or not whole triangles");
        }
        let mut coords: Vec<_> = uv
            .iter()
            .enumerate()
            .map(|(i, &[u, v])| {
                let [x, y] = uv1.get(i).copied().unwrap_or_default();
                let weights = wind.get(i).copied().unwrap_or_default();
                let bytes = weights.map(|w| (255. * w.clamp(0., 1.)).round() as u8);
                [u, v, x, y, f32::from_ne_bytes(bytes)]
            })
            .collect();
        if coords.is_empty() {
            // An empty batch still needs a buffer to bind.
            coords.push([0.; 5]);
        }
        Ok(coords)
    }
    pub(crate) fn with_coordinates(
        r: &Renderer, uv: impl Into<crate::landscape::Stretch>, sections: &[(Range<u32>, Option<Surface>)], wind: bool,
    ) -> Self {
        let sections: Vec<_> = sections
            .iter()
            .filter(|(run, _)| !run.is_empty())
            .map(|(run, surface)| {
                (
                    run.clone(),
                    surface.clone().unwrap_or_else(|| Surface::plain(r)),
                )
            })
            .collect();
        Self {
            uv: uv.into(),
            vertex_layer: None,
            cutout: wind || sections.iter().any(|(_, surface)| surface.cutout),
            blend: sections.iter().any(|(_, surface)| surface.blend),
            sections,
        }
    }
}
/// Whether a section reads the second coordinates.
pub(crate) trait Seconds {
    fn second(&self) -> bool;
}
impl Seconds for Option<Surface> {
    fn second(&self) -> bool {
        self.as_ref().is_some_and(|m| m.second)
    }
}
/// Known before there is a surface.
impl Seconds for bool {
    fn second(&self) -> bool {
        *self
    }
}

/// Number of compact cutouts that fell back to their geometry.
pub fn mask_fallbacks(r: &Renderer) -> u64 { r.paint.mask_fallbacks.get() }

#[cfg(test)]
#[path="paint/skin_limits.rs"]
mod skin_limits;
#[cfg(test)]
mod tests {
    /// No two vertices share coordinates, so no triangle of a plain batch has
    /// coordinates that stay the same across it.
    #[test]
    fn plain_coordinates_differ_from_vertex_to_vertex() {
        let uv = super::plain_uv(200_000);
        assert!(uv.iter().flatten().all(|c| (0. ..1.).contains(c)));
        let mut keys: Vec<(u32, u32)> = uv.iter().map(|[u, v]| (u.to_bits(), v.to_bits())).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), uv.len());
    }
}
