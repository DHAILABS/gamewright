//! Openings in a scene that show another place: a portal seen from outside it. What is behind one
//! is a cloud of Gaussians (`desktop::cloud` makes them). It is drawn into a picture of its own,
//! cut to where the opening is on the screen, and the picture is set into the scene as a pane with
//! the depth of the opening, so that whatever stands before it hides it.
//!
//! Sorting a cloud is work for the processor that grows with its splats, so one pane is drawn anew
//! in a frame, the nearer and the longer untouched first. The others show their last picture, seen
//! on the plane of the opening. Beyond `LIVE_M` that is all a pane does. A picture is right for any
//! turn of the head: only an eye that moves needs a new one. What no visible
//! room holds is left out.
//!
//! An opening that is not shut always has a pane: a frame of light round it, which sets it off from
//! a wall, and in it the plain colour of the place beyond until there is a picture to come in.
use crate::{
    post::HDR,
    renderer::{DEPTH, Renderer},
    splats::{Gaussian, Projected, SplatPass},
};
use glam::{Mat4, Vec2, Vec3, Vec4, Vec4Swizzles, vec3};
use gw_spatial::{Opening, Portal, upright};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, sync::Arc};
use wgpu as w;

/// As far from the eye a pane follows it.
const LIVE_M: f32 = 25.;
/// How far a point behind an opening may lie beside its place before a new picture is taken, in points
/// of the screen.
const ASTRAY: f32 = 0.5;
/// As far from the eye an opening shows its light.
const SEEN_M: f32 = 90.;
/// Seconds over which a view comes in or goes.
const FADE_S: f32 = 0.7;
/// The sides a picture may have, in pixels.
const SIDES: [u32; 3] = [256, 512, 1024];

/// The openings of a place and the clouds behind them, as a file beside its plan.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Views {
    pub version: u32,
    pub views: Vec<View>,
}
impl Views {
    pub const VERSION: u32 = 1;
}

/// One side of one opening.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct View {
    /// The game's own name for it.
    pub id: String,
    /// The foot of the opening on the floor, and where its front looks.
    pub at: Vec3,
    pub front: Vec3,
    /// Half width and height, middle and corner, in the upright axes of `front`.
    pub half: Vec2,
    pub middle: Vec2,
    pub corner: f32,
    /// Whether the opening was measured from the model there. Otherwise it is a guess.
    pub measured: bool,
    pub standoff: f32,
    pub film: Vec3,
    /// The foot of the other end, and where one looks who comes out of it. The cloud is in the
    /// coordinates of the place there.
    pub exit_at: Vec3,
    pub out: Vec3,
    pub back: Vec3,
    /// What the colours of the file are to be multiplied with.
    pub gain: f32,
    /// The cloud, beside this file. None for an opening that is dark on purpose.
    pub file: Option<String>,
    pub splats: usize,
    /// What it was made from, and the box all its rays lie in.
    pub key: String,
    pub within: [Vec3; 2],
}
impl View {
    /// The picture sits just in front of the lip of the frame.
    fn lip(&self) -> f32 { self.standoff + 0.02 }

