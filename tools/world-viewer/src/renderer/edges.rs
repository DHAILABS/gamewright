//! Smooth edges in 3D scenes: a filter over the finished picture, or four
//! samples a pixel while it is drawn.
use super::*;
use w::util::DeviceExt;

/// How stairs along edges are smoothed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Edges {
    #[default]
    Off,
    /// Find edges in the finished picture and mix across them. It costs about
    /// the same in every scene and cannot bring back what is thinner than a pixel.
    Filter,
    /// Four samples a pixel. Cut-out surfaces get soft edges too. It costs more
    /// with more pixels and triangles.
    Samples,
}
impl Edges {
    /// GW_EDGES=off, filter or samples, for comparisons.
    pub(super) fn requested() -> Option<Self> {
        match std::env::var("GW_EDGES").as_deref() {
            Ok("off") => Some(Self::Off),
            Ok("filter") => Some(Self::Filter),
            Ok("samples") => Some(Self::Samples),
            _ => None,
        }
    }
}

/// The scene waits here for the filter if there is no post-processing.
pub(super) struct Pass {
    size: w::Extent3d,
    pipeline: w::RenderPipeline,
    parameters: w::Buffer,
    pub(super) scene: w::TextureView,
    group: w::BindGroup,
}
impl Pass {
    fn new(d: &w::Device, size: w::Extent3d) -> Self {
        let shader = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("edges"),
            source: w::ShaderSource::Wgsl(include_str!("../post.wgsl").into()),
        });
        let pipeline = d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("edges"),
            layout: None,
            vertex: w::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(w::FragmentState {
                module: &shader, entry_point: Some("fs_edges"), targets: &[Some(COLOR.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(), depth_stencil: None, multisample: Default::default(),
            multiview: None, cache: None,
        });
        // Exposure 1 and the filter on. The rest is not read.
        let mut values = [0_f32; crate::post::PARAM_FLOATS];
        (values[0], values[10]) = (1., 1.);
        let parameters = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("edges"), contents: bytemuck::cast_slice(&values), usage: w::BufferUsages::UNIFORM,
        });
        let (scene, group) = Self::target(d, size, &pipeline, &parameters);
        Self { size, pipeline, parameters, scene, group }
    }
    fn target(d: &w::Device, size: w::Extent3d, pipeline: &w::RenderPipeline, parameters: &w::Buffer) -> (w::TextureView, w::BindGroup) {
        let scene = d.create_texture(&w::TextureDescriptor {
            label: Some("unfiltered scene"), size, mip_level_count: 1, sample_count: 1,
            dimension: w::TextureDimension::D2, format: COLOR,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING, view_formats: &[],
        }).create_view(&Default::default());
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear, min_filter: w::FilterMode::Linear, ..Default::default()
        });
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("edges"), layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry { binding: 0, resource: parameters.as_entire_binding() },
                w::BindGroupEntry { binding: 1, resource: w::BindingResource::TextureView(&scene) },
                w::BindGroupEntry { binding: 2, resource: w::BindingResource::Sampler(&sampler) },
            ],
        });
        (scene, group)
    }
    pub(super) fn prepare(slot: &mut Option<Self>, d: &w::Device, size: w::Extent3d) {
        match slot {
            Some(p) if p.size != size => {
                (p.scene, p.group) = Self::target(d, size, &p.pipeline, &p.parameters);
                p.size = size;
            }
            Some(_) => {}
            None => *slot = Some(Self::new(d, size)),
        }
    }
    /// Write the filtered scene, then what is drawn over it.
    pub(super) fn encode(&self, encoder: &mut w::CommandEncoder, color: &w::TextureView, depth: &w::TextureView,
                         hud: Option<impl FnOnce(&mut w::RenderPass)>) {
        let over = |view, load| Some(w::RenderPassColorAttachment {
            view, resolve_target: None, ops: w::Operations { load, store: w::StoreOp::Store },
        });
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("edges"),
                color_attachments: &[over(color, w::LoadOp::Clear(w::Color::BLACK))],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some(hud) = hud {
            hud(&mut encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("hud"),
                color_attachments: &[over(color, w::LoadOp::Load)],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(w::Operations { load: w::LoadOp::Clear(1.), store: w::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dark below a line that rises one pixel in `run`, bright above it.
    fn filtered(run: u32) -> (image::RgbaImage, image::RgbaImage) {
        let mut r = Renderer::headless().unwrap();
        r.resize_frame(128, 96);
        let size = r.extent();
        let sky = [200, 210, 220, 255];
        let picture = image::RgbaImage::from_fn(size.width, size.height, |x, y| {
            image::Rgba(if y < 40 + x / run { sky } else { [20, 25, 18, 255] })
        });
        let source = r.device().create_texture_with_data(r.queue(), &w::TextureDescriptor {
            label: None, size, mip_level_count: 1, sample_count: 1, dimension: w::TextureDimension::D2,
            format: COLOR, usage: w::TextureUsages::TEXTURE_BINDING, view_formats: &[],
        }, Default::default(), &picture).create_view(&Default::default());
        let mut slot = None;
        Pass::prepare(&mut slot, r.device(), size);
        let mut pass = slot.unwrap();
        let sampler = r.device().create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear, min_filter: w::FilterMode::Linear, ..Default::default()
        });
        pass.group = r.device().create_bind_group(&w::BindGroupDescriptor {
            label: None, layout: &pass.pipeline.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry { binding: 0, resource: pass.parameters.as_entire_binding() },
                w::BindGroupEntry { binding: 1, resource: w::BindingResource::TextureView(&source) },
                w::BindGroupEntry { binding: 2, resource: w::BindingResource::Sampler(&sampler) },
            ],
        });
        let mut encoder = r.device().create_command_encoder(&Default::default());
        pass.encode(&mut encoder, &r.color, &r.depth, None::<fn(&mut w::RenderPass)>);
        r.submit(encoder.finish());
        (picture, r.readback().unwrap())
    }

    #[test]
    fn the_filter_smooths_a_slanted_edge_and_nothing_else() {
        for run in [1, 2, 6] {
            let (before, after) = filtered(run);
            let mut mixed = 0;
            for (x, y, p) in after.enumerate_pixels() {
                let was = before.get_pixel(x, y);
                let from_edge = (y as i32 - (40 + x / run) as i32).abs();
                if from_edge > 2 {
                    for c in 0..3 { assert!(p[c].abs_diff(was[c]) <= 1, "{run}: {x},{y} {was:?} became {p:?}"); }
                } else if p[0] > 30 && p[0] < 190 {
                    mixed += 1;
                }
            }
            // About one pixel a column for a steep line, half of them for a long step.
            assert!(mixed > 128 / 3, "{run}: {mixed}");
        }
    }

    #[test]
    fn a_scene_without_post_processing_passes_through_the_filter() {
        for compact in [false, true] {
            let mut r = if compact { Renderer::headless_compact() } else { Renderer::headless() }.unwrap();
            r.resize_frame(128, 96);
            r.set_edges(Edges::Filter);
            assert_eq!(r.edges(), Edges::Filter);
            let msaa = Multisample::configured(r.device(), r.extent(), false);
            r.paint_split(None, &msaa, w::Color { r: 0.2, g: 0.3, b: 0.4, a: 1. }, false, true, |_| {}, |_| {});
            let image = r.readback().unwrap();
            let first = *image.get_pixel(0, 0);
            assert!(image.pixels().all(|p| (0..3).all(|c| p[c].abs_diff(first[c]) <= 1)));
            assert!(first[2] > first[0] && first[0] > 100, "{first:?}");
            assert!(r.edge_pass.borrow().is_some());
            r.set_edges(Edges::Off);
            assert!(r.edge_pass.borrow().is_none());
        }
    }
}
