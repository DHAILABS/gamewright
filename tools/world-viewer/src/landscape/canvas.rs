//! The same batched 2D pass as the landscape HUD, without a terrain or 3D scene.
use super::{Stream, icon_group, icon_group_with, overview_bind, overview_group};
use crate::{
    glyphs::Atlas,
    overlay::Overlay,
    renderer::{COLOR, DEPTH, Multisample, Renderer},
};
use glam::Mat4;
use image::RgbaImage;
use wgpu as w;

pub(super) fn pipeline(d: &w::Device, multisample: bool) -> w::RenderPipeline {
    build(d, multisample, COLOR, true)
}
pub(crate) fn native(d: &w::Device, format: w::TextureFormat) -> w::RenderPipeline {
    build(d, false, format, false)
}
fn build(
    d: &w::Device,
    multisample: bool,
    format: w::TextureFormat,
    depth: bool,
) -> w::RenderPipeline {
    // Explicit layouts keep the same icon/atlas bind groups compatible across
    // the colour+depth world pass and the native swapchain-only HUD pass.
    let image = |binding, view_dimension| w::BindGroupLayoutEntry {
        binding,
        visibility: w::ShaderStages::FRAGMENT,
        ty: w::BindingType::Texture {
            sample_type: w::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    let art = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
        label: Some("HUD images"),
        entries: &[
            image(5, w::TextureViewDimension::D2Array),
            w::BindGroupLayoutEntry {
                binding: 6,
                visibility: w::ShaderStages::FRAGMENT,
                ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                count: None,
            },
            image(7, w::TextureViewDimension::D2),
            image(8, w::TextureViewDimension::D2),
            w::BindGroupLayoutEntry {
                binding: 9,
                visibility: w::ShaderStages::VERTEX_FRAGMENT,
                ty: w::BindingType::Buffer {
                    ty: w::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let map = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
        label: Some("HUD map"),
        entries: &[image(0, w::TextureViewDimension::D2)],
    });
    let layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[&art, &map],
        push_constant_ranges: &[],
    });
    let shader = d.create_shader_module(w::include_wgsl!("../canvas.wgsl"));
    d.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("2D canvas"),
        layout: Some(&layout),
        vertex: w::VertexState {
            module: &shader,
            entry_point: Some("vs_ui"),
            compilation_options: Default::default(),
            buffers: &[w::VertexBufferLayout {
                array_stride: 36,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3],
            }],
        },
        fragment: Some(w::FragmentState {
            module: &shader,
            entry_point: Some("fs_ui"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format,
                blend: Some(w::BlendState::ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: depth.then_some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: false,
            depth_compare: w::CompareFunction::Always,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: w::MultisampleState {
            count: if multisample { Multisample::COUNT } else { 1 },
            ..Default::default()
        },
        multiview: None,
        cache: None,
    })
}

pub struct Canvas {
    pub interface_scale: f32,
    pipeline: w::RenderPipeline,
    atlas: Atlas,
    images: w::BindGroup,
    art: crate::overlay::ArtGrid,
    overview: w::BindGroup,
    stream: Stream,
    msaa: Multisample,
}
impl Canvas {
    /// Supply equally sized layers. An empty slice allows pure text and geometry.
    pub fn new(r: &Renderer, layers: &[RgbaImage], multisample: bool) -> anyhow::Result<Self> {
        Self::create(r, layers, multisample && !r.lean(), None, None)
    }
    /// The same with `art` as the sheet that `Overlay::banner` shows. Its owner writes to it.
    pub(crate) fn with_art(r: &Renderer, layers: &[RgbaImage], art: &w::Texture) -> anyhow::Result<Self> {
        Self::create(r, layers, false, None, Some(art))
    }
    /// What `Overlay::overview` shows from now on.
    pub(crate) fn show(&mut self, r: &Renderer, picture: Option<&w::Texture>) {
        self.overview = match picture {
            Some(picture) => overview_bind(r.device(), &self.pipeline, picture),
            None => overview_group(r, &self.pipeline, &RgbaImage::new(1, 1), false),
        };
    }

    fn create(r: &Renderer, layers: &[RgbaImage], multisample: bool, surface: Option<w::TextureFormat>, sheet: Option<&w::Texture>) -> anyhow::Result<Self> {
        let empty = RgbaImage::new(1, 1);
        let layers = if layers.is_empty() {
            std::slice::from_ref(&empty)
        } else {
            layers
        };
        let limits = r.device().limits();
        let (w, h) = layers[0].dimensions();
        anyhow::ensure!(
            w.min(h) > 0
                && w.max(h) <= limits.max_texture_dimension_2d
                && layers.iter().all(|i| i.dimensions() == (w, h))
                && layers.len() <= super::Landscape::art_capacity(r, w, h),
            "invalid canvas image array"
        );
        let pipeline = match surface {
            Some(format) => native(r.device(), format),
            None => pipeline(r.device(), multisample),
        };
        let atlas = Atlas::new(r);
        let most = limits.max_texture_array_layers;
        let (images, art, _) = match sheet {
            Some(sheet) => icon_group_with(r, &pipeline, layers, &atlas, sheet, most),
            None => icon_group(r, &pipeline, layers, &atlas, &empty, most),
        };
        let overview = overview_group(r, &pipeline, &empty, false);
        Ok(Self {
            interface_scale: 1.,
            pipeline,
            atlas,
            images,
            art,
            overview,
            stream: Stream::default(),
            msaa: Multisample::configured(r.device(), r.extent(), multisample),
        })
    }

    /// Allocations and bytes written to the shared vertex buffer, cumulative.
    pub fn stream_totals(&self) -> (u64, u64) {
        (self.stream.allocations, self.stream.bytes_written)
    }

    pub fn draw(
        &mut self,
        r: &Renderer,
        target: Option<&w::Texture>,
        paint: impl FnOnce(&mut Overlay),
    ) {
        self.draw_over(r, target, |_| (), paint)
    }
    /// `draw` over what `under` draws first in the same pass.
    pub fn draw_over(
        &mut self,
        r: &Renderer,
        target: Option<&w::Texture>,
        under: impl FnOnce(&mut w::RenderPass),
        paint: impl FnOnce(&mut Overlay),
    ) {
        let size = target.map_or(r.extent(), w::Texture::size);
        let mut ui = Overlay::scaled(
            Mat4::IDENTITY,
            size.width,
            size.height,
            self.interface_scale,
        );
        ui.art = self.art;
        paint(&mut ui);
        self.draw_page(r, target, under, &mut ui);
    }
    /// Draw a page that is laid out already. It stays, and can be drawn again.
    pub(crate) fn draw_page(
        &mut self,
        r: &Renderer,
        target: Option<&w::Texture>,
        under: impl FnOnce(&mut w::RenderPass),
        ui: &mut Overlay,
    ) {
        if self.msaa.extent != r.extent() {
            self.msaa = Multisample::configured(r.device(), r.extent(), self.msaa.enabled());
        }
        self.atlas.prepare(r, ui);
        let buffer = self
            .stream
            .upload(r, "Canvas", bytemuck::cast_slice(&ui.vertices));
        r.paint_split(
            target,
            &self.msaa,
            w::Color::BLACK,
            r.native_for(target),
            false,
            under,
            |pass| {
                if let Some(buffer) = buffer {
                    pass.set_pipeline(r.canvas_pipeline(target, &self.pipeline));
                    pass.set_bind_group(0, &self.images, &[]);
                    pass.set_bind_group(1, &self.overview, &[]);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    ui.submit(pass, r.hud_extent(target));
                }
            },
        );
    }
}


// Draw directly to the window while the renderer is busy building the scene.
// Only the device and queue are shared. No renderer caches or frame targets
// are touched by the presentation thread.
impl Canvas {
    pub(crate) fn surface(r: &Renderer, format: w::TextureFormat) -> anyhow::Result<Self> {
        Self::create(r, &[], false, Some(format), None)
    }

    pub(crate) fn backdrop(&mut self, device: &w::Device, picture: &w::Texture) {
        self.overview = overview_bind(device, &self.pipeline, picture);
    }

    pub(crate) fn present(&self, device: &w::Device, queue: &w::Queue, target: &w::Texture,
        paint: impl FnOnce(&mut Overlay)) {
        use w::util::DeviceExt;
        let size = target.size();
        let mut ui = Overlay::scaled(Mat4::IDENTITY, size.width, size.height, 1080. / size.height as f32);
        paint(&mut ui);
        self.atlas.prepare_queue(queue, &mut ui);
        let vertices = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Loading HUD"),
            contents: bytemuck::cast_slice(&ui.vertices),
            usage: w::BufferUsages::VERTEX,
        });
        let view = target.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: w::Operations { load: w::LoadOp::Clear(w::Color::BLACK), store: w::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.images, &[]);
            pass.set_bind_group(1, &self.overview, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            ui.submit(&mut pass, size);
        }
        queue.submit([encoder.finish()]);
    }
}