    pub fn opening(&self) -> Opening {
        Opening { half: self.half, middle: self.middle, corner: self.corner }
    }
    /// The cloud from the bytes of its file, with the light it sends.
    pub fn cloud(&self, bytes: &[u8]) -> Result<Vec<Gaussian>, &'static str> {
        let mut points = crate::splats::load_splat(bytes)?;
        for g in &mut points { g.rgb *= self.gain; }
        Ok(points)
    }
    /// Whether nothing is behind it but the colour `back`. It is shown with an empty cloud.
    pub fn dark(&self) -> bool {
        self.file.is_none()
    }
    /// The way through it for somebody at `eye`. An opening is gone through from both sides, and
    /// one comes out of the front of the other end.
    pub fn portal(&self, eye: Vec3) -> Option<Portal> {
        let side = self.side(eye);
        Portal::new(self.at, upright(-self.front * side)?, self.exit_at, upright(self.out)?, self.half.max_element())
    }
    fn side(&self, eye: Vec3) -> f32 {
        if (eye - self.at).dot(self.front) >= 0. { 1. } else { -1. }
    }
    /// Its middle, and points along its edge.
    fn outline(&self) -> impl Iterator<Item = Vec3> + '_ {
        let turn = upright(self.front).unwrap_or_default();
        (0..16).map(move |k| {
            let p = self.opening().edge(k as f32 * std::f32::consts::TAU / 16.);
            self.at + turn * p.extend(0.)
        })
    }
    fn centre(&self) -> Vec3 {
        self.at + upright(self.front).unwrap_or_default() * self.middle.extend(0.)
    }
}

#[derive(Default)]
pub struct Panes {
    panes: Vec<Pane>,
    seconds: f32,
    gpu: RefCell<Option<Gpu>>,
}

struct Pane {
    view: View,
    cloud: Option<Arc<Vec<Gaussian>>>,
    /// Goes up with each cloud it is given.
    given: u64,
    shut: bool,
    /// Behind walls, as the place says. It shows nothing and takes no picture.
    hidden: bool,
    fade: f32,
    /// How much of the picture is in: the rest is the plain colour.
    drawn: f32,
    live: RefCell<Option<Live>>,
}

struct Gpu {
    pipe: w::RenderPipeline,
    sampler: w::Sampler,
    splats: SplatPass,
    samples: u32,
    format: w::TextureFormat,
    frame: u64,
    projected: Projected,
}

struct Live {
    uniform: w::Buffer,
    picture: w::TextureView,
    group: w::BindGroup,
    side: u32,
    splats: SplatPass,
    /// Set with the first picture: how a point of the middle plane falls into it.
    taken: Option<Mat4>,
    /// The eye it was taken for, and whether the whole opening is in it.
    eye: Vec3,
    whole: bool,
    /// Which of the pane's clouds the picture shows.
    cloud: u64,
    frame: u64,
    /// The distance it is drawn at in this frame.
    shown: Option<f32>,
    /// Too far away for its light.
    gone: bool,
}

/// Where the edge of an opening lies on the screen, from -1 to 1. None when it is not in the picture.
fn bounds(vp: Mat4, points: impl Iterator<Item = Vec3>) -> Option<[Vec2; 2]> {
    let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    let (mut before, mut behind) = (false, false);
    for p in points {
        let h = vp * p.extend(1.);
        if h.w < 0.05 { behind = true; continue; }
        before = true;
        lo = lo.min(h.xy() / h.w);
        hi = hi.max(h.xy() / h.w);
    }
    if !before { return None; }
    if behind { (lo, hi) = (Vec2::NEG_ONE, Vec2::ONE); }
    let room = (hi - lo) * 0.03 + 0.004;
    let (lo, hi) = ((lo - room).max(Vec2::NEG_ONE), (hi + room).min(Vec2::ONE));
    (hi - lo).cmpgt(Vec2::splat(1e-3)).all().then_some([lo, hi])
}
/// The projection that fills a picture with this part of the screen.
fn cut([lo, hi]: [Vec2; 2]) -> Mat4 {
    let scale = 2. / (hi - lo);
    Mat4::from_translation((-(lo + hi) * 0.5 * scale).extend(0.)) * Mat4::from_scale(scale.extend(1.))
}

/// The points of the screen this part of it has along its longer side.
fn points([lo, hi]: [Vec2; 2], screen: Vec2) -> f32 {
    ((hi - lo) * 0.5 * screen).max_element()
}
fn fits(side: u32, need: f32) -> bool {
    need <= side as f32 * 1.15 && (need > side as f32 * 0.35 || side == SIDES[0]) || side == SIDES[2] && need > side as f32
}

