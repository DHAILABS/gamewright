//! The depth of a scene with several samples to a point, once for each point.
//!
//! What is drawn after the scene (reflections, light shafts, occlusion, soft particles) reads the
//! depth dozens of times for each point, and only the first sample of it. A texture with several
//! samples is slow to read. So the first samples are copied once, and everything reads the copy.
use super::{DEPTH, w};

const SOURCE: &str = "
@group(0) @binding(0) var many:texture_depth_multisampled_2d;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
 return vec4f(vec2f(f32((i<<1u)&2u),f32(i&2u))*2.-1.,0.,1.);
}
@fragment fn fs(@builtin(position) at:vec4f)->@builtin(frag_depth) f32 {
 return textureLoad(many,vec2i(at.xy),0);
}";

pub(super) struct Pass {
    pipeline: w::RenderPipeline,
    bound: std::cell::RefCell<Option<(w::TextureView, w::BindGroup)>>,
}
impl Pass {
    pub fn new(d: &w::Device) -> Self {
        let module = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Flat depth"), source: w::ShaderSource::Wgsl(SOURCE.into()),
        });
        let pipeline = d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("Flat depth"),
            layout: None,
            vertex: w::VertexState {
                module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default(),
            },
            fragment: Some(w::FragmentState {
                module: &module, entry_point: Some("fs"), targets: &[], compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(w::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: true,
                depth_compare: w::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Self { pipeline, bound: Default::default() }
    }
    pub fn encode(&self, d: &w::Device, encoder: &mut w::CommandEncoder, many: &w::TextureView, flat: &w::TextureView) {
        let mut bound = self.bound.borrow_mut();
        if bound.as_ref().is_none_or(|(view, _)| view != many) {
            let group = d.create_bind_group(&w::BindGroupDescriptor {
                label: Some("Flat depth"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[w::BindGroupEntry { binding: 0, resource: w::BindingResource::TextureView(many) }],
            });
            *bound = Some((many.clone(), group));
        }
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("Flat depth"),
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: flat,
                depth_ops: Some(w::Operations { load: w::LoadOp::Clear(0.), store: w::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bound.as_ref().unwrap().1, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[test]
fn the_program_is_valid() {
    let module = naga::front::wgsl::parse_str(SOURCE).unwrap();
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap();
}
