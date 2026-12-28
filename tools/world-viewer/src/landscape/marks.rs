//! Marks on the ground and on things for the simple lighting: rings, circles of an area, scorch.
//! The simple programs know nothing of them, since a look at the marks in each of those cost every
//! frame about 1 ms on a Radeon Pro 560X, with no mark in view. The ground's tiles and the placed
//! things that a mark can reach are drawn a second time instead, over the finished solid scene, with
//! small programs for the marks alone and only inside the marks' rectangle on the screen.
use super::{Batch, Draw, Mat4, Renderer, VisibleBatches, decals, mesh_for, touched, w};
use crate::renderer::landscape_cache::Wait;
use glam::{Vec2, Vec3};

/// First what a mark takes from the light under it, then what it adds.
pub(super) const STEPS: [&str; 2] = ["keeps", "adds"];
/// The ground, then things without a surface, with one, and with their own normals.
pub(super) const KINDS: usize = 4;

pub(super) fn blend(fs: &str) -> Option<w::BlendState> {
    use w::BlendFactor as F;
    let (src_factor, dst_factor) = match fs {
        // Half of what stays, twice over: the two factors add up.
        "mark_ground_keeps" | "mark_thing_keeps" => (F::Dst, F::Src),
        "mark_ground_adds" | "mark_thing_adds" => (F::One, F::One),
        _ => return None,
    };
    let operation = w::BlendOperation::Add;
    Some(w::BlendState {
        color: w::BlendComponent { src_factor, dst_factor, operation },
        alpha: w::BlendComponent { src_factor: F::Zero, dst_factor: F::One, operation },
    })
}

/// The camera, what moves the ground's corners, and the pictures of the marks. One group for all.
pub(super) fn layout(d: &w::Device) -> w::BindGroupLayout {
    let both = w::ShaderStages::VERTEX_FRAGMENT;
    let entry = |binding, visibility, ty| w::BindGroupLayoutEntry { binding, visibility, ty, count: None };
    let uniform = w::BindingType::Buffer { ty: w::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
    let textures = |filterable| w::BindingType::Texture {
        sample_type: w::TextureSampleType::Float { filterable },
        view_dimension: w::TextureViewDimension::D2Array, multisampled: false,
    };
    let pictures = textures(true);
    let sampler = w::BindingType::Sampler(w::SamplerBindingType::Filtering);
    d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
        label: Some("marks"),
        entries: &[super::machines::layout(), entry(0, both, uniform), entry(3, both, pictures), entry(4, both, sampler),
            entry(11, w::ShaderStages::FRAGMENT, pictures), entry(12, w::ShaderStages::FRAGMENT, sampler),
            // The haze reads the baked daylight.
            entry(14, w::ShaderStages::FRAGMENT, textures(false)), entry(21, both, uniform)],
    })
}

/// Asked for with the other programs of a scene and ready with them, so the first ring waits for nothing.
pub(super) struct Programs<P = w::RenderPipeline> {
    pub kinds: [[P; STEPS.len()]; KINDS],
    pub layout: w::BindGroupLayout,
    /// Whether the ground's are for zone pages, which have a second stream of corners.
    pub zone: bool,
}
impl<P: Wait> Wait for Programs<P> {
    type Made = Programs<P::Made>;
    fn made(self) -> Self::Made {
        Programs { kinds: self.kinds.made(), layout: self.layout, zone: self.zone }
    }
}
pub(super) struct Marks {
    pub programs: Programs,
    pub group: w::BindGroup,
}
impl Marks {
    pub fn new(d: &w::Device, programs: Programs, bindings: &decals::Bindings, images: &decals::Textures) -> Self {
        Self { group: bindings.marks(d, &programs.layout, images), programs }
    }
}

/// The marks of one frame: how far each reaches, and the rectangle on the screen that holds them all.
pub(super) struct Seen {
    pub reach: Vec<(Vec3, f32)>,
    pub rect: [u32; 4],
}
impl Seen {
    /// None when there is none on the screen.
    pub fn new(stamps: &[f32], vp: Mat4, size: w::Extent3d) -> Option<Self> {
        let reach: Vec<_> = super::visibility::decals(stamps).collect();
        let rect = rectangle(stamps, vp, [size.width, size.height]).filter(|_| !reach.is_empty())?;
        Some(Self { reach, rect })
    }
}

