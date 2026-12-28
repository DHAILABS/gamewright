//! Static per-corner data. Keep the scatter instance stride and the two
//! indirect draws unchanged, including on devices using CPU visibility.
use super::*;
use crate::renderer::landscape_cache::{Made, Wait};
use gw_assets::blockout::CoverRule;

pub(super) struct Plant {
    pub both: bool,
    pub vertices: [w::Buffer;2],
}

/// One way to light plants: the colour step for both kinds, solid first, and
/// the depth step before it when that is asked for.
pub(crate) struct Steps<P = w::RenderPipeline> {
    pub colour: [P;2],
    pub depth: Option<[P;2]>,
}
impl Wait for Steps<Made> {
    type Made = Steps;
    fn made(self) -> Steps { Steps { colour: self.colour.made(), depth: self.depth.made() } }
}

/// What every plant pipeline is made from.
pub(crate) struct Recipe {
    pub program: std::sync::Arc<crate::renderer::landscape_cache::Program>,
    pub layout: w::PipelineLayout,
    pub streams: Vec<(u64,w::VertexStepMode,Vec<w::VertexAttribute>)>,
    pub samples: u32,
}

impl Recipe {
    fn make(&self, r: &Renderer, vs: &str, fs: &str) -> Made {
        let depth_only = fs.starts_with("fs_plant_depth");
        let buffers: Vec<_> = self.streams.iter().map(|(stride,step,attributes)| w::VertexBufferLayout {
            array_stride: *stride, step_mode: *step, attributes,
        }).collect();
        let module = &self.program.module;
        self.program.begin(r,&w::RenderPipelineDescriptor {
            label: Some("landscape"),
            layout: Some(&self.layout),
            vertex: w::VertexState {
                module, entry_point: Some(vs), compilation_options: Default::default(), buffers: &buffers,
            },
            fragment: Some(w::FragmentState {
                module, entry_point: Some(fs), compilation_options: Default::default(),
                targets: &[Some(w::ColorTargetState {
                    format: r.scene_format(), blend: None,
                    write_mask: if depth_only { w::ColorWrites::empty() } else { w::ColorWrites::ALL },
                })],
            }),
            primitive: w::PrimitiveState {
                cull_mode: fs.ends_with("_solid").then_some(w::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(w::DepthStencilState {
                format: DEPTH, depth_write_enabled: true,
                depth_compare: if cheaper::on("plant-depth") { w::CompareFunction::GreaterEqual }
                    else { w::CompareFunction::Greater },
                stencil: Default::default(), bias: Default::default(),
            }),
            multisample: w::MultisampleState { count: self.samples, ..Default::default() },
            multiview: None,
            cache: None,
        })
    }

    fn steps(&self, r: &Renderer, vs: [&str;2], fs: [&str;2]) -> Steps<Made> {
        let pair = |fs:[&str;2]| [0,1].map(|i| self.make(r,vs[i],fs[i]));
        Steps {
            colour: pair(fs),
            depth: cheaper::on("plant-depth").then(|| pair(["fs_plant_depth_solid","fs_plant_depth"])),
        }
    }
}

/// The programs of a zone's plants while other threads make them.
pub(crate) struct Begun {
    recipe: Recipe,
    steps: Steps<Made>,
    corner: bool,
}

impl Recipe {
    pub(crate) fn begin(self, r: &Renderer) -> Begun {
        let corner = cheaper::on("plant-light");
        let steps = if corner {
            self.steps(r,["vs_plant_corner_solid","vs_plant_corner"],["fs_plant_corner_solid","fs_plant_corner"])
        } else { self.pixel(r) };
        Begun { recipe: self, steps, corner }
    }

    fn pixel(&self, r: &Renderer) -> Steps<Made> {
        self.steps(r,["vs_plant";2],["fs_plant_solid","fs_plant"])
    }
}

impl Wait for Begun {
    type Made = Pipelines;
    fn made(self) -> Pipelines {
        let (steps,pixel) = (self.steps.made(),std::cell::OnceCell::new());
        let corner = if self.corner { Some(steps) } else { let _ = pixel.set(steps); None };
        Pipelines { recipe: self.recipe, corner, pixel }
    }
}

/// Plants lit at their corners, and plants lit in every pixel. A zone needs
/// the second kind only in air the corners do not know, so it is made when a
/// frame first asks for it.
pub(crate) struct Pipelines {
    recipe: Recipe,
    corner: Option<Steps>,
    pixel: std::cell::OnceCell<Steps>,
}

impl Pipelines {
    fn pixel(&self, r: &Renderer) -> &Steps {
        self.pixel.get_or_init(|| self.recipe.pixel(r).made())
    }

    #[cfg(test)]
    pub(crate) fn general_only(&mut self) -> bool { self.corner.take().is_some() }

    pub(crate) fn pick(&self, r: &Renderer, clear: bool) -> &Steps {
        self.corner.as_ref().filter(|_| clear).unwrap_or_else(|| self.pixel(r))
    }
}

/// `cam.room.w` in the camera block, set inside a room.
const ROOM_W: usize = 71;

/// Whether nothing but a zone's own air lies between the eye and the plants:
/// no room, no drifting fog bank, no mist over water and no lightning.
/// The corner shader knows only that air.
pub(crate) fn clear(uniforms: &[f32]) -> bool {
    uniforms[OUTDOOR_AT]>0. && uniforms[ROOM_W]<0.5 && uniforms[BANKS_AT+3]<=0.
        && uniforms[SURFACE_AT+4]<=0. && uniforms[SKY_AT+9]==0.
}

fn corners(mesh: &[[f32;6]], height: f32, rule: &CoverRule) -> Vec<[f32;7]> {
    let mut out = Vec::with_capacity(mesh.len());
    for tri in mesh.chunks_exact(3) {
        let p = |i:usize| Vec3::from_slice(&tri[i]);
        let n = (p(1)-p(0)).cross(p(2)-p(0)).try_normalize().unwrap_or(Vec3::Y);
        for v in tri {
            out.push([n.x,n.y,n.z,v[1]/height,rule.root.unwrap_or(0.5),
                rule.tip.unwrap_or(0.2),rule.normal_up.unwrap_or(0.5)]);
        }
    }
    out
}

impl Plant {
    pub(super) fn new(r: &Renderer, pair: &[Vec<[f32;6]>;2], rule: &CoverRule) -> Self {
        let height = pair[0].iter().map(|v|v[1]).fold(0.001,f32::max);
        let vertices = pair.each_ref().map(|mesh| {
            let vertices = corners(mesh, height, rule);
            r.device().create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("cover face, height and shading"),
                contents: if vertices.is_empty() { &[0; 4] } else { bytemuck::cast_slice(&vertices) },
                usage: w::BufferUsages::VERTEX,
            })
        });
        Self { both: rule.both_faces(), vertices }
    }
}