impl Live {
    /// Whether the picture is still right for an eye here that sees the opening in `area`.
    fn serves(&self, view: &View, vp: Mat4, eye: Vec3, screen: Vec2, area: [Vec2; 2]) -> bool {
        let need = points(area, screen);
        // Only part of the opening is in the picture: it serves as long as nothing moves at all.
        if self.taken == Some(cut(area) * vp) { return true; }
        // On the plane of the opening nothing is astray by more than the eye has moved.
        self.whole && fits(self.side, need) && eye.distance(self.eye) * need <= 2. * view.half.max_element() * ASTRAY
    }
}

impl Panes {
    /// The openings of a place that was just entered, none of them with a cloud.
    pub fn set(&mut self, views: impl IntoIterator<Item = View>) {
        self.panes.clear();
        for view in views { self.add(view); }
    }
    /// One more opening, without a cloud. Its number is how the others are called too.
    pub fn add(&mut self, view: View) -> usize {
        self.panes.push(Pane { view, cloud: None, given: 0, shut: false, hidden: false, fade: 0., drawn: 0., live: Default::default() });
        self.panes.len() - 1
    }
    /// Give the pane its cloud, or take it back.
    pub fn show(&mut self, pane: usize, cloud: Option<Arc<Vec<Gaussian>>>) {
        if let Some(p) = self.panes.get_mut(pane) { (p.cloud, p.given) = (cloud, p.given + 1); }
    }
    /// A shut opening shows no view, and what stands in the scene is seen again.
    pub fn shut(&mut self, pane: usize, shut: bool) {
        if let Some(p) = self.panes.get_mut(pane) { p.shut = shut; }
    }
    /// `seen` says of a ball in the place, its middle and radius, whether a visible room holds some of it.
    pub(crate) fn look(&mut self, seen: impl Fn(Vec3, f32) -> bool) {
        for p in &mut self.panes { p.hidden = !seen(p.view.centre(), p.view.half.length() + p.view.standoff); }
    }
    pub(crate) fn advance(&mut self, dt: f32) {
        self.seconds = (self.seconds + dt) % 3600.;
        for p in &mut self.panes {
            let step = dt / FADE_S;
            let toward = |now: f32, there: bool| if there { (now + step).min(1.) } else { (now - step).max(0.) };
            let Some(live) = p.live.get_mut() else { (p.fade, p.drawn) = (0., 0.); continue };
            // The first picture is there before the view comes in.
            p.drawn = if live.taken.is_none() { 0. } else { toward(p.drawn, p.cloud.is_some()) };
            p.fade = toward(p.fade, !p.shut && !live.gone);
            if p.fade == 0. && (p.shut || live.gone) { *p.live.get_mut() = None; }
        }
    }