/// Left, top, width and height in pixels of all the boxes in which the marks lie.
fn rectangle(stamps: &[f32], vp: Mat4, size: [u32; 2]) -> Option<[u32; 4]> {
    let (mut low, mut high) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for s in stamps[4..].chunks_exact(crate::vfx::decal::STRIDE).take(stamps[0] as usize) {
        let [at, right, down] = [0, 4, 8].map(|i| Vec3::from_slice(&s[i..]));
        let up = down.cross(right);
        for corner in 0..8 {
            let side = |bit: i32| if corner & bit == 0 { -1. } else { 1. };
            let p = at + (right * side(1) + down * side(2)) * s[3] + up * side(4) * s[7];
            let clip = vp * p.extend(1.);
            // It reaches behind the eye: anywhere on the screen.
            if clip.w < 0.01 { return Some([0, 0, size[0], size[1]]); }
            let p = Vec2::new(clip.x, -clip.y) / clip.w;
            (low, high) = (low.min(p), high.max(p));
        }
    }
    let size = glam::UVec2::from(size).as_vec2();
    let pixels = |p: Vec2| (p * 0.5 + 0.5) * size;
    // A point of room, for the samples at an edge.
    let low = (pixels(low).floor() - 1.).max(Vec2::ZERO);
    let high = (pixels(high).ceil() + 1.).min(size);
    // Also false for what is not a number.
    (low.x < high.x && low.y < high.y)
        .then(|| [low.x, low.y, high.x - low.x, high.y - low.y].map(|v| v as u32))
}

/// The placements that a mark can reach: a run, and which of its placements. Figures carry no marks.
pub(super) struct Reached(Vec<(usize, Vec<u32>)>);
impl VisibleBatches {
    pub(super) fn reached(&self, models: &[Batch], marks: &[(Vec3, f32)]) -> Reached {
        Reached(self.runs.iter().enumerate().filter(|(_, run)| !models[run.batch].scenery).filter_map(|(k, run)| {
            let radius = models[run.batch].draw_radius();
            let near: Vec<u32> = run.range.clone().filter(|&i| {
                let p = &self.placements[i as usize];
                let tr: &[f32; 12] = p[..12].try_into().unwrap();
                p[12] < 0.5 && radius.is_none_or(|r| touched(tr, r, marks))
            }).collect();
            (!near.is_empty()).then_some((k, near))
        }).collect())
    }
    /// One of the two steps for the things of one kind.
    pub(super) fn draw_marked(&self, pass: &mut w::RenderPass, models: &[Batch], which: Draw, reached: &Reached) {
        let Some(buffer) = &self.buffer else { return };
        pass.set_vertex_buffer(1, buffer.slice(..));
        for (k, near) in &reached.0 {
            let run = &self.runs[*k];
            let batch = mesh_for(models, run);
            if which != match (&batch.painted, &batch.normals) {
                (None, _) => Draw::Plain,
                (Some(_), None) => Draw::Painted,
                (Some(_), Some(_)) => Draw::Rounded,
            } { continue; }
            pass.set_vertex_buffer(0, batch.mesh.slice(..));
            if let Some(indices) = &batch.indices {
                pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
            }
            if let Some(painted) = &batch.painted { pass.set_vertex_buffer(2, painted.uv.slice(..)); }
            if let Some(normals) = batch.normals.as_ref().filter(|_| which == Draw::Rounded) {
                pass.set_vertex_buffer(3, normals.slice(..));
            }
            let mut draw = |section, span: std::ops::Range<u32>| {
                if span.is_empty() { return; }
                // Large meshes know which of their parts are in view.
                if batch.cells.is_some() {
                    self.draw_section(pass, batch, section, span, run.range.clone());
                    return;
                }
                for &i in near {
                    super::add_work(1, span.len());
                    if batch.indices.is_some() { pass.draw_indexed(span.clone(), 0, i..i + 1); }
                    else { pass.draw(span.clone(), i..i + 1); }
                }
            };
            match &batch.painted {
                None => draw(0, 0..batch.count),
                // Glass is mixed over the marks later. Holes stay holes: nothing lies at their depth.
                Some(painted) => for (i, (span, surface)) in painted.sections.iter().enumerate() {
                    if !surface.blend { draw(i, span.start..span.end.min(batch.count)); }
                },
            }
        }
    }
}

