//! Small HDR pass over resolved scene colour. Only the cones and ribbon
//! triangles sample depth. Stencil counts contributing mist fragments.
use super::{Mat4, Renderer, Vec3, w};
use gw_assets::blockout::light::ZoneLight;
use std::cell::RefCell;

// Use the same atmosphere code, camera and sun texture as the scene.
// This module is assembled once on load, never in the frame loop.
pub(super) fn shader_source(off: &super::environment::Disabled, soft: bool) -> String {
    let w::ShaderSource::Wgsl(mut src) = super::shader_with(off).source else { unreachable!() };
    // wgpu 24 rewrites the whole module if even one override exists.
    // Resolve this plan choice here to avoid rewriting unrelated water code.
    src.to_mut().push_str(if soft { "
const soft_air = true;
" } else { "
const soft_air = false;
" });
    src.to_mut().push_str(include_str!("ribbons.wgsl"));
    src.into_owned()
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Instance {
    start: [f32;4],
    end: [f32;4],
    tint: [f32;4],
    span: [f32;4],
}

fn instances(light: &ZoneLight) -> (Vec<Instance>, usize) {
    let mut items = Vec::new();
    for s in &light.shafts {
        if s.strength == 0. { continue; }
        let a = Vec3::from(s.at);
        let b = a + Vec3::from(s.toward).normalize() * s.length;
        items.push(Instance {
            start: a.extend(s.radius).to_array(),
            end: b.extend(0.).to_array(),
            tint: Vec3::from(s.colour).extend(s.strength).to_array(),
            span: [0.;4],
        });
    }
    let shafts = items.len();
    for m in &light.mist {
        if m.density == 0. { continue; }
        let point = |[x,z]: [f32;2]| Vec3::new(x,m.height,z);
        let total: f32 = m.line.windows(2).map(|w| point(w[0]).distance(point(w[1]))).sum();
        let mut at = 0.;
        for pair in m.line.windows(2) {
            let a = point(pair[0]);
            let b = point(pair[1]);
            let next = at + a.distance(b);
            items.push(Instance {
                start: a.extend(m.width).to_array(),
                end: b.extend(m.thickness).to_array(),
                tint: Vec3::from(m.colour).extend(m.density).to_array(),
                span: [at, next, total, total.min(m.width).min(total * 0.35)],
            });
            at = next;
        }
    }
    (items, shafts)
}

pub(crate) struct Pass {
    // The old pass depth-sorts the sheets. Soft ribbons use plan order
    // and share a static vertex buffer across the entire walk.
    sorted: Option<RefCell<Vec<Instance>>>,
    count: usize,
    binding: RefCell<Option<(w::TextureView, w::BindGroup)>>,
    shafts: usize,
    cones: w::RenderPipeline,
    mist: w::RenderPipeline,
    coverage: Option<w::RenderPipeline>,
    camera: w::Buffer,
    sun: w::TextureView,
    uniform: w::Buffer,
    instances: w::Buffer,
    stencil: RefCell<Option<(w::Extent3d, w::TextureView)>>,
}

pub(crate) struct Frame<'a> {
    pass: &'a Pass,
    vp: Mat4,
    eye: Vec3,
    reach: f32,
    projection: Mat4,
    sheets: [[f32;3];2],
}

fn attachment_format(soft: bool) -> w::TextureFormat {
    if soft { w::TextureFormat::Depth24PlusStencil8 } else { w::TextureFormat::Stencil8 }
}

impl Pass {
    pub(super) fn new(r: &Renderer, light: &ZoneLight, soft: bool, bindings: &super::decals::Bindings) -> Option<Self> {
        let (mut items, shafts) = instances(light);
        if super::environment::OFF.mist { items.truncate(shafts); }
        if items.is_empty() { return None; }
        let d = r.device();
        let source = shader_source(&super::environment::OFF, soft);
        let shader = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Outdoor shafts and ribbons"), source: w::ShaderSource::Wgsl(source.into())
        });
        let group = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("Outdoor air"),
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 0, visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None,
                    }, count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 14, visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Float { filterable: false },
                        view_dimension: w::TextureViewDimension::D2Array, multisampled: false,
                    }, count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 22, visibility: w::ShaderStages::VERTEX_FRAGMENT,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None,
                    }, count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 23, visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Depth,
                        view_dimension: w::TextureViewDimension::D2, multisampled: false,
                    }, count: None,
                },
            ],
        });
        let layout = d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            label: Some("Outdoor air"), bind_group_layouts: &[&group], push_constant_ranges: &[],
        });
        let pipeline = |entry: &str| {
            let cone = entry == "fs_cone";
            let mask = entry == "fs_coverage";
            let lit = entry == "fs_lit_mist";
            let face = w::StencilFaceState {
                compare: w::CompareFunction::Greater,
                pass_op: w::StencilOperation::IncrementClamp,
                ..Default::default()
            };
            let blend = if cone || lit {
                w::BlendState {
                    color: w::BlendComponent {
                        src_factor: w::BlendFactor::One, dst_factor: w::BlendFactor::One,
                        operation: w::BlendOperation::Add,
                    },
                    alpha: w::BlendComponent::OVER,
                }
            } else { w::BlendState::ALPHA_BLENDING };
            d.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some(if cone { "Light shafts" } else { "Mist ribbons" }),
                layout: Some(&layout),
                vertex: w::VertexState {
                    module: &shader, entry_point: Some(if cone { "vs_cone" } else { "vs_mist" }),
                    buffers: &[w::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Instance>() as u64,
                        step_mode: w::VertexStepMode::Instance,
                        attributes: &w::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4],
                    }],
                    compilation_options: Default::default(),
                },
                fragment: Some(w::FragmentState {
                    module: &shader, entry_point: Some(entry),
                    targets: &[Some(w::ColorTargetState {
                        format: crate::post::HDR, blend: Some(blend), write_mask: if mask { w::ColorWrites::empty() } else { w::ColorWrites::COLOR },
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: w::PrimitiveState {
                    topology: w::PrimitiveTopology::TriangleStrip,
                    cull_mode: cone.then_some(w::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(w::DepthStencilState {
                    format: attachment_format(soft),
                    depth_write_enabled: mask,
                    depth_compare: if mask { w::CompareFunction::Greater }
                        else if lit { w::CompareFunction::Equal } else { w::CompareFunction::Always },
                    stencil: if cone || mask { Default::default() } else {
                        w::StencilState { front: face, back: face, read_mask: 255, write_mask: 255 }
                    },
                    bias: Default::default(),
                }),
                multisample: Default::default(), multiview: None, cache: None,
            })
        };
        let buffer = |usage, size| d.create_buffer(&w::BufferDescriptor {
            label: Some("Outdoor air"), size, usage: w::BufferUsages::COPY_DST | usage, mapped_at_creation: false,
        });
        let instances = buffer(w::BufferUsages::VERTEX, std::mem::size_of_val(items.as_slice()) as u64);
        if soft { r.queue().write_buffer(&instances, 0, bytemuck::cast_slice(&items)); }
        Some(Self {
            cones: pipeline("fs_cone"), shafts,
            mist: pipeline(if soft { "fs_lit_mist" } else { "fs_mist" }),
            coverage: soft.then(|| pipeline("fs_coverage")),
            camera: bindings.camera.clone(),
            sun: bindings.baked.as_ref().unwrap_or(&bindings.far_sampled).clone(),
            uniform: buffer(w::BufferUsages::UNIFORM, 128),
            instances, count: items.len(),
            sorted: (!soft).then(|| RefCell::new(items)),
            binding: RefCell::new(None), stencil: RefCell::new(None),
        })
    }

    pub(super) fn frame(&self, vp: Mat4, projection: Mat4, eye: Vec3, reach: f32,
                        sheets: [[f32;3];2]) -> Frame<'_> {
        Frame { pass: self, vp, projection, eye, reach, sheets }
    }
}

impl Frame<'_> {
    pub(crate) fn encode(self, r: &Renderer, encoder: &mut w::CommandEncoder,
                         depth: &w::TextureView, color: &w::TextureView) {
        let d = r.device();
        let p = self.pass;
        let mut stencil = p.stencil.borrow_mut();
        if stencil.as_ref().is_none_or(|(size,_)| *size != r.extent()) {
            let view = d.create_texture(&w::TextureDescriptor {
                label: Some("Mist layer count"), size: r.extent(), dimension: w::TextureDimension::D2,
                mip_level_count: 1, sample_count: 1, format: attachment_format(p.coverage.is_some()),
                usage: w::TextureUsages::RENDER_ATTACHMENT, view_formats: &[],
            }).create_view(&Default::default());
            *stencil = Some((r.extent(), view));
        }
        let mut uniforms = [0_f32;32];
        uniforms[..16].copy_from_slice(&self.vp.to_cols_array());
        uniforms[16..20].copy_from_slice(&self.eye.extend(self.reach).to_array());
        let proj = self.projection;
        uniforms[20..24].copy_from_slice(&[proj.z_axis.z, proj.w_axis.z, proj.z_axis.w, proj.w_axis.w]);
        uniforms[24..27].copy_from_slice(&self.sheets[0]);
        uniforms[28..31].copy_from_slice(&self.sheets[1]);
        r.queue().write_buffer(&p.uniform, 0, bytemuck::cast_slice(&uniforms));
        if let Some(sorted) = &p.sorted {
            let mut items = sorted.borrow_mut();
            // Retain the two nearest sheets if several cross the same pixel.
            items[p.shafts..].sort_by(|a,b| {
                let distance = |i: &Instance| {
                    let centre = (Vec3::from_slice(&i.start) + Vec3::from_slice(&i.end)) * 0.5;
                    centre.distance_squared(self.eye)
                };
                distance(a).total_cmp(&distance(b))
            });
            r.queue().write_buffer(&p.instances, 0, bytemuck::cast_slice(&items[..]));
        }
        let mut cache = p.binding.borrow_mut();
        if cache.as_ref().is_none_or(|(view,_)| view != depth) {
            let bind = d.create_bind_group(&w::BindGroupDescriptor {
                label: Some("Outdoor air"), layout: &p.mist.get_bind_group_layout(0),
                entries: &[
                    w::BindGroupEntry { binding: 0, resource: p.camera.as_entire_binding() },
                    w::BindGroupEntry { binding: 14, resource: w::BindingResource::TextureView(&p.sun) },
                    w::BindGroupEntry { binding: 22, resource: p.uniform.as_entire_binding() },
                    w::BindGroupEntry { binding: 23, resource: w::BindingResource::TextureView(depth) },
                ],
            });
            *cache = Some((depth.clone(),bind));
        }
        let bind = &cache.as_ref().unwrap().1;
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("Outdoor air"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: color, resolve_target: None,
                ops: w::Operations { load: w::LoadOp::Load, store: w::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: &stencil.as_ref().unwrap().1,
                depth_ops: p.coverage.as_ref().map(|_| w::Operations {
                    load: w::LoadOp::Clear(0.), store: w::StoreOp::Discard,
                }),
                stencil_ops: Some(w::Operations { load: w::LoadOp::Clear(0), store: w::StoreOp::Discard }),
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, bind, &[]);
        pass.set_vertex_buffer(0, p.instances.slice(..));
        if p.count > p.shafts {
            if let Some(mask) = &p.coverage {
                pass.set_pipeline(mask);
                pass.draw(0..4, p.shafts as u32..p.count as u32);
            }
            pass.set_pipeline(&p.mist);
            pass.set_stencil_reference(if p.coverage.is_some() { 1 } else { 2 });
            pass.draw(0..4, p.shafts as u32..p.count as u32);
        }
        if p.shafts > 0 {
            pass.set_pipeline(&p.cones);
            pass.draw(0..34, 0..p.shafts as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gw_assets::blockout::environment::{Mist, Shaft};

    #[test]
    fn daylight_air_shader_is_valid() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        let src = shader_source(&super::super::environment::OFF, true);
        let module = naga::front::wgsl::parse_str(&src)
            .unwrap_or_else(|e| panic!("{}",e.emit_to_string(&src)));
        Validator::new(ValidationFlags::all(),Capabilities::all()).validate(&module)
            .unwrap_or_else(|e| panic!("{}",e.emit_to_string(&src)));
    }

    #[test]
    fn daylight_shaft_length_and_ribbon_joins() {
        let light = ZoneLight {
            sun: None, breaks: None, bake: true,
            shafts: vec![Shaft { at: [2.,50.,8.], toward: [0.,-2.,0.], radius: 5.,
                                 length: 40., colour: [1.;3], strength: 0.3 };12],
            mist: vec![Mist { line: vec![[0.,0.],[3.,4.],[9.,4.]], height: 14.,
                              thickness: 3., width: 12., density: 0.5, colour: [1.;3] }],
        };
        let (items, shafts) = instances(&light);
        assert_eq!(shafts,12);
        assert_eq!(items.len(),14);
        assert_eq!(items[0].end,[2.,10.,8.,0.]);
        assert_eq!(items[12].end,[3.,14.,4.,3.]);
        assert_eq!(items[13].start,[3.,14.,4.,12.]);
        assert_eq!(items[12].span[1],items[13].span[0]);
        assert_eq!(items[13].span[1],11.);
    }
}