    /// Draw the pictures this frame needs. `fog` is the air between the eye and the panes.
    pub(crate) fn prepare(&self, r: &Renderer, vp: Mat4, eye: Vec3, player: Vec3, near: f32, samples: u32, fog: Option<(Vec3, f32)>, still: bool) {
        if self.panes.is_empty() { return; }
        let d = r.device();
        let mut gpu = self.gpu.borrow_mut();
        if gpu.as_ref().is_none_or(|g| g.samples != samples || g.format != r.scene_format()) {
            *gpu = Some(Gpu::new(d, r.scene_format(), samples));
            self.panes.iter().for_each(|p| *p.live.borrow_mut() = None);
        }
        let gpu = gpu.as_mut().unwrap();
        gpu.frame += 1;
        let extent = r.extent();
        let screen = Vec2::new(extent.width as f32, extent.height as f32);
        let mut due: Option<(f32, usize, [Vec2; 2])> = None;
        for (i, p) in self.panes.iter().enumerate() {
            let mut live = p.live.borrow_mut();
            if let Some(l) = live.as_mut() { l.shown = None; }
            let away = p.view.centre().distance(eye);
            if let Some(l) = live.as_mut() { l.gone = away > SEEN_M; }
            if p.hidden { continue; }
            // The camera can still be behind the exit when the hero has
            // arrived. Never put the pane between them, or flip a cached
            // picture onto the back of the ring. Skip the film as well.
            let v = &p.view;
            if (eye - v.at).dot(v.front) <= v.lip() + near || (player - v.at).dot(v.front) <= 0. {
                continue;
            }
            if (p.shut || away > SEEN_M) && live.is_none() { continue; }
            let Some(area) = bounds(vp, p.view.outline()) else { continue };
            // One point is all the picture there is before the first is taken.
            live.get_or_insert_with(|| gpu.live(d, 1)).shown = (p.fade > 0.).then_some(away);
            if p.cloud.is_none() || p.shut { continue; }
            let known = live.as_ref().filter(|l| l.taken.is_some() && l.cloud == p.given);
            let wait = match known {
                None => 1e6,
                Some(l) if l.whole && away > LIVE_M || l.serves(&p.view, vp, eye, screen, area) => continue,
                Some(l) => (gpu.frame - l.frame) as f32,
            };
            let share = wait / (1. + away * 0.25);
            if due.is_none_or(|(most, ..)| share > most) { due = Some((share, i, area)); }
        }
        if let Some((_, i, area)) = due { self.take(r, gpu, &self.panes[i], vp, eye, screen, area); }
        for p in &self.panes {
            let live = p.live.borrow();
            let Some(l) = live.as_ref().filter(|l| l.shown.is_some()) else { continue };
            let (v, turn) = (&p.view, upright(p.view.front).unwrap_or_default());
            let (colour, density) = fog.unwrap_or_default();
            let mut data = Vec::with_capacity(64);
            data.extend(vp.to_cols_array());
            data.extend(l.taken.unwrap_or_default().to_cols_array());
            data.extend(v.at.extend(v.side(eye)).to_array());
            data.extend((turn * Vec3::X).extend(v.lip()).to_array());
            data.extend(v.front.extend(if still { 0. } else { self.seconds }).to_array());
            data.extend([v.half.x, v.half.y, v.middle.x, v.middle.y]);
            data.extend(eye.extend(v.corner.clamp(0., v.half.min_element())).to_array());
            data.extend(v.film.extend(p.fade * p.fade * (3. - 2. * p.fade)).to_array());
            data.extend(v.back.extend(density).to_array());
            data.extend(colour.extend(p.drawn * p.drawn * (3. - 2. * p.drawn)).to_array());
            r.queue().write_buffer(&l.uniform, 0, bytemuck::cast_slice(&data));
        }
    }

    /// Draw a pane's picture anew, as `eye` sees it through the opening.
    #[allow(clippy::too_many_arguments)]
    fn take(&self, r: &Renderer, gpu: &mut Gpu, pane: &Pane, vp: Mat4, eye: Vec3, screen: Vec2, area: [Vec2; 2]) {
        let (Some(cloud), Some(portal)) = (&pane.cloud, pane.view.portal(eye)) else { return };
        let need = points(area, screen);
        let mut slot = pane.live.borrow_mut();
        if slot.as_ref().is_none_or(|l| !fits(l.side, need)) {
            let side = SIDES.into_iter().find(|&s| need <= s as f32).unwrap_or(SIDES[2]);
            let shown = slot.as_ref().and_then(|l| l.shown);
            *slot = Some(gpu.live(r.device(), side));
            slot.as_mut().unwrap().shown = shown;
        }
        let live = slot.as_mut().unwrap();
        let cut = cut(area);
        // Projected sorts the splats back to front using conventional depth.
        let forward = crate::landscape::reverse_depth(vp);
        gpu.projected.update(cloud, cut * portal.view_projection(forward), [live.side; 2], Some(portal.clip_plane()));
        live.splats.upload(r.device(), r.queue(), &gpu.projected);
        let mut encoder = r.device().create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Through an opening"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &live.picture,
                    resolve_target: None,
                    ops: w::Operations {
                        // Nothing is behind the splats here: `pane_pixel` fills in what they leave open.
                        load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            live.splats.draw(&mut pass);
        }
        r.submit(encoder.finish());
        live.taken = Some(cut * vp);
        live.eye = eye;
        live.whole = area[0].cmpgt(Vec2::NEG_ONE).all() && area[1].cmplt(Vec2::ONE).all();
        live.cloud = pane.given;
        live.frame = gpu.frame;
    }

