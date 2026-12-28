//! The cheap shadow: a soft dark patch under each skinned body, wherever the camera sees it.
//! One rectangle per body over the finished scene, darkened by the depth behind it.
use super::{Batch, Full, Mat4, Renderer, Stream, Vec3, placement, w};
use std::cell::{OnceCell, RefCell};

/// How dark the middle is, alone and where the live sun map already draws a shadow.
const DARK: [f32; 2] = [0.55, 0.32];
/// Where a patch begins to fade and where it is gone, in metres from the eye.
const FADE: [f32; 2] = [45., 70.];
/// The live map fades out between these, in metres from the player.
const LIVE: [f32; 2] = [19., 24.];
/// Over the body's own outline seen from above: a factor, and metres on top.
const ROOM: (f32, f32) = (1.2, 0.1);
/// How far below and above the feet something is still darkened, at most.
const LEVEL: f32 = 0.6;
/// How far above them for each metre that the body is high, and the least and the most. So the
/// heather round one who stands is darkened, and one who lies is not.
const ABOVE: (f32, f32, f32) = (0.28, 0.05, 0.5);
/// The plain shadow away from the sun, where no map draws the real one: how much of the sun's share
/// of the light its middle takes, the most it takes of all light, and how long it gets, in metres.
const LONG: (f32, f32, f32) = (0.85, 0.6, 3.5);

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Patch {
    /// Relative to the eye, and how dark.
    at: [f32; 4],
    /// The two half axes on the ground.
    axes: [f32; 4],
    /// Its rectangle on the screen.
    bounds: [f32; 4],
    /// How far above the feet nothing is darkened any more. Below nought: the same, of a shadow that
    /// the sun alone draws, so that the land's own shade leaves nothing of it.
    above: f32,
}
/// Where a body stands: its feet, half axes seen from above, how high it is, and how much of it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Body {
    at: Vec3,
    axes: [Vec3; 2],
    high: f32,
    part: f32,
}
impl Body {
    fn area(&self) -> f32 { self.axes[0].length() * self.axes[1].length() }
}

pub(super) struct View {
    pub vp: Mat4,
    pub eye: Vec3,
    pub player: Vec3,
    pub near_map: bool,
    /// Where the sun stands and its share of the light on level ground, if no map draws its shadows.
    pub sun: Option<(Vec3, f32)>,
    pub grid: Option<[f32; 4]>,
}

/// A body is drawn in one or more pieces, all from the same spot.
fn bodies(models: &[Batch]) -> Vec<Body> {
    let mut out: Vec<Body> = vec![];
    // What casts no shadow gets no patch either, as the figure on a page of a menu.
    for batch in models.iter().filter(|b| b.casts_sun_shadow) {
        let [x, z, half_x, half_z, high] = match (&batch.pose, batch.pose_sphere) {
            (Some(pose), _) if pose.foot()[2] > 0. => pose.foot(),
            (_, Some((middle, radius))) => [middle.x, middle.z, radius * 0.45, radius * 0.45, 2. * middle.y],
            _ => continue,
        };
        for (i, tr) in batch.instances.iter().enumerate() {
            let placed = placement(tr);
            let axis = |v: Vec3| {
                let v = placed.transform_vector3(v).with_y(0.);
                v.normalize_or(Vec3::X) * (v.length() * ROOM.0 + ROOM.1).clamp(0.15, 4.)
            };
            let body = Body {
                at: placed.transform_point3(Vec3::new(x, 0., z)),
                axes: [axis(Vec3::X * half_x), axis(Vec3::Z * half_z)],
                high: placed.transform_vector3(Vec3::Y * high).length(),
                part: batch.coverage.get(i).copied().filter(|c| *c >= 0.).unwrap_or(1.),
            };
            if !body.at.is_finite() || body.part <= 0. { continue; }
            // Its clothes turn and lean with it: the widest piece speaks for all, and the highest.
            match out.iter_mut().find(|b| b.at.distance_squared(body.at) < 0.04) {
                Some(b) => {
                    let high = b.high.max(body.high);
                    if b.area() < body.area() { *b = body; }
                    b.high = high;
                }
                None => out.push(body),
            }
        }
    }
    out
}

