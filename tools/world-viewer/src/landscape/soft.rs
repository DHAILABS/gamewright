//! Broad additive particles share a half-size target. Alpha layers stay
//! in order in the scene. The remaining additive draws commute with these.
use super::{DEPTH, Full, Mat4, Renderer, Vec3, w};
use crate::post::HDR;

pub(super) struct Pass {
    size: w::Extent3d,
    light: w::TextureView,
    depth: w::TextureView,
    start: w::RenderPipeline,
    combine: w::RenderPipeline,
}

impl Pass {
    fn targets(d: &w::Device, size: w::Extent3d) -> (w::TextureView, w::TextureView) {
        let half = w::Extent3d {
            width: size.width.div_ceil(2),
            height: size.height.div_ceil(2),
            ..size
        };
        let target = |format| d.create_texture(&w::TextureDescriptor {
            label: Some("soft particles"),
            size: half,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }).create_view(&Default::default());
        (target(HDR), target(DEPTH))
    }

    fn new(d: &w::Device, size: w::Extent3d) -> Self {
        let (light, depth) = Self::targets(d, size);
        let shader = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("soft particles"),
            source: w::ShaderSource::Wgsl(include_str!("soft.wgsl").into()),
        });
        let pipe = |entry: &'static str, start: bool| d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some(entry),
            layout: None,
            vertex: w::VertexState {
                module: &shader, entry_point: Some("vs"),
                compilation_options: Default::default(), buffers: &[],
            },
            fragment: Some(w::FragmentState {
                module: &shader, entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(w::ColorTargetState {
                    format: HDR,
                    blend: (!start).then_some(w::BlendState {
                        color: w::BlendComponent {
                            src_factor: w::BlendFactor::One, dst_factor: w::BlendFactor::One,
                            operation: w::BlendOperation::Add,
                        },
                        alpha: w::BlendComponent::REPLACE,
                    }),
                    write_mask: w::ColorWrites::COLOR,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: start.then_some(w::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: true,
                depth_compare: w::CompareFunction::Always,
                stencil: Default::default(), bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None, cache: None,
        });
        Self { size, light, depth,
            start: pipe("start", true), combine: pipe("combine", false) }
    }
}

pub(crate) struct Frame<'a> {
    full: &'a Full,
    buffer: &'a w::Buffer,
    rows: std::ops::Range<u32>,
    rect: [u32; 4],
}

impl<'a> Frame<'a> {
    pub(super) fn region(particles: &[[[f32; 4]; 4]], vp: Mat4, size: w::Extent3d) -> Option<[u32; 4]> {
        if particles.is_empty() { return None; }
        // Only composite the rectangle occupied by these camera-facing discs.
        let screen = glam::Vec2::new(size.width as f32, size.height as f32);
        let mut lo = screen;
        let mut hi = glam::Vec2::ZERO;
        let scale = glam::Vec2::new(vp.row(0).truncate().length(), vp.row(1).truncate().length());
        let mut area = 0.;
        for [p, x, ..] in particles {
            let at = vp * Vec3::from_slice(p).extend(1.);
            if at.w <= 0. { continue; }
            let centre = glam::Vec2::new(at.x, -at.y) / at.w;
            let radius = scale * (Vec3::from_slice(x).length() / at.w);
            let a = ((centre - radius + 1.) * 0.5 * screen).max(glam::Vec2::ZERO);
            let b = ((centre + radius + 1.) * 0.5 * screen).min(screen);
            if b.x <= a.x || b.y <= a.y { continue; }
            area += (b.x - a.x) * (b.y - a.y);
            lo = lo.min(a);
            hi = hi.max(b);
        }
        // Sparse glows across the screen should not incur a full-screen
        // composite. The benefit is in overlapping layers of steam and light.
        if area <= (hi.x - lo.x) * (hi.y - lo.y) { return None; }
        let lo = (lo - 2.).max(glam::Vec2::ZERO).as_uvec2();
        let hi = (hi + 2.).ceil().min(screen).as_uvec2();
        if hi.x <= lo.x || hi.y <= lo.y { return None; }
        Some([lo.x, lo.y, hi.x - lo.x, hi.y - lo.y])
    }

    pub(super) fn new(full: &'a Full, buffer: &'a w::Buffer, first: u32, count: usize, rect: [u32; 4]) -> Self {
        Self { full, buffer, rows: first..first + count as u32, rect }
    }

    pub(crate) fn encode(self, r: &Renderer, encoder: &mut w::CommandEncoder,
        depth: &w::TextureView, target: &w::TextureView) {
        let size = r.extent();
        let mut cache = self.full.soft.borrow_mut();
        let p = cache.get_or_insert_with(|| Pass::new(r.device(), size));
        if p.size != size {
            (p.light, p.depth) = Pass::targets(r.device(), size);
            p.size = size;
        }
        let group = |pipeline: &w::RenderPipeline, views: &[&w::TextureView]| {
            r.device().create_bind_group(&w::BindGroupDescriptor {
                label: Some("soft particle depths"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &views.iter().enumerate().map(|(i, v)| w::BindGroupEntry {
                    binding: i as u32, resource: w::BindingResource::TextureView(v),
                }).collect::<Vec<_>>(),
            })
        };
        let [x, y, width, height] = self.rect;
        {
            let depths = group(&p.start, &[depth]);
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("soft particles"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &p.light, resolve_target: None,
                    ops: w::Operations { load: w::LoadOp::Clear(w::Color::TRANSPARENT), store: w::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: &p.depth, stencil_ops: None,
                    depth_ops: Some(w::Operations { load: w::LoadOp::Clear(0.), store: w::StoreOp::Store }),
                }),
                ..Default::default()
            });
            pass.set_scissor_rect(x/2, y/2, (x+width).div_ceil(2)-x/2, (y+height).div_ceil(2)-y/2);
            pass.set_pipeline(&p.start);
            pass.set_bind_group(0, &depths, &[]);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.full.soft_add);
            pass.set_bind_group(0, &self.full.effect_cam_group, &[]);
            pass.set_bind_group(1, &self.full.effect_sheets_group, &[]);
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..6, self.rows);
        }
        let inputs = group(&p.combine, &[depth, &p.depth, &p.light]);
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("soft particle edges"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: target, resolve_target: None,
                ops: w::Operations { load: w::LoadOp::Load, store: w::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_scissor_rect(x, y, width, height);
        pass.set_pipeline(&p.combine);
        pass.set_bind_group(0, &inputs, &[]);
        pass.draw(0..3, 0..1);
    }
}
