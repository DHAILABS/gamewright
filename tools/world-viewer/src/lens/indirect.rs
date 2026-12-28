//! Optional reduced-resolution screen-space diffuse interreflection.
use super::{pipeline, shader, uniform, view};
use wgpu as w;

/// Divide both frame dimensions by this factor for indirect lighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndirectResolution {
    Half = 2,
    Quarter = 4,
}

#[derive(Clone, Copy, Debug)]
pub struct Indirect {
    pub resolution: IndirectResolution,
    /// Maximum separation in metres. Positive values are capped at 16 m.
    pub radius: f32,
    /// Diffuse gain, clamped to 0..=2. Zero bypasses the effect.
    pub strength: f32,
    /// Limit the brightest channel of each HDR sample, preserving hue.
    pub max_radiance: f32,
}
impl Default for Indirect {
    fn default() -> Self {
        Self {
            resolution: IndirectResolution::Half,
            radius: 3.,
            strength: 0.65,
            max_radiance: 4.,
        }
    }
}
impl Indirect {
    pub(super) fn settings(self) -> Option<[f32; 4]> {
        let values = [self.radius, self.strength, self.max_radiance];
        values.iter().all(|v| v.is_finite() && *v > 0.).then(|| {
            [
                self.radius.clamp(0.05, 16.),
                self.strength.min(2.),
                self.max_radiance.min(64.),
                self.resolution as u32 as f32,
            ]
        })
    }
}

pub(super) struct Targets {
    size: w::Extent3d,
    pub geometry: w::TextureView,
    pub radiance: w::TextureView,
    scratch: w::TextureView,
}

pub(super) struct Pass {
    pub targets: Targets,
    horizontal: w::RenderPipeline,
    vertical: w::RenderPipeline,
    surfaces: w::RenderPipeline,
    gather: w::RenderPipeline,
    pub resolve: w::RenderPipeline,
}

impl Targets {
    pub fn size(size: w::Extent3d, stride: u32) -> w::Extent3d {
        w::Extent3d {
            width: size.width.div_ceil(stride),
            height: size.height.div_ceil(stride),
            ..size
        }
    }

    fn new(d: &w::Device, size: w::Extent3d) -> Self {
        let texture = |label| {
            d.create_texture(&w::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: crate::post::HDR,
                usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default())
        };
        Self {
            size,
            geometry: texture("Indirect normals and depth"),
            radiance: texture("Indirect radiance"),
            scratch: texture("Indirect spatial filter"),
        }
    }
}

impl Pass {
    pub fn new(d: &w::Device, size: w::Extent3d) -> Self {
        let shader = shader(d, include_str!("indirect.wgsl"));
        let target = Some(crate::post::HDR.into());
        Self {
            targets: Targets::new(d, size),
            horizontal: pipeline(d, &shader, "smooth_x", std::slice::from_ref(&target)),
            vertical: pipeline(d, &shader, "smooth_y", std::slice::from_ref(&target)),
            surfaces: pipeline(d, &shader, "surfaces", std::slice::from_ref(&target)),
            gather: pipeline(d, &shader, "gather", std::slice::from_ref(&target)),
            resolve: pipeline(d, &shader, "lit_lens", &[target.clone(), target]),
        }
    }

    pub fn encode(
        &mut self,
        size: w::Extent3d,
        device: &w::Device,
        encoder: &mut w::CommandEncoder,
        params: &w::Buffer,
        source: &w::TextureView,
        depth: &w::TextureView,
    ) {
        if self.targets.size != size {
            self.targets = Targets::new(device, size);
        }
        let targets = &self.targets;
        let mut draw = |label, pipe: &w::RenderPipeline, output, entries: &[w::BindGroupEntry]| {
            let group = device.create_bind_group(&w::BindGroupDescriptor {
                label: Some(label),
                layout: &pipe.get_bind_group_layout(0),
                entries,
            });
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: output,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        };
        draw(
            "Indirect surface reconstruction",
            &self.surfaces,
            &targets.geometry,
            &[uniform(params), view(2, depth)],
        );
        draw(
            "Indirect light gather",
            &self.gather,
            &targets.radiance,
            &[uniform(params), view(1, source), view(6, &targets.geometry)],
        );

        for (pipe, src, dst) in [
            (&self.horizontal, &targets.radiance, &targets.scratch),
            (&self.vertical, &targets.scratch, &targets.radiance),
        ] {
            draw(
                "Indirect spatial filter",
                pipe,
                dst,
                &[view(6, &targets.geometry), view(7, src)],
            );
        }
    }
}
