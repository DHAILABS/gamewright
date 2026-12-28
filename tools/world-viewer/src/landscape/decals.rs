//! Scene-local named RGBA decals. Rebind only on load or explicit replacement.
use super::*;
use crate::vfx::{
    decal::{ImageKind, Images},
    Effect,
};

pub(super) struct Textures {
    color: w::TextureView,
    data: w::TextureView,
}
impl Textures {
    pub fn new(r: &Renderer, color: &[Picture<'_>], data: &[Picture<'_>]) -> Self {
        Self {
            color: upload(r, color, ImageKind::Color),
            data: upload(r, data, ImageKind::Data),
        }
    }
}

pub(super) struct Bindings {
    pub machines: w::TextureView,
    pub compact: bool,
    pub colour: colour::GroundColour,
    pub camera: w::Buffer,
    pub shadow: w::TextureView,
    pub sampler: w::Sampler,
    pub textures: w::TextureView,
    pub repeat: w::Sampler,
    pub lamp_sampled: Vec<w::TextureView>,
    pub light_cells_view: w::TextureView,
    pub far_sampled: w::TextureView,
    pub baked: Option<w::TextureView>,
    pub terrain_light: Option<w::TextureView>,
    pub decal_sampler: w::Sampler,
}
impl Bindings {
    /// The one group of the programs in marks.rs.
    pub fn marks(&self, d: &w::Device, layout: &w::BindGroupLayout, images: &Textures) -> w::BindGroup {
        let entry = |binding, resource| w::BindGroupEntry { binding, resource };
        d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("marks"),
            layout,
            entries: &[
                machines::entry(&self.machines),
                entry(0, self.camera.as_entire_binding()),
                entry(3, w::BindingResource::TextureView(&self.textures)),
                entry(4, w::BindingResource::Sampler(&self.repeat)),
                entry(11, w::BindingResource::TextureView(&images.color)),
                entry(12, w::BindingResource::Sampler(&self.decal_sampler)),
                entry(14, w::BindingResource::TextureView(self.baked.as_ref().unwrap_or(&self.far_sampled))),
                entry(21, self.colour.data.as_entire_binding()),
            ],
        })
    }
    pub fn bind(
        &self,
        d: &w::Device,
        pipeline: &w::RenderPipeline,
        count: usize,
        images: &Textures,
    ) -> w::BindGroup {
        let entries = [
            w::BindGroupEntry {
                binding: 0,
                resource: self.camera.as_entire_binding(),
            },
            w::BindGroupEntry {
                binding: 1,
                resource: w::BindingResource::TextureView(&self.shadow),
            },
            w::BindGroupEntry {
                binding: 2,
                resource: w::BindingResource::Sampler(&self.sampler),
            },
            w::BindGroupEntry {
                binding: 3,
                resource: w::BindingResource::TextureView(&self.textures),
            },
            w::BindGroupEntry {
                binding: 4,
                resource: w::BindingResource::Sampler(&self.repeat),
            },
            w::BindGroupEntry {
                binding: 7,
                resource: w::BindingResource::TextureView(&self.lamp_sampled[0]),
            },
            w::BindGroupEntry {
                binding: 8,
                resource: w::BindingResource::TextureView(&self.lamp_sampled[1]),
            },
            w::BindGroupEntry {
                binding: 9,
                resource: w::BindingResource::TextureView(&self.light_cells_view),
            },
            w::BindGroupEntry {
                binding: 10,
                resource: w::BindingResource::TextureView(&self.far_sampled),
            },
            w::BindGroupEntry {
                binding: 11,
                resource: w::BindingResource::TextureView(&images.color),
            },
            w::BindGroupEntry {
                binding: 12,
                resource: w::BindingResource::Sampler(&self.decal_sampler),
            },
            w::BindGroupEntry {
                binding: 13,
                resource: w::BindingResource::TextureView(&self.shadow),
            },
            w::BindGroupEntry {
                binding: 14,
                resource: w::BindingResource::TextureView(self.baked.as_ref().unwrap_or(&self.far_sampled)),
            },
            w::BindGroupEntry {
                binding: 15,
                resource: w::BindingResource::TextureView(&images.data),
            },
        ];
        let mut used: Vec<_> = match count {
            1 | 8 => entries[..1].to_vec(),
            // Compact models read the near sun map and the baked light.
            7 => [&entries[..3], &entries[12..13]].concat(),
            // Sky and effects share the baked light at binding 14.
            2 => [&entries[..1], &entries[12..13]].concat(),
            // Distant grid needs only camera, clamp sampler and air quads
            // plus the ground resources below. No panorama or material set.
            6 => vec![entries[0].clone(),entries[10].clone(),entries[12].clone()],
            5 if self.compact => [&entries[..5], &entries[12..13]].concat(),
            // Predicted zone depth samples the very same height layers.
            4 => vec![entries[0].clone(),entries[3].clone(),entries[4].clone(),
                w::BindGroupEntry {binding:21,resource:self.colour.data.as_entire_binding()}],
            3 => [&entries[..3], &entries[5..]].concat(),
            _ => entries.to_vec(),
        };
        if matches!(count, 3 | 7 | 8) { used.push(machines::entry(&self.machines)); }
        if count == 5 || count == 6 {
            let features = ground_shader::active();
            used.extend([
                w::BindGroupEntry {
                    binding: 20,
                    resource: w::BindingResource::TextureView(&self.colour.view),
                },
                w::BindGroupEntry {
                    binding: 21,
                    resource: self.colour.data.as_entire_binding(),
                },
            ]);
            if features.sampler() {
                used.push(w::BindGroupEntry {
                    binding: 22,
                    resource: w::BindingResource::Sampler(&self.colour.sampler),
                });
            } else if self.compact {
                // Full terrain already uses the decal sampler for stamps.
                used.push(entries[10].clone());
            }
            if features.far() && !self.compact {
                used.push(w::BindGroupEntry {
                    binding: 24,
                    resource: w::BindingResource::TextureView(self.terrain_light.as_ref().unwrap_or(&self.colour.view)),
                });
            }
            if count==5 && features.contact() {
                used.push(w::BindGroupEntry {
                    binding: 23,
                    resource: w::BindingResource::TextureView(&self.colour.contact_view),
                });
            }
        }
        d.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &used,
        })
    }
}