fn step(low: f32, high: f32, v: f32) -> f32 {
    let t = ((v - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl View {
    fn patch(&self, body: &Body) -> Option<Patch> {
        let far = body.at.distance(self.eye);
        let away = body.at - self.player;
        let live = if self.near_map { 1. - step(LIVE[0], LIVE[1], away.x.abs().max(away.z.abs())) } else { 0. };
        let dark = (DARK[0] + (DARK[1] - DARK[0]) * live) * (1. - step(FADE[0], FADE[1], far)) * body.part;
        self.laid(body, dark)
    }
    /// The body's shadow as one long soft shape on the ground, from its feet away from the sun.
    fn long(&self, body: &Body) -> Option<Patch> {
        let (sun, share) = self.sun?;
        let flat = sun.with_y(0.);
        let wide = body.area().sqrt();
        let long = (body.high * flat.length() / sun.y.max(1e-3)).min(LONG.2);
        // One who lies, or stands under a sun right overhead, has the patch and no more.
        if sun.y <= 0. || long <= 2. * wide { return None; }
        let away = -flat.normalize();
        let dark = (share * LONG.0).min(LONG.1) * (1. - step(FADE[0], FADE[1], body.at.distance(self.eye))) * body.part;
        let shadow = Body {
            at: body.at + away * (0.5 * long),
            axes: [away * (0.5 * long + 0.5 * wide), Vec3::new(-away.z, 0., away.x) * wide],
            ..*body
        };
        self.laid(&shadow, dark).map(|p| Patch { above: -p.above, ..p })
    }
    fn laid(&self, body: &Body, dark: f32) -> Option<Patch> {
        if dark <= 0.004 { return None; }
        let (mut low, mut high) = (glam::Vec2::INFINITY, glam::Vec2::NEG_INFINITY);
        let (mut before, mut behind) = (false, false);
        for corner in 0..8 {
            let side = |bit: i32| if corner & bit == 0 { -1. } else { 1. };
            let p = body.at + body.axes[0] * side(1) + body.axes[1] * side(2) + Vec3::Y * LEVEL * side(4);
            let clip = self.vp * p.extend(1.);
            if clip.w < 0.01 { behind = true; continue; }
            before = true;
            let p = glam::Vec2::new(clip.x, clip.y) / clip.w;
            (low, high) = (low.min(p), high.max(p));
        }
        if !before { return None; }
        // It reaches behind the eye: anywhere on the screen.
        if behind { (low, high) = (glam::Vec2::NEG_ONE, glam::Vec2::ONE); }
        let (low, high) = (low.max(glam::Vec2::NEG_ONE), high.min(glam::Vec2::ONE));
        if low.x >= high.x || low.y >= high.y { return None; }
        let [a, b] = body.axes;
        Some(Patch {
            at: (body.at - self.eye).extend(dark).to_array(),
            axes: [a.x, a.z, b.x, b.z],
            bounds: [low.x, low.y, high.x, high.y],
            above: (body.high * ABOVE.0).clamp(ABOVE.1, ABOVE.2),
        })
    }
    fn uniforms(&self) -> [f32; 24] {
        let mut out = [0.; 24];
        // Around the eye, so that nothing is lost far from the middle of the world.
        let around = self.vp.as_dmat4() * glam::DMat4::from_translation(self.eye.as_dvec3());
        out[..16].copy_from_slice(&around.inverse().as_mat4().to_cols_array());
        out[16..19].copy_from_slice(&self.eye.to_array());
        out[20..].copy_from_slice(&self.grid.unwrap_or_default());
        out
    }
}

struct Made {
    pipeline: w::RenderPipeline,
    layout: w::BindGroupLayout,
    uniform: w::Buffer,
}
/// Made when it is first drawn with.
#[derive(Default)]
pub(super) struct Pass {
    made: OnceCell<Made>,
    bound: RefCell<Option<(w::TextureView, w::TextureView, w::BindGroup)>>,
}

const SOURCE: &str = include_str!("patches.wgsl");

impl Made {
    fn new(r: &Renderer) -> Self {
        let d = r.device();
        let texture = |binding, visibility, sample_type, view_dimension, multisampled| w::BindGroupLayoutEntry {
            binding, visibility, count: None,
            ty: w::BindingType::Texture { sample_type, view_dimension, multisampled },
        };
        let layout = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("Body patches"),
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 0, visibility: w::ShaderStages::VERTEX_FRAGMENT, count: None,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None,
                    },
                },
                texture(1, w::ShaderStages::FRAGMENT, w::TextureSampleType::Depth, w::TextureViewDimension::D2, false),
                texture(2, w::ShaderStages::VERTEX, w::TextureSampleType::Float { filterable: false },
                    w::TextureViewDimension::D2Array, false),
            ],
        });
        let module = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Body patches"), source: w::ShaderSource::Wgsl(SOURCE.into()),
        });
        let pipeline = d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("Body patches"),
            layout: Some(&d.create_pipeline_layout(&w::PipelineLayoutDescriptor {
                label: Some("Body patches"), bind_group_layouts: &[&layout], push_constant_ranges: &[],
            })),
            vertex: w::VertexState {
                module: &module, entry_point: Some("vs"), compilation_options: Default::default(),
                buffers: &[w::VertexBufferLayout {
                    array_stride: size_of::<Patch>() as u64,
                    step_mode: w::VertexStepMode::Instance,
                    attributes: &w::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32],
                }],
            },
            fragment: Some(w::FragmentState {
                module: &module, entry_point: Some("fs"), compilation_options: Default::default(),
                targets: &[Some(w::ColorTargetState {
                    format: crate::post::HDR, blend: Some(w::BlendState::ALPHA_BLENDING), write_mask: w::ColorWrites::COLOR,
                })],
            }),
            primitive: w::PrimitiveState { topology: w::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(), multiview: None, cache: None,
        });
        Self {
            pipeline, layout,
            uniform: d.create_buffer(&w::BufferDescriptor {
                label: Some("Body patches"), size: 96,
                usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST, mapped_at_creation: false,
            }),
        }
    }
}

