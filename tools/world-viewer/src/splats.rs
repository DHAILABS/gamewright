//! Premultiplied Gaussian ellipses over existing color and optional mesh depth.
pub use gw_spatial::splat::*;
use wgpu as w;
pub struct SplatPass {
    pipe: w::RenderPipeline,
    buffer: w::Buffer,
    count: u32,
}
impl SplatPass {
    pub fn new(d: &w::Device, format: w::TextureFormat, depth: Option<w::TextureFormat>) -> Self {
        let shader = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Gaussians"),
            source: w::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipe = d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("Splat pass"),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("splat_vertex"),
                buffers: &[w::VertexBufferLayout {
                    array_stride: 48,
                    step_mode: w::VertexStepMode::Instance,
                    attributes: &w::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("splat_pixel"),
                targets: &[Some(w::ColorTargetState {
                    format,
                    blend: Some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: w::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: depth.map(|format| w::DepthStencilState {
                format,
                depth_write_enabled: false,
                depth_compare: w::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Self {
            pipe,
            buffer: Self::allocate(d, 48),
            count: 0,
        }
    }
    /// Another cloud drawn by the same pipeline, with points of its own.
    pub fn another(&self, d: &w::Device) -> Self {
        Self { pipe: self.pipe.clone(), buffer: Self::allocate(d, 48), count: 0 }
    }
    fn allocate(d: &w::Device, size: u64) -> w::Buffer {
        d.create_buffer(&w::BufferDescriptor {
            label: Some("Splat instances"),
            size,
            usage: w::BufferUsages::VERTEX | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    pub fn upload(&mut self, d: &w::Device, q: &w::Queue, frame: &Projected) {
        self.count = frame.instances.len() as u32;
        if self.count == 0 {
            return;
        }
        let data = bytemuck::cast_slice(&frame.instances);
        if self.buffer.size() < data.len() as u64 {
            self.buffer = Self::allocate(d, (data.len() as u64).next_power_of_two());
        }
        q.write_buffer(&self.buffer, 0, data);
    }
    pub fn draw(&self, pass: &mut w::RenderPass<'_>) {
        if self.count > 0 {
            pass.set_pipeline(&self.pipe);
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..6, 0..self.count);
        }
    }
}