pub(super) type Picture<'a> = (&'a str, &'a [u8], u32, u32);

pub(crate) fn image_ids(pictures: &[Picture<'_>], data: &[Picture<'_>]) -> anyhow::Result<Images> {
    use anyhow::ensure;

    let mut ids = Images::new();
    for (kind, pictures) in [(ImageKind::Color, pictures), (ImageKind::Data, data)] {
        for (i, &(id, bytes, w, h)) in pictures.iter().enumerate() {
            ensure!(
                !id.trim().is_empty() && ids.insert(id.to_owned(), (kind, i as u32)).is_none(),
                "empty or duplicate decal image id {id:?}"
            );
            ensure!(
                w == h && matches!(w, 512 | 1024) && bytes.len() == (w * h * 4) as usize,
                "decal image {id:?} must be square 512 or 1024 RGBA8"
            );
        }
    }
    Ok(ids)
}

impl Landscape {
    /// Replace this landscape's image set. Inputs are top-down straight sRGB RGBA8.
    /// IDs are resolved by name, independent of array order, even for active casts.
    pub fn decal_images(&mut self, r: &Renderer, pictures: &[Picture<'_>]) -> anyhow::Result<()> {
        self.decal_textures(r, pictures, &[])
    }
    /// Replace the full set. Albedo and emission use straight sRGB RGBA8.
    /// Tangent normals and packed ORM use linear RGBA8, ignoring alpha.
    pub fn decal_textures(
        &mut self,
        r: &Renderer,
        pictures: &[Picture<'_>],
        data: &[Picture<'_>],
    ) -> anyhow::Result<()> {
        use anyhow::ensure;
        let d = r.device();
        ensure!(
            pictures.len().max(data.len()) <= d.limits().max_texture_array_layers as usize,
            "too many decal images"
        );
        let ids = image_ids(pictures, data)?;
        let Some(full) = &mut self.full else {
            let atlas = cue_atlas(r, pictures);
            self.compact
                .as_mut()
                .unwrap()
                .set_decals(r, &self.camera, atlas);
            self.decal_ids = ids;
            return Ok(());
        };
        full.decal_views = Textures::new(r, pictures, data);
        self.rebind_surfaces(d);
        self.decal_ids = ids;
        Ok(())
    }
    pub(super) fn rebind_surfaces(&mut self, d: &w::Device) {
        let Some(full) = self.full.as_deref_mut() else { return };
        let bind = |p, count| full.bindings.bind(d, p, count, &full.decal_views);
        full.sky_group = bind(&full.sky, 2);
        full.effect_cam_group = bind(&full.effect_alpha, 2);
        full.ground.take();
        full.ground_cut.take();
        if let Some((p,g)) = &mut full.zone_pipeline { *g=bind(p,5); }
        full.zone_cut.take();
        if let Some((p,g,_)) = &mut full.zone_land { *g=bind(p,5); }
        if let Some((p,g)) = &mut full.zone_far { *g=bind(p,6); }
        if let Some((p,g)) = &mut full.zone_depth { *g=bind(p,4); }
        full.props_group = bind(&full.props, if full.bindings.compact { 7 } else { 3 });
        full.painted_group = bind(&full.painted, 3);
        if let Some(m) = &mut full.marks {
            m.group = full.bindings.marks(d, &m.programs.layout, &full.decal_views);
        }
    }
    /// Parse a recipe against the currently installed images.
    pub fn parse_effect(&self, json: &str) -> anyhow::Result<Effect> {
        Effect::parse_registered(json, &self.decal_ids)
    }
}

// Premultiply in linear light before any resampling. Keep the whole mip chain
// in linear light until encoding each level for the GPU's sRGB sampler.
fn linear(rgba: &[u8]) -> Vec<glam::Vec4> {
    let lut: [f32; 256] = std::array::from_fn(|i| {
        let v = i as f32 / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    rgba.chunks_exact(4)
        .map(|p| {
            glam::vec4(
                lut[p[0] as usize],
                lut[p[1] as usize],
                lut[p[2] as usize],
                1.,
            ) * (p[3] as f32 / 255.)
        })
        .collect()
}
fn halve(pixels: &mut Vec<glam::Vec4>, side: usize) {
    for y in 0..side / 2 {
        for x in 0..side / 2 {
            let i = 2 * (y * side + x);
            pixels[y * (side / 2) + x] =
                (pixels[i] + pixels[i + 1] + pixels[i + side] + pixels[i + side + 1]) * 0.25;
        }
    }
    pixels.truncate(side * side / 4);
}
fn upload(r: &Renderer, pictures: &[Picture<'_>], kind: ImageKind) -> w::TextureView {
    upload_limited(r, pictures, kind, 1024)
}
pub(super) fn cue_atlas(r: &Renderer, pictures: &[Picture<'_>]) -> w::TextureView {
    // Keep every registered ID. Bound even the 256-layer case to ~5.34 MiB.
    let limit = match pictures.len() {
        0..=64 => 128,
        65..=256 => 64,
        _ => 32,
    };
    upload_limited(r, pictures, ImageKind::Color, limit)
}
fn upload_limited(
    r: &Renderer,
    pictures: &[Picture<'_>],
    kind: ImageKind,
    limit: u32,
) -> w::TextureView {
    let edge = pictures.iter().map(|p| p.2).max().unwrap_or(1).min(limit);
    let tex = r.device().create_texture(&w::TextureDescriptor {
        label: Some("painted decals"),
        size: w::Extent3d {
            width: edge,
            height: edge,
            depth_or_array_layers: crate::materials::array_layers(
                pictures.len().max(1) as u32,
                edge,
                edge,
                r.info.backend == w::Backend::Gl,
            ),
        },
        mip_level_count: edge.ilog2() + 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: match kind {
            ImageKind::Color => w::TextureFormat::Rgba8UnormSrgb,
            ImageKind::Data => w::TextureFormat::Rgba8Unorm,
        },
        usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    static ENCODE: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
        (0..=65535)
            .map(|i| {
                let v = i as f32 / 65535.;
                let s = if v <= 0.0031308 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                };
                (s * 255.).round() as u8
            })
            .collect()
    });
    for (layer, &(_, rgba, width, _)) in pictures.iter().enumerate() {
        let mut pixels = match kind {
            ImageKind::Color => linear(rgba),
            ImageKind::Data => rgba
                .chunks_exact(4)
                .map(|p| glam::vec4(p[0] as f32, p[1] as f32, p[2] as f32, 255.) / 255.)
                .collect(),
        };
        let mut source = width;
        while source > edge {
            halve(&mut pixels, source as usize);
            source /= 2;
        }
        let mut bytes = Vec::with_capacity((edge * edge * 4) as usize);
        for mip_level in 0..=edge.ilog2() {
            let side = edge >> mip_level;
            bytes.clear();
            let size = side.min(width) as usize;
            let repeat = side as usize / size;
            for row in pixels.chunks_exact(size) {
                for _ in 0..repeat {
                    for p in row {
                        let pixel = if kind == ImageKind::Color {
                            let c = (*p * 65535.).round().as_uvec4();
                            [
                                ENCODE[c.x as usize],
                                ENCODE[c.y as usize],
                                ENCODE[c.z as usize],
                                (p.w * 255.).round() as u8,
                            ]
                        } else {
                            (*p * 255.).round().as_uvec4().to_array().map(|c| c as u8)
                        };
                        for _ in 0..repeat {
                            bytes.extend_from_slice(&pixel);
                        }
                    }
                }
            }
            r.queue().write_texture(
                w::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level,
                    origin: w::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: w::TextureAspect::All,
                },
                &bytes,
                w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(side * 4),
                    rows_per_image: Some(side),
                },
                w::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
            );
            if side <= width && side > 1 {
                halve(&mut pixels, side as usize);
            }
        }
    }
    tex.create_view(&w::TextureViewDescriptor {
        dimension: Some(w::TextureViewDimension::D2Array),
        ..Default::default()
    })
}