pub(crate) struct Frame<'a> {
    pass: &'a Pass,
    baked: &'a w::TextureView,
    uniforms: [f32; 24],
    patches: w::Buffer,
    count: u32,
}
impl<'a> Frame<'a> {
    pub(super) fn new(r: &Renderer, full: &'a Full, models: &[Batch], view: &View, stream: &mut Stream) -> Option<Self> {
        let patches: Vec<Patch> = bodies(models).iter().flat_map(|b| [view.patch(b), view.long(b)]).flatten().collect();
        if patches.is_empty() { return None; }
        Some(Self {
            pass: &full.patches,
            baked: full.bindings.baked.as_ref().unwrap_or(&full.bindings.far_sampled),
            uniforms: view.uniforms(),
            patches: stream.upload(r, "Body patches", bytemuck::cast_slice(&patches))?,
            count: patches.len() as u32,
        })
    }
    pub(crate) fn encode(&self, r: &Renderer, encoder: &mut w::CommandEncoder,
        depth: &w::TextureView, color: &w::TextureView) {
        let made = self.pass.made.get_or_init(|| Made::new(r));
        r.queue().write_buffer(&made.uniform, 0, bytemuck::cast_slice(&self.uniforms));
        let mut bound = self.pass.bound.borrow_mut();
        if bound.as_ref().is_none_or(|(d, b, _)| d != depth || b != self.baked) {
            let group = r.device().create_bind_group(&w::BindGroupDescriptor {
                label: Some("Body patches"), layout: &made.layout,
                entries: &[
                    w::BindGroupEntry { binding: 0, resource: made.uniform.as_entire_binding() },
                    w::BindGroupEntry { binding: 1, resource: w::BindingResource::TextureView(depth) },
                    w::BindGroupEntry { binding: 2, resource: w::BindingResource::TextureView(self.baked) },
                ],
            });
            *bound = Some((depth.clone(), self.baked.clone(), group));
        }
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("Body patches"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: color, resolve_target: None,
                ops: w::Operations { load: w::LoadOp::Load, store: w::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&made.pipeline);
        pass.set_bind_group(0, &bound.as_ref().unwrap().2, &[]);
        pass.set_vertex_buffer(0, self.patches.slice(..));
        pass.draw(0..4, 0..self.count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(near_map: bool) -> View {
        let eye = Vec3::new(500., 3., 700.);
        View {
            vp: Mat4::perspective_rh(1., 1.6, 0.2, 240.) * Mat4::look_to_rh(eye, Vec3::NEG_Z, Vec3::Y),
            eye, player: eye - Vec3::Z * 4., near_map, sun: None, grid: None,
        }
    }
    fn body(at: Vec3) -> Body { Body { at, axes: [Vec3::X * 0.4, Vec3::Z * 0.3], high: 1.8, part: 1. } }

    #[test]
    fn the_patch_shader_is_valid() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        let module = naga::front::wgsl::parse_str(SOURCE).unwrap_or_else(|e| panic!("{}", e.emit_to_string(SOURCE)));
        Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SOURCE)));
    }
    #[test]
    fn a_patch_is_there_where_its_body_is_seen() {
        let v = view(false);
        let ahead = v.patch(&body(v.eye + Vec3::new(0., -3., -8.))).unwrap();
        assert!(ahead.bounds[0] < 0. && ahead.bounds[2] > 0. && ahead.bounds[3] < 0.1, "{:?}", ahead.bounds);
        assert!(v.patch(&body(v.eye + Vec3::Z * 9.)).is_none(), "behind the eye");
        assert!(v.patch(&body(v.eye + Vec3::new(60., -3., -8.))).is_none(), "beside the picture");
        assert!(v.patch(&body(v.eye - Vec3::Z * 71.)).is_none(), "too far");
        // The eye stands in it: the whole screen may show it.
        assert_eq!(v.patch(&body(v.eye)).unwrap().bounds, [-1., -1., 1., 1.]);
    }
    #[test]
    fn it_reaches_less_high_the_flatter_the_body_lies() {
        let v = view(false);
        let above = |high: f32| v.patch(&Body { high, ..body(v.eye - Vec3::new(0., 3., 8.)) }).unwrap().above;
        assert_eq!(above(1.9), 0.5);
        assert!(above(0.35) < 0.1 && above(0.8) < 0.25 && above(0.) > 0.);
        assert!(ABOVE.2 <= LEVEL, "the rectangle on the screen holds it");
    }
    #[test]
    fn it_is_lighter_where_a_real_shadow_lies() {
        let at = |v: &View, z: f32| v.patch(&body(v.eye - Vec3::new(0., 3., z))).unwrap().at[3];
        let (alone, both) = (view(false), view(true));
        assert!((at(&alone, 8.) - DARK[0]).abs() < 1e-5 && (at(&both, 8.) - DARK[1]).abs() < 1e-5);
        assert!((at(&both, 40.) - DARK[0]).abs() < 1e-5, "past the live map it stands alone");
        assert!(at(&alone, 60.) < DARK[0]);
    }
    #[test]
    fn without_a_map_the_sun_draws_a_plain_long_shadow() {
        let at = view(false).eye - Vec3::new(0., 3., 8.);
        let long = |sun: Vec3, share: f32, high: f32| {
            View { sun: Some((sun.normalize(), share)), ..view(false) }.long(&Body { high, ..body(at) })
        };
        let length = |p: &Patch| 2. * glam::Vec2::new(p.axes[0], p.axes[1]).length();
        assert!(view(false).long(&body(at)).is_none(), "a map draws the real one");
        let sun = Vec3::new(-1., 1., 0.);
        let shadow = long(sun, 0.6, 1.8).unwrap();
        let feet = (at - view(false).eye).x;
        assert!(shadow.at[0] > feet + 0.5 && (shadow.at[2] + 8.).abs() < 1e-3, "away from the sun: {:?}", shadow.at);
        assert!((1.8..2.6).contains(&length(&shadow)), "{}", length(&shadow));
        assert!(shadow.above < 0. && shadow.at[3] > 0.3);
        let low = long(Vec3::new(-1., 0.1, 0.), 0.6, 1.8).unwrap();
        assert!(length(&low) > length(&shadow) && length(&low) < LONG.2 + 1., "longer when the sun is low, but not without end");
        assert!(long(sun, 0.2, 1.8).unwrap().at[3] < shadow.at[3], "fainter under cloud");
        assert!(long(sun, 0., 1.8).is_none(), "no sun");
        assert!(long(sun, 0.6, 0.3).is_none(), "one who lies");
        assert!(long(Vec3::new(-1., -0.1, 0.), 0.6, 1.8).is_none(), "the sun is down");
        assert!(long(Vec3::Y, 0.6, 1.8).is_none(), "right overhead");
    }
    #[test]
    fn the_screen_leads_back_to_the_place() {
        let v = view(false);
        let back = Mat4::from_cols_slice(&v.uniforms()[..16]);
        let place = v.eye + Vec3::new(2., -3., -20.);
        let clip = v.vp.as_dmat4() * place.as_dvec3().extend(1.);
        let there = back.project_point3((clip.truncate() / clip.w).as_vec3());
        assert!((there - (place - v.eye)).length() < 0.02, "{there}");
    }
}