    pub(crate) fn draw(&self, pass: &mut w::RenderPass) {
        let gpu = self.gpu.borrow();
        let Some(gpu) = gpu.as_ref() else { return };
        let mut shown: Vec<_> = self.panes.iter()
            .filter_map(|p| Some((p.live.borrow().as_ref()?.shown?, p))).collect();
        if shown.is_empty() { return; }
        shown.sort_by(|a, b| b.0.total_cmp(&a.0));
        pass.set_pipeline(&gpu.pipe);
        for (_, p) in shown {
            if let Some(l) = p.live.borrow().as_ref() {
                pass.set_bind_group(0, &l.group, &[]);
                pass.draw(0..6, 0..1);
            }
        }
    }
}

impl Gpu {
    fn new(d: &w::Device, format: w::TextureFormat, samples: u32) -> Self {
        let shader = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("Panes"),
            source: w::ShaderSource::Wgsl(include_str!("panes.wgsl").into()),
        });
        let pipe = d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("Panes"),
            layout: None,
            vertex: w::VertexState {
                module: &shader, entry_point: Some("pane_vertex"), buffers: &[], compilation_options: Default::default(),
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("pane_pixel"),
                targets: &[Some(w::ColorTargetState {
                    format, blend: Some(w::BlendState::ALPHA_BLENDING), write_mask: w::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(w::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: true,
                depth_compare: w::CompareFunction::GreaterEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: w::MultisampleState { count: samples, ..Default::default() },
            multiview: None,
            cache: None,
        });
        Self {
            pipe,
            sampler: d.create_sampler(&w::SamplerDescriptor {
                mag_filter: w::FilterMode::Linear, min_filter: w::FilterMode::Linear, ..Default::default()
            }),
            splats: SplatPass::new(d, HDR, None),
            samples, format,
            frame: 0,
            projected: Default::default(),
        }
    }
    fn live(&self, d: &w::Device, side: u32) -> Live {
        let uniform = d.create_buffer(&w::BufferDescriptor {
            label: Some("Pane"), size: 256, usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        let picture = d.create_texture(&w::TextureDescriptor {
            label: Some("Through an opening"),
            size: w::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: HDR,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }).create_view(&Default::default());
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Pane"),
            layout: &self.pipe.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                w::BindGroupEntry { binding: 1, resource: w::BindingResource::TextureView(&picture) },
                w::BindGroupEntry { binding: 2, resource: w::BindingResource::Sampler(&self.sampler) },
            ],
        });
        Live { uniform, picture, group, side, splats: self.splats.another(d), taken: None, eye: Vec3::ZERO, whole: false, cloud: 0, frame: 0, shown: None, gone: false }
    }
}

/// What is seen where splats have come to `sum`, light and cover. Side by side on one surface they
/// leave a little open between them, which is no hole: only where little covers it is `back` seen.
/// The same as in panes.wgsl.
pub fn filled(sum: Vec4, back: Vec3) -> Vec3 {
    let t = ((sum.w - 0.1) / 0.5).clamp(0., 1.);
    back.lerp(sum.truncate() / sum.w.max(0.01), t * t * (3. - 2. * t))
}
/// The colour of an opening's edge where its frame has no film: pale, as bright as the room.
pub fn pale(around: Vec3) -> Vec3 {
    vec3(0.8, 0.88, 0.92) * around
}