/// Everything under the marks once more. `ground` draws the land's tiles near them.
pub(super) fn draw(r: &Renderer, pass: &mut w::RenderPass, marks: &Marks, seen: &Seen,
    models: Option<(&[Batch], &VisibleBatches)>, ground: impl Fn(&mut w::RenderPass)) {
    let [x, y, width, height] = seen.rect;
    pass.set_scissor_rect(x, y, width, height);
    pass.set_bind_group(0, &marks.group, &[]);
    let reached = models.map(|(models, visible)| visible.reached(models, &seen.reach));
    for step in 0..STEPS.len() {
        pass.set_pipeline(&marks.programs.kinds[0][step]);
        ground(pass);
        let (Some((models, visible)), Some(reached)) = (models, &reached) else { continue };
        for (kind, which) in [Draw::Plain, Draw::Painted, Draw::Rounded].into_iter().enumerate() {
            pass.set_pipeline(&marks.programs.kinds[kind + 1][step]);
            visible.draw_marked(pass, models, which, reached);
        }
    }
    let size = r.extent();
    pass.set_scissor_rect(0, 0, size.width, size.height);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamps(at: Vec3, radius: f32) -> Vec<f32> {
        let mut s = vec![0.; crate::vfx::decal::FLOATS];
        s[0] = 1.;
        s[4..16].copy_from_slice(&[at.x, at.y, at.z, radius, 1., 0., 0., 0.8, 0., 0., 1., 16.]);
        s
    }
    #[test]
    fn the_rectangle_holds_the_mark_and_little_more() {
        let eye = Vec3::new(500., 3., 700.);
        let vp = Mat4::perspective_rh(1., 1.6, 0.2, 240.) * Mat4::look_to_rh(eye, Vec3::NEG_Z, Vec3::Y);
        let size = w::Extent3d { width: 1600, height: 1000, depth_or_array_layers: 1 };
        let seen = |at: Vec3| Seen::new(&stamps(eye + at, 1.), vp, size);
        let [x, y, width, height] = seen(Vec3::new(0., -3., -12.)).unwrap().rect;
        // Ahead and below the middle.
        assert!(x < 800 && x + width > 800 && y > 500 && y + height < 1000, "{x} {y} {width} {height}");
        assert!(width * height < 1600 * 1000 / 10, "{width} by {height}");
        for i in 0..32 {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 32.).sin_cos();
            let p = vp.project_point3(eye + Vec3::new(c, -3., s - 12.));
            let p = [(p.x * 0.5 + 0.5) * 1600., (0.5 - p.y * 0.5) * 1000.];
            assert!(p[0] >= x as f32 && p[0] <= (x + width) as f32 && p[1] >= y as f32 && p[1] <= (y + height) as f32);
        }
        assert!(seen(Vec3::new(60., -3., -12.)).is_none(), "beside the picture");
        assert_eq!(seen(Vec3::new(0., -0.2, 0.)).unwrap().rect, [0, 0, 1600, 1000], "the eye stands in it");
        assert!(Seen::new(&vec![0.; crate::vfx::decal::FLOATS], vp, size).is_none(), "no mark");
    }
    /// The simple programs, with which every Mac plays, know nothing of marks, and those for the
    /// marks read only what their group brings.
    #[test]
    fn only_the_programs_for_marks_read_them() {
        let w::ShaderSource::Wgsl(source) = super::super::shader().source else { unreachable!() };
        let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let info = naga::valid::Validator::new(Default::default(), naga::valid::Capabilities::all()).validate(&module).unwrap();
        let read = |name: &str| {
            let i = module.entry_points.iter().position(|e| e.name == name).unwrap_or_else(|| panic!("no {name}"));
            module.global_variables.iter().filter(|(h, _)| !info.get_entry_point(i)[*h].is_empty())
                .filter_map(|(_, g)| g.binding.as_ref().map(|b| (b.group, b.binding))).collect::<Vec<_>>()
        };
        for name in ["compact_ground", "compact_props", "compact_painted", "compact_smooth"] {
            assert!(!read(name).contains(&(0, 11)), "{name}");
        }
        for name in ["mark_ground_keeps", "mark_thing_keeps", "mark_ground_adds", "mark_thing_adds"] {
            assert!(blend(name).is_some());
            assert!(read(name).contains(&(0, 11)), "{name}");
            assert!(read(name).iter().all(|b| [(0, 0), (0, 11), (0, 12), (0, 14)].contains(b)), "{name}: {:?}", read(name));
        }
        for name in ["vs", "vs_zone", "vs_prop", "vs_painted", "vs_rounded"] {
            assert!(read(name).iter().all(|b| [(0, 0), (0, 3), (0, 4), (0, 16), (0, 21)].contains(b)), "{name}: {:?}", read(name));
        }
        assert!(blend("compact_ground").is_none());
    }
}
