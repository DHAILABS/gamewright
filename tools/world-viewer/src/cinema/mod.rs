//! Forward HDR pass family. The browser consumes the same reflected plan as wgpu.
//! Geometry is indexed, with per-vertex material, bone and instance parameters.
use crate::materialx::{Domain, Library, Quality};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};
use wgpu::{self as w, util::DeviceExt};

pub mod district;
pub const WORLD_EFFECTS: &str = include_str!("world.wgsl");
/// Supply the five ordinary Cinema hooks while preserving world placement,
/// visibility, probe transport, shadows and the shared wave spectrum.
pub fn world_effects(hooks: &str) -> String {
    let (before, rest) = WORLD_EFFECTS
        .split_once("fn deform(")
        .expect("world hook start");
    let (_, after) = rest
        .split_once("fn room_reflection(")
        .expect("world hook end");
    format!("{before}\n{hooks}\nfn room_reflection({after}")
}
mod budget;
mod bundle;
mod cache;
mod recipe;
mod stock;
pub use budget::{Budget, PendingTiming, Profiler, Timing, benchmark};
#[cfg(test)]
mod tests;
pub use cache::{Pending, PipelineCache};
pub use gw_spatial::cinema::{Environment, Frame, History, Irradiance, PROBES, View};
pub use recipe::{Medium, Model, Recipe, SetReport};
mod irradiance;
pub use irradiance::ProbeVolume;
pub use stock::{Instance, compile_surfaces};

/// Default effect entry points for a compiled Cinema material package.
pub const STANDARD_EFFECTS: &str = include_str!("standard_fx.wgsl");

pub const PASSES: [&str; 7] = [
    "shadow", "mirror", "opaque", "weather", "temporal", "glare", "grade",
];
const HDR: w::TextureFormat = w::TextureFormat::Rgba16Float;
const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;

#[derive(Serialize, Clone, Debug)]
pub struct Draw {
    vs: &'static str,
    fs: &'static str,
    slots: Vec<u32>,
    // Zero selects indexed geometry, positive counts are generated vertices.
    count: u32,
    pass: usize,
}
#[derive(Serialize)]
pub struct Plan {
    pub code: String,
    pub maps: Vec<(String, bool)>,
    pub draws: Vec<Draw>,
    pub economy: bool,
    pub instanced: bool,
    pub scale: f32,
    /// Keep temporal history at shading resolution on bandwidth-limited devices.
    /// Upscale in the final display pass, leaving overlays at native resolution.
    pub compact_history: bool,
    /// For data-driven plans only. Binds geometry IDs to named material slots.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<String>,
}
impl Plan {
    /// Omit the planar view for a shipping scene which never uses mirror
    /// diagnostics. Keep it when any material actually samples reflections.
    pub fn omit_debug_mirror(&mut self) -> bool {
        if self
            .draws
            .iter()
            .any(|draw| draw.pass != 6 && draw.slots.contains(&11))
        {
            return false;
        }
        self.draws.retain(|draw| draw.pass != 1);
        true
    }
}
/// Game supplies the material hooks, deformation and emitter placement.
/// Pipeline layouts come from static resource use, including graph reads.
pub fn compile(
    lib: &mut Library,
    graphs: &[(&str, Domain, &str)],
    quality: Quality,
    hooks: &str,
    particle_count: u32,
) -> Result<Plan> {
    let economy = quality == Quality::Economy;
    let mut have_maps = false;
    for &(_, _, source) in graphs {
        if !lib
            .compile_bound(source, quality, 12)?
            .report
            .maps
            .is_empty()
        {
            have_maps = true;
            break;
        }
    }
    let sampler = if have_maps {
        ""
    } else {
        "@group(0) @binding(1) var paint_sampler:sampler;"
    };
    let weather = particle_count > 0;
    let instanced = hooks.contains("fn world_scene_vs(");
    let defaults = if instanced {
        ""
    } else {
        "
    fn open_path(a:vec3f,b:vec3f)->f32{return 1.;}
    fn local_visibility(p:vec3f,n:vec3f,i:u32)->f32{return 1.;}
    fn ocean_override()->bool{return false;}
    fn wave_impulse(p:vec2f,t:f32)->vec3f{return vec3f(0.);}
    fn room_reflection(p:vec3f,d:vec3f,rough:f32,base:vec3f)->vec3f{return base;}
    "
    };
    let host = format!(
        "\n// weather: {weather}\nconst economy={economy};{sampler}\n{}\n{}\n{hooks}\n{defaults}\n{}",
        include_str!("geometry.wgsl"),
        include_str!("materials.wgsl"),
        include_str!("resolve.wgsl")
    );
    // Slots 10..16 belong to the original render targets. Preserve their ABI.
    let linked = lib.link_slots(
        graphs,
        quality,
        &host,
        &[2, 3, 4, 5, 6, 7, 8, 9, 17, 18, 19, 20],
    )?;

    let module = naga::front::wgsl::parse_str(&linked.shader)?;
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)?;
    let liquid = module.entry_points.iter().any(|e| e.name == "refract_fs");
    let mut draws = Vec::new();
    for (pass, vs, fs, count) in [
        (0, "shadow_vs", "cutout", 0),
        (1, "mirror_vs", "mirror_fs", 0),
        (2, "scene_vs", "cutout", 0),
        (2, "scene_vs", "scene_fs", 0),
        (2, "screen", "sky", 3),
        // Subpass of opaque. Its HDR and velocity inputs are immutable.
        (7, "screen", "transfer_fs", 3),
        (7, "scene_vs", "refract_fs", 0),
        (
            3,
            "particles",
            "weather",
            particle_count.checked_mul(6).context("particle count")?,
        ),
        (4, "screen", "resolve", 3),
        (5, "screen", "glare", 3),
        (6, "screen", "display", 3),
    ] {
        if (pass == 3 && count == 0) || (pass == 7 && !liquid) {
            continue;
        }
        let vs = if instanced {
            match vs {
                "scene_vs" => "world_scene_vs",
                "mirror_vs" => "world_mirror_vs",
                "shadow_vs" => "world_shadow_vs",
                _ => vs,
            }
        } else {
            vs
        };
        let mut slots = Vec::new();
        for name in [vs, fs] {
            let entry = module
                .entry_points
                .iter()
                .position(|e| e.name == name)
                .with_context(|| format!("missing {name}"))?;
            let used = info.get_entry_point(entry);
            for (h, g) in module.global_variables.iter() {
                if let Some(binding) = &g.binding
                    && !used[h].is_empty()
                {
                    ensure!(
                        binding.group == 0 && binding.binding <= if instanced { 25 } else { 23 },
                        "unexpected binding"
                    );
                    slots.push(binding.binding);
                }
            }
        }
        slots.sort();
        slots.dedup();

        ensure!(
            slots.iter().filter(|&&s| (2..=22).contains(&s)).count() <= 16,
            "{fs} exceeds WebGPU texture budget"
        );
        for &s in &slots {
            ensure!(
                !matches!(s, 21 | 22) || pass == 7,
                "opaque snapshots require the refraction pass"
            );
            if let Some(i) = map_slot(s) {
                ensure!(i < linked.maps.len(), "{fs} requests missing texture {i}");
            }
        }
        draws.push(Draw {
            vs,
            fs,
            slots,
            count,
            pass,
        });
    }
    Ok(Plan {
        code: linked.shader,
        instanced,
        compact_history: false,
        scale: if economy { 0.7 } else { 1. },
        maps: linked.maps,
        materials: Vec::new(),
        draws,
        economy,
    })
}
fn map_slot(binding: u32) -> Option<usize> {
    match binding {
        2..=9 => Some((binding - 2) as usize),
        17..=20 => Some((binding - 9) as usize),
        _ => None,
    }
}
fn size(w: u32, h: u32) -> w::Extent3d {
    w::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    }
}
fn tex(d: &w::Device, format: w::TextureFormat, size: w::Extent3d) -> w::TextureView {
    d.create_texture(&w::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
    .create_view(&Default::default())
}
fn pipeline(
    d: &w::Device,
    module: &w::ShaderModule,
    draw: &Draw,
    cache: Option<&w::PipelineCache>,
) -> w::RenderPipeline {
    let attrs = w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2,3=>Float32x3,4=>Float32x4,5=>Uint8x4,6=>Unorm8x4];
    let placement = w::vertex_attr_array![7=>Float32x4,8=>Float32x4,9=>Float32x4,10=>Uint32x4];
    let geo = [
        w::VertexBufferLayout {
            array_stride: 68,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &attrs,
        },
        w::VertexBufferLayout {
            array_stride: 64,
            step_mode: w::VertexStepMode::Instance,
            attributes: &placement,
        },
    ];
    let pass = draw.pass;
    let color = Some(w::ColorTargetState {
        format: if pass == 6 {
            crate::renderer::COLOR
        } else {
            HDR
        },
        blend: (pass == 3).then_some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        write_mask: if draw.fs == "cutout" {
            w::ColorWrites::empty()
        } else {
            w::ColorWrites::ALL
        },
    });
    let targets = vec![
        color;
        match pass {
            0 => 0,
            2 | 7 => 2,
            _ => 1,
        }
    ];
    d.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some(draw.fs),
        layout: None,
        vertex: w::VertexState {
            module,
            entry_point: Some(draw.vs),
            buffers: if draw.count != 0 {
                &[]
            } else if draw.vs.starts_with("world_") {
                &geo
            } else {
                &geo[..1]
            },
            compilation_options: Default::default(),
        },
        fragment: Some(w::FragmentState {
            module,
            entry_point: Some(draw.fs),
            targets: &targets,
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: (pass <= 2 || pass == 7).then_some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: draw.count == 0 && draw.fs != "scene_fs",
            depth_compare: if draw.fs == "transfer_fs" {
                w::CompareFunction::Always
            } else if draw.fs == "scene_fs" {
                w::CompareFunction::Equal
            } else {
                w::CompareFunction::LessEqual
            },
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache,
    })
}
struct MeshData {
    vertices: Vec<u8>,
    elements: Vec<u8>,
    required_slots: Option<usize>,
}
impl MeshData {
    fn read(dir: &Path) -> Result<Self> {
        let vertices = std::fs::read(recipe::asset(dir, "vertices.bin")?)?;
        let elements = std::fs::read(recipe::asset(dir, "indices.bin")?)?;
        Self::validate(vertices, elements, 0)
    }
    fn validate(vertices: Vec<u8>, elements: Vec<u8>, base: usize) -> Result<Self> {
        ensure!(
            !vertices.is_empty()
                && !elements.is_empty()
                && vertices.len() % 68 == 0
                && elements.len() % 12 == 0,
            "malformed geometry"
        );
        let count = vertices.len() / 68;
        ensure!(
            elements
                .as_chunks::<4>()
                .0
                .iter()
                .all(|i| (base..base + count).contains(&(u32::from_le_bytes(*i) as usize))),
            "index exceeds vertex count"
        );
        ensure!(
            vertices.as_chunks::<68>().0.iter().all(|v| v[..60]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|x| f32::from_le_bytes(*x).is_finite())
                && v[60..64]
                    .iter()
                    .all(|&b| usize::from(b) < gw_spatial::cinema::BONES)
                && v[64..].iter().map(|w| u16::from(*w)).sum::<u16>() == 255),
            "invalid joint indices or weights"
        );
        let required_slots = vertices
            .as_chunks::<68>()
            .0
            .iter()
            .try_fold(0usize, |max, v| {
                let id = f32::from_le_bytes(v[44..48].try_into().unwrap());
                (id.fract() == 0. && (0.0..256.).contains(&id)).then(|| max.max(id as usize + 1))
            });
        Ok(Self {
            vertices,
            elements,
            required_slots,
        })
    }
}
fn check_slots(required: Option<usize>, plan: &Plan) -> Result<()> {
    if !plan.materials.is_empty() {
        let slots = required.context("mesh has invalid material IDs")?;
        ensure!(
            slots <= plan.materials.len(),
            "mesh needs {slots} slots but package has {}",
            plan.materials.len()
        );
    }
    Ok(())
}
#[derive(Clone)]
struct Geometry {
    vertex: w::Buffer,
    index: w::Buffer,
    required_slots: Option<usize>,
}
pub struct Scene {
    device: w::Device,
    queue: w::Queue,
    extent: w::Extent3d,
    revision: std::sync::Arc<std::sync::atomic::AtomicU64>,
    uniform: w::Buffer,
    geometry: Geometry,
    indices: u32,
    district: Option<district::Gpu>,
    draws: Vec<(Draw, w::RenderPipeline, [Option<w::BindGroup>; 2])>,
    shadow: w::TextureView,
    mirror: w::TextureView,
    ref_depth: w::TextureView,
    depth: w::TextureView,
    hdr: w::TextureView,
    velocity: w::TextureView,
    history: [w::TextureView; 2],
    glare: w::TextureView,
    opaque: Option<[w::TextureView; 2]>,
    phase: usize,
}
impl Scene {
    pub fn new(
        renderer: &crate::renderer::Renderer,
        cache: &mut PipelineCache,
        plan: &Plan,
        dir: &Path,
    ) -> Result<Self> {
        Self::upload(renderer, cache, plan, dir, MeshData::read(dir)?)
    }
    /// Runtime equivalent of the cooked file path. Keep the same validation
    /// and vertex ABI for generated meshes, characters and archived atlases.
    pub fn from_buffers(
        renderer: &crate::renderer::Renderer,
        cache: &mut PipelineCache,
        plan: &Plan,
        dir: &Path,
        vertices: Vec<u8>,
        indices: Vec<u8>,
    ) -> Result<Self> {
        Self::upload(
            renderer,
            cache,
            plan,
            dir,
            MeshData::validate(vertices, indices, 0)?,
        )
    }
    fn upload(
        renderer: &crate::renderer::Renderer,
        cache: &mut PipelineCache,
        plan: &Plan,
        dir: &Path,
        mesh: MeshData,
    ) -> Result<Self> {
        let d = renderer.device();
        let MeshData {
            vertices,
            elements,
            required_slots,
        } = mesh;
        ensure!(
            vertices.len().max(elements.len()) as u64 <= d.limits().max_buffer_size,
            "geometry exceeds GPU buffer limits"
        );
        let vertex = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("cinema vertices"),
            contents: &vertices,
            usage: w::BufferUsages::VERTEX | w::BufferUsages::COPY_SRC | w::BufferUsages::COPY_DST,
        });
        let index = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("cinema indices"),
            contents: &elements,
            usage: w::BufferUsages::INDEX | w::BufferUsages::COPY_SRC | w::BufferUsages::COPY_DST,
        });
        Self::bind(
            d,
            renderer.queue(),
            renderer.extent(),
            Geometry {
                vertex,
                index,
                required_slots,
            },
            cache,
            plan,
            dir,
        )
    }
    /// Keep immutable characters and scenery on the GPU when the active
    /// props change. Grow by GPU copy only when existing storage is too small.
    pub fn replace_tail(
        &mut self,
        plan: &Plan,
        base: [u32; 2],
        vertices: Vec<u8>,
        indices: Vec<u8>,
    ) -> Result<()> {
        let [v, i] = [u64::from(base[0]) * 68, u64::from(base[1]) * 4];
        let g = &self.geometry;
        ensure!(
            plan.instanced
                && self.district.is_some()
                && v <= g.vertex.size()
                && i <= g.index.size()
                && base[1] % 3 == 0,
            "invalid resident geometry"
        );
        if vertices.is_empty() && indices.is_empty() {
            self.indices = base[1];
            return Ok(());
        }
        let m = MeshData::validate(vertices, indices, base[0] as usize)?;
        check_slots(m.required_slots, plan)?;
        let limit = self.device.limits().max_buffer_size;
        for (buffer, offset, len) in [
            (&g.vertex, v, m.vertices.len()),
            (&g.index, i, m.elements.len()),
        ] {
            ensure!(
                buffer
                    .usage()
                    .contains(w::BufferUsages::COPY_SRC | w::BufferUsages::COPY_DST)
                    && offset + len as u64 <= limit,
                "unsupported dynamic atlas or size"
            );
        }
        let update = |buffer: &mut w::Buffer, offset: u64, data: &[u8]| {
            let need = offset + data.len() as u64;
            if need > buffer.size() {
                let dst = self.device.create_buffer(&w::BufferDescriptor {
                    label: Some("Cinema dynamic atlas"),
                    size: need,
                    usage: buffer.usage(),
                    mapped_at_creation: false,
                });
                if offset > 0 {
                    let mut enc = self.device.create_command_encoder(&Default::default());
                    enc.copy_buffer_to_buffer(buffer, 0, &dst, 0, offset);
                    self.queue.submit([enc.finish()]);
                }
                *buffer = dst;
            }
            self.queue.write_buffer(buffer, offset, data);
        };
        update(&mut self.geometry.vertex, v, &m.vertices);
        update(&mut self.geometry.index, i, &m.elements);
        self.indices = base[1] + (m.elements.len() / 4) as u32;
        self.geometry.required_slots = self
            .geometry
            .required_slots
            .zip(m.required_slots)
            .map(|(a, b)| a.max(b));
        Ok(())
    }
    fn bind(
        d: &w::Device,
        q: &w::Queue,
        extent: w::Extent3d,
        geometry: Geometry,
        cache: &PipelineCache,
        plan: &Plan,
        dir: &Path,
    ) -> Result<Self> {
        let w::Extent3d {
            width: w,
            height: h,
            ..
        } = extent;
        ensure!(w >= 8 && h >= 8, "invalid dimensions");
        let uniform_size = gw_spatial::cinema::FLOATS as u64 * 4;
        check_slots(geometry.required_slots, plan)?;
        let indices = (geometry.index.size() / 4).try_into()?;
        let uniform = d.create_buffer(&w::BufferDescriptor {
            label: None,
            size: uniform_size,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let maps = plan
            .maps
            .iter()
            .map(|(name, srgb)| -> Result<_> {
                let path = recipe::asset(dir, name)?;
                let img = image::open(&path)
                    .with_context(|| format!("decode {name}"))?
                    .to_rgba8();
                ensure!(
                    img.width().max(img.height()) <= d.limits().max_texture_dimension_2d,
                    "image {name} exceeds device limits"
                );
                let format = if *srgb {
                    w::TextureFormat::Rgba8UnormSrgb
                } else {
                    w::TextureFormat::Rgba8Unorm
                };
                Ok(d.create_texture_with_data(
                    q,
                    &w::TextureDescriptor {
                        label: Some(name),
                        size: size(img.width(), img.height()),
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: w::TextureDimension::D2,
                        format,
                        usage: w::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    w::util::TextureDataOrder::default(),
                    img.as_raw(),
                )
                .create_view(&Default::default()))
            })
            .collect::<Result<Vec<_>>>()?;
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let comparison = d.create_sampler(&w::SamplerDescriptor {
            compare: Some(w::CompareFunction::LessEqual),
            ..Default::default()
        });
        let (n, k) = if plan.economy { (768, 4) } else { (1536, 2) };
        let scale = plan.scale;
        ensure!((0.25..=1.).contains(&scale), "invalid shading scale");
        let district = plan.instanced.then(|| district::Gpu::new(d));
        let internal = size((w as f32 * scale) as u32, (h as f32 * scale) as u32);
        let shadow = tex(d, DEPTH, size(n, n));
        let mirror = tex(d, HDR, size(w / k, h / k));
        let ref_depth = tex(d, DEPTH, size(w / k, h / k));
        let depth = tex(d, DEPTH, internal);
        let hdr = tex(d, HDR, internal);
        let velocity = tex(d, HDR, internal);
        let resolved = if plan.compact_history {
            internal
        } else {
            size(w, h)
        };
        let history = [tex(d, HDR, resolved), tex(d, HDR, resolved)];
        let glare = tex(d, HDR, size(resolved.width / 4, resolved.height / 4));
        let opaque = plan
            .draws
            .iter()
            .any(|d| d.pass == 7)
            .then(|| [tex(d, HDR, internal), tex(d, HDR, internal)]);
        let mut draws = vec![];
        for (draw, p) in plan.draws.iter().zip(cache.warm(d, plan)?) {
            let groups = std::array::from_fn(|i| {
                if draw.slots.is_empty() {
                    return None;
                }
                let entries = draw
                    .slots
                    .iter()
                    .map(|&binding| {
                        let resource = match binding {
                            0 => uniform.as_entire_binding(),
                            1 => w::BindingResource::Sampler(&sampler),
                            23 => w::BindingResource::Sampler(&comparison),
                            24 => district.as_ref().unwrap().stage.as_entire_binding(),
                            25 => district.as_ref().unwrap().palettes.as_entire_binding(),
                            b => w::BindingResource::TextureView(match b {
                                2..=9 | 17..=20 => &maps[map_slot(b).unwrap()],
                                21 | 22 => &opaque.as_ref().unwrap()[(b - 21) as usize],
                                10 => &shadow,
                                11 => &mirror,
                                12 => &hdr,
                                13 => &velocity,
                                14 => &history[1 - i],
                                15 => &history[i],
                                16 => &glare,
                                _ => unreachable!(),
                            }),
                        };
                        w::BindGroupEntry { binding, resource }
                    })
                    .collect::<Vec<_>>();
                Some(d.create_bind_group(&w::BindGroupDescriptor {
                    label: Some(draw.fs),
                    layout: &p.get_bind_group_layout(0),
                    entries: &entries,
                }))
            });
            draws.push((draw.clone(), p, groups));
        }
        Ok(Self {
            device: d.clone(),
            queue: q.clone(),
            extent,
            revision: Default::default(),
            uniform,
            geometry,
            indices,
            district,
            draws,
            shadow,
            mirror,
            ref_depth,
            depth,
            hdr,
            velocity,
            history,
            glare,
            opaque,
            phase: 0,
        })
    }
    pub fn encode(
        &mut self,
        q: &w::Queue,
        enc: &mut w::CommandEncoder,
        output: &w::TextureView,
        params: &[f32],
        queries: Option<&w::QuerySet>,
    ) {
        let bytes = bytemuck::cast_slice(params);
        assert_eq!(bytes.len() as u64, self.uniform.size());
        q.write_buffer(&self.uniform, 0, bytes);
        if let Some(d) = &self.district {
            d.cull(q, enc, params);
        }
        for i in [0, 1, 2, 7, 3, 4, 5, 6] {
            if i == 7 && self.opaque.is_none() {
                continue;
            }
            let label = if i == 7 { "refraction" } else { PASSES[i] };
            let mut colors = vec![];
            for view in match i {
                0 => vec![],
                1 => vec![&self.mirror],
                2 if self.opaque.is_some() => self.opaque.as_ref().unwrap().iter().collect(),
                2 | 7 => vec![&self.hdr, &self.velocity],
                3 => vec![&self.hdr],
                4 => vec![&self.history[self.phase]],
                5 => vec![&self.glare],
                _ => vec![output],
            } {
                colors.push(Some(w::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: w::Operations {
                        load: if i == 3 {
                            w::LoadOp::Load
                        } else {
                            w::LoadOp::Clear(w::Color::TRANSPARENT)
                        },
                        store: w::StoreOp::Store,
                    },
                }));
            }
            let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &colors,
                depth_stencil_attachment: [&self.shadow, &self.ref_depth, &self.depth]
                    .get(if i == 7 { 2 } else { i })
                    .map(|view| w::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(w::Operations {
                            load: if i == 7 {
                                w::LoadOp::Load
                            } else {
                                w::LoadOp::Clear(1.)
                            },
                            store: w::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                timestamp_writes: queries.map(|query_set| w::RenderPassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: (i != 7).then_some(i as u32 * 2),
                    end_of_pass_write_index: if i == 7 {
                        Some(5)
                    } else if i == 2 && self.opaque.is_some() {
                        None
                    } else {
                        Some(i as u32 * 2 + 1)
                    },
                }),
                occlusion_query_set: None,
            });
            for (draw, p, groups) in &self.draws {
                if draw.pass != i {
                    continue;
                }
                pass.set_pipeline(p);
                if let Some(group) = &groups[self.phase] {
                    pass.set_bind_group(0, group, &[]);
                }
                if draw.count == 0 {
                    pass.set_vertex_buffer(0, self.geometry.vertex.slice(..));
                    pass.set_index_buffer(self.geometry.index.slice(..), w::IndexFormat::Uint32);
                    if let Some(d) = &self.district {
                        d.draw(&mut pass, i.min(2));
                    } else {
                        pass.draw_indexed(0..self.indices, 0, 0..1);
                    }
                } else {
                    pass.draw(0..draw.count, 0..1);
                }
            }
        }
        self.phase = 1 - self.phase;
    }
}
