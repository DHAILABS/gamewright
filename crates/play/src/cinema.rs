//! One Cinema submission path for the desktop surface, stills and movies.
//! Only screenshot and movie requests synchronize for pixel readback.
use crate::{cast::Look, world::*};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3, vec3};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc, time::Instant};
use world_viewer::{
    cinema::{
        Frame, History, PendingTiming, PipelineCache, Plan, Profiler, Recipe, Scene,
        district::{Atlas, Binding, Emitter, Resolution, Room, Rooms},
        world_effects,
    },
    materialx::Quality,
    panel::Panel,
    renderer::{Display, Renderer, splash::Splash},
    world::{Components, Graph, Transform},
};
mod mesh;
use mesh::{Batch, Layout, Nodes};

pub fn enabled(g: &Game) -> bool {
    g.look.is_some() && std::env::var("GW_RENDERER").as_deref() != Ok("software")
}
struct Prior {
    bones: Vec<Mat4>,
    deltas: Vec<Vec3>,
}
pub struct Stage {
    scene: Scene,
    plan: Plan,
    cache: PipelineCache,
    layout: Layout,
    resident: Nodes,
    base: [u32; 2],
    atlas: Atlas,
    binding: Binding,
    swaps: u64,
    origin: glam::DVec2,
    history: History,
    prior: BTreeMap<String, Prior>,
    last: Option<(u64, Vec3)>,
    pub counts: [usize; 3],
    pub uploads: u64,
    caption: String,
    budget: Resolution,
    queries: Vec<Profiler>,
    pending: std::collections::VecDeque<PendingTiming>,
    strip: image::RgbaImage,
}
impl Stage {
    fn compile(g: &Game) -> Result<Plan> {
        let look = g.look.as_ref().context("missing Cinema settings")?;
        let quality = if look.quality == "full" {
            Quality::Full
        } else {
            Quality::Economy
        };
        let recipe = Recipe::parse(
            std::str::from_utf8(&read(&g.root, &look.materials)?)?,
            &g.root,
        )?;
        let (mut plan, report) = recipe
            .compile_with_effects(quality, &world_effects(include_str!("cinema/weather.wgsl")))?;
        for (name, _) in &report.maps {
            ensure!(
                g.files.contains_key(name),
                "declare {name} in render assets"
            )
        }
        for key in look.surfaces.values() {
            ensure!(plan.materials.contains(key), "missing slot {key}")
        }
        plan.scale = look.scale;
        plan.compact_history = plan.scale < 0.85;
        Ok(plan)
    }
    fn new(r: &mut Renderer, g: &Game, cache: PipelineCache) -> Result<Self> {
        Self::build(r, g, cache, Self::compile(g)?)
    }
    fn build(r: &mut Renderer, g: &Game, mut cache: PipelineCache, plan: Plan) -> Result<Self> {
        let look = g.look.as_ref().context("missing Cinema settings")?;
        let mut core = Batch::permanent(g, &plan)?;
        let base = core.end();
        let props = Batch::scenery(g, &plan, base)?;
        let layout = Layout::new(g, &core.instances, &props.instances)?;
        core.atlas.meshes.extend(props.atlas.meshes);
        core.vertices.extend(props.vertices);
        core.indices.extend(props.indices);
        core.atlas.validate(core.end()[1])?;
        let old = r.extent();
        r.resize_frame(look.size[0], look.size[1]);
        let result =
            Scene::from_buffers(r, &mut cache, &plan, &g.root, core.vertices, core.indices);
        if result.is_err() {
            r.resize_frame(old.width, old.height);
        }
        let queries = if look.target_ms.is_some() {
            (0..3)
                .filter_map(|_| Profiler::new(r.device(), r.queue()))
                .collect()
        } else {
            vec![]
        };
        Ok(Self {
            scene: result?,
            queries,
            pending: Default::default(),
            budget: Default::default(),
            cache,
            plan,
            layout,
            resident: core.instances,
            base,
            atlas: core.atlas,
            binding: Default::default(),
            swaps: g.pages.stats().swaps,
            origin: g.state.origin,
            history: Default::default(),
            prior: BTreeMap::new(),
            last: None,
            counts: [0; 3],
            uploads: 1,
            caption: String::new(),
            strip: Default::default(),
        })
    }
    fn reset(&mut self) {
        self.binding = Binding::default();
        self.history.reset();
        self.prior.clear();
        self.last = None;
    }
    fn sync(&mut self, r: &mut Renderer, g: &Game) -> Result<()> {
        if self.origin != g.state.origin {
            *self = Self::new(r, g, self.cache.clone())?;
        } else if self.swaps != g.pages.stats().swaps {
            let batch = Batch::scenery(g, &self.plan, self.base)?;
            let layout = Layout::new(g, &self.resident, &batch.instances)?;
            self.scene
                .replace_tail(&self.plan, self.base, batch.vertices, batch.indices)?;
            self.atlas.meshes.retain(|k, _| !k.starts_with("page-"));
            self.atlas.meshes.extend(batch.atlas.meshes);
            self.layout = layout;
            self.swaps = g.pages.stats().swaps;
            self.uploads += 1;
            self.reset();
        }
        self.layout.update(g, &self.resident)
    }
    fn render(
        &mut self,
        r: &mut Renderer,
        g: &Game,
        orbit: f32,
        prof: Option<&Profiler>,
    ) -> Result<()> {
        self.sync(r, g)?;
        let look = g.look.as_ref().unwrap();
        let (mut f, eye) = frame(g, look, orbit)?;
        if self
            .last
            .is_some_and(|(t, p)| t > g.state.tick || g.state.tick - t > 7 || p.distance(eye) > 1.8)
        {
            self.reset()
        }
        let h = (look.size[1] as f32 * self.plan.scale) as u32;
        let mut packet = self
            .binding
            .sync(&self.layout.graph, &self.atlas, &mut f, h, None)?;
        if let Some(ref mut rooms) = self.layout.rooms {
            rooms.update(
                &self.layout.graph,
                &mut f,
                &mut packet,
                1,
                2,
                if self.last.is_none() { 1. } else { 0.32 },
            )?;
        }
        for (id, path) in &self.layout.actors {
            if !self.layout.graph.find(path).is_some_and(|n| n.active()) {
                self.prior.remove(id);
                continue;
            }
            let live = &g.state.cast[id];
            let pose = live.pose.as_ref().context("unsampled actor")?;
            let asset = &g.cast.actors[&look.actors[id]];
            let deltas = if eye.distance(live.root.at) < 9. && asset.rig.count > 0 {
                asset
                    .rig
                    .expression(pose, &asset.shapes)
                    .context("face target mismatch")?
            } else {
                vec![]
            };
            let prior = self.prior.get(id);
            packet.morphed_pose(
                path,
                &pose.bones,
                prior.map(|p| p.bones.as_slice()),
                &deltas,
                prior
                    .filter(|p| p.deltas.len() == deltas.len())
                    .map(|p| p.deltas.as_slice()),
            )?;
            self.prior.insert(
                id.clone(),
                Prior {
                    bones: pose.bones.clone(),
                    deltas,
                },
            );
        }
        self.counts = packet.counts();
        self.scene.place_world(&packet)?;
        let params = self.history.encode(&f, 0, look.size);
        let mut enc = r.device().create_command_encoder(&Default::default());
        self.scene.encode(
            r.queue(),
            &mut enc,
            r.color_target(),
            &params,
            prof.map(Profiler::query),
        );
        if let Some(p) = prof {
            p.resolve(&mut enc)
        }
        r.queue().submit([enc.finish()]);
        self.last = Some((g.state.tick, eye));
        Ok(())
    }
    fn live(&mut self, r: &mut Renderer, g: &Game, orbit: f32) -> Result<()> {
        let look = g.look.as_ref().unwrap();
        if let Some(target) = look.target_ms {
            r.device().poll(wgpu::Maintain::Poll);
            while let Some(job) = self.pending.pop_front() {
                match job.poll()? {
                    Err(job) => {
                        self.pending.push_front(job);
                        break;
                    }
                    Ok((profiler, timing)) => {
                        self.queries.push(profiler);
                        if let Some(s) =
                            self.budget
                                .sample(timing.total() as f32, target, self.plan.scale)
                        {
                            let next = s.clamp(0.4, look.scale);
                            if (next - self.plan.scale).abs() >= 0.01 {
                                self.scene.rescale(
                                    &mut self.plan,
                                    &self.cache,
                                    &g.root,
                                    &mut self.history,
                                    next,
                                )?;
                                self.reset();
                            }
                        }
                    }
                }
            }
        }
        let query = self.queries.pop();
        self.render(r, g, orbit, query.as_ref())?;
        if let Some(profiler) = query {
            self.pending.push_back(profiler.defer())
        }
        Ok(())
    }
    fn hud(&mut self, r: &Renderer, g: &Game) {
        let w = r.extent().width;
        let h = r.extent().height;
        let status = if g.state.flags.contains(&g.config.finish) {
            "Signal lit"
        } else if g.rain() {
            "Rain"
        } else {
            "Clear"
        };
        let action = if !g.state.message.is_empty() {
            g.state.message.clone()
        } else if g.state.carried.is_some() {
            "E   Put down".into()
        } else {
            g.nearest().map_or_else(
                || "WASD   Move      Q / Z   Orbit      E   Interact".into(),
                |id| format!("E   {id}"),
            )
        };
        let caption = format!(
            "{}      /      HP {}      /      {}         {}",
            g.config.title, g.state.hp, status, action
        );
        if self.caption != caption {
            let mut panel = Panel::<()>::new(
                image::RgbaImage::from_pixel(w, 34, image::Rgba([17, 25, 32, 255])),
                [0, 0],
            );
            panel.text(
                [5, 0, w - 10, 34],
                &caption,
                (w as f32 / 62.).clamp(9., 17.),
                [250, 224, 176, 255],
                true,
            );
            self.strip = panel.pixels;
            self.caption = caption;
        }
        r.frame_strip(&self.strip, h - 34);
    }
}
fn frame(g: &Game, l: &Look, orbit: f32) -> Result<(Frame, Vec3)> {
    let mut f = Frame::default();
    let s = &g.state;
    f.actor = s.cast["player"].root.at;
    f.speed = s.body.performance.velocity.length();
    f.time = s.tick as f32 / 60.;
    f.rain = if g.rain() { 0.31 } else { 0. };
    let target = f.actor + Vec3::Y * 0.84;
    let (sn, cs) = orbit.sin_cos();
    let (up, flat) = l.elevation.sin_cos();
    let eye = target + vec3(sn * flat, up, cs * flat) * l.distance;
    f.view = Mat4::look_at_lh(eye, target, Vec3::Y);
    ensure!(
        f.set_lens(
            l.focal_mm,
            24.,
            4.,
            l.distance,
            l.size[0] as f32 / l.size[1] as f32,
            [0.035, 260.]
        ),
        "invalid lens"
    );
    // World +X is screen right for the default camera on the +Z side.
    f.projection.x_axis.x *= -1.;
    let env = &mut f.environment;
    env.toward_sun = vec3(-0.71, 0.67, 0.35).normalize();
    env.sunlight = l.sun * (1. - 1.36 * f.rain);
    env.sky = l.sky;
    env.contact_length = 0.18;
    env.skin_radius = 0.006;
    env.exposure_ev = l.exposure;
    env.bloom = l.bloom;
    env.cloud_cover = f.rain;
    env.fog_density = l.fog * (1. + f.rain);
    env.vignette = 0.36;
    env.water_level = 0.;
    f.parameters = [
        f.rain,
        f.speed,
        f.time,
        if s.flags.contains(&g.config.finish) {
            1.
        } else {
            0.
        },
    ];
    let sun_center = f.actor.round();
    f.light_view_projection = Mat4::orthographic_lh(-13., 13., -13., 13., 0.01, 64.)
        * Mat4::look_at_lh(sun_center + env.toward_sun * 29., sun_center, Vec3::Y);
    Ok((f, eye))
}

type Update = std::thread::JoinHandle<Result<Option<(BTreeMap<String, String>, Plan)>>>;

/// A data-only check can compile a recipe, validate the material assignments
/// and check the atlas without opening a surface or requesting a device.
pub fn validate(g: &Game) -> Result<()> {
    let plan = Stage::compile(g)?;
    let core = Batch::permanent(g, &plan)?;
    let props = Batch::scenery(g, &plan, core.end())?;
    Layout::new(g, &core.instances, &props.instances)?;
    Ok(())
}
pub struct Window {
    opening: Option<Splash>,
    update: Option<Update>,
    screen: Display,
    stage: Stage,
}
impl Window {
    pub(crate) fn seek(&mut self) {
        self.stage.reset();
        self.screen.renderer.reset_history();
    }
    pub fn new(w: Arc<winit::window::Window>, g: &Game) -> Result<Self> {
        let mut screen = pollster::block_on(Display::synced(w))?;
        let stage = Stage::new(&mut screen.renderer, g, PipelineCache::default())?;
        Ok(Self {
            opening: Splash::asked(&screen.renderer, screen.config.format),
            screen,
            stage,
            update: None,
        })
    }
    /// Draw the opening page. False once the game can start.
    pub(crate) fn opening(&mut self) -> Result<bool> {
        let Some(page) = &mut self.opening else {
            return Ok(false);
        };
        let Some(frame) = self.screen.acquire()? else {
            return Ok(true);
        };
        if page.draw(&self.screen.renderer, &frame.texture) {
            frame.present();
            return Ok(true);
        }
        self.opening = None;
        Ok(false)
    }
    /// Skip the opening page. True if it was showing.
    pub(crate) fn skip(&mut self) -> bool {
        self.opening.take().is_some()
    }
    pub fn present(&mut self, g: &Game, orbit: f32) -> Result<bool> {
        let Some(frame) = self.screen.acquire()? else {
            return Ok(false);
        };
        let r = &mut self.screen.renderer;
        self.stage.live(r, g, orbit)?;
        self.stage.hud(r, g);
        let mut enc = r.device().create_command_encoder(&Default::default());
        r.present_frame(&mut enc, &frame.texture);
        r.queue().submit([enc.finish()]);
        frame.present();
        Ok(true)
    }
    /// Hash and compile away from the presentation thread. Recheck the
    /// candidate on publish, preserving the current tick and in-flight pose.
    pub fn watch(&mut self, g: &mut Game, check: bool) -> Result<()> {
        if self.update.as_ref().is_some_and(|task| task.is_finished()) {
            let prepared = self
                .update
                .take()
                .unwrap()
                .join()
                .map_err(|_| anyhow::anyhow!("shader worker stopped"))??;
            if let Some((files, plan)) = prepared {
                g.refresh_with(|next| {
                    ensure!(next.files == files, "superseded shader edit");
                    self.stage = Stage::build(
                        &mut self.screen.renderer,
                        next,
                        self.stage.cache.clone(),
                        plan,
                    )?;
                    Ok(())
                })?;
            }
        }
        if check && self.update.is_none() {
            let files = g.files.clone();
            let root = g.root.clone();
            let cache = self.stage.cache.clone();
            let device = self.screen.renderer.device().clone();
            self.update = Some(
                std::thread::Builder::new()
                    .name("world materials".into())
                    .spawn(move || {
                        use sha2::{Digest, Sha256};
                        for (path, hash) in files {
                            if format!("{:x}", Sha256::digest(read(&root, &path)?)) != hash {
                                let next = Game::open(&root)?;
                                next.validate_pages()?;
                                let plan = Stage::compile(&next)?;
                                cache.prewarm(&device, &plan)?;
                                return Ok(Some((next.files, plan)));
                            }
                        }
                        Ok(None)
                    })?,
            );
        }
        Ok(())
    }
    pub fn reload(&mut self, g: &Game) -> Result<()> {
        self.stage = Stage::new(&mut self.screen.renderer, g, self.stage.cache.clone())?;
        Ok(())
    }
    pub fn drain(mut self) {
        if let Some(job) = self.update.take() {
            let _ = job.join();
        }
        self.screen.renderer.device().poll(wgpu::Maintain::Wait);
    }
    pub fn resize(&mut self, size: winit::dpi::PhysicalSize<u32>) -> Result<()> {
        self.screen.resize(size)
    }
}
pub struct Offscreen {
    r: Renderer,
    stage: Stage,
}
impl Offscreen {
    pub fn new(g: &Game) -> Result<Self> {
        let mut r = Renderer::headless()?;
        let stage = Stage::new(&mut r, g, PipelineCache::default())?;
        Ok(Self { r, stage })
    }
    pub fn capture(&mut self, g: &Game, profile: bool) -> Result<(Vec<u8>, serde_json::Value)> {
        let r = &mut self.r;
        let profiler = if profile {
            Profiler::new(r.device(), r.queue())
        } else {
            None
        };
        let begin = Instant::now();
        self.stage
            .render(r, g, crate::view::Camera::default().yaw, profiler.as_ref())?;
        let submitted = begin.elapsed().as_micros();
        let gpu = profiler.map(|mut p| p.finish(r.device())).transpose()?;
        self.stage.hud(r, g);
        let image = r.readback()?;
        let report = json!({
            "renderer":"cinema",
            "cpu_submit_us":submitted,
            "gpu_ms":gpu.as_ref().map(|t|t.total()),
            "passes":PASSES,
            "pass_ms":gpu.map(|p|p.ms),
            "draw_us":begin.elapsed().as_micros(),
            "size":g.look.as_ref().unwrap().size,
            "scale":self.stage.plan.scale,
            "instances":self.stage.counts[0],
            "batches":self.stage.counts[1],
            "geometry_uploads":self.stage.uploads
        });
        Ok((image.into_raw(), report))
    }
}
use world_viewer::cinema::PASSES;

#[cfg(test)]
impl Offscreen {
    pub(super) fn reload(&mut self, g: &Game) -> Result<()> {
        self.stage = Stage::new(&mut self.r, g, self.stage.cache.clone())?;
        Ok(())
    }
    pub(super) fn test_resolution(&mut self, g: &Game) -> Result<f32> {
        for _ in 0..10 {
            self.stage.live(&mut self.r, g, 0.3)?;
            self.r.device().poll(wgpu::Maintain::Wait);
        }
        Ok(self.stage.plan.scale)
    }
    pub(super) fn hits(&self) -> u64 {
        self.stage.cache.hits_and_misses().0
    }
    pub(super) fn uploads(&self) -> u64 {
        self.stage.uploads
    }
    pub(super) fn measure(&mut self, g: &Game) -> Result<(f64, f64)> {
        let mut p =
            Profiler::new(self.r.device(), self.r.queue()).context("timestamp queries required")?;
        let start = Instant::now();
        self.stage
            .render(&mut self.r, g, crate::view::Camera::default().yaw, Some(&p))?;
        let cpu = start.elapsed().as_secs_f64() * 1000.;
        let timing = p.finish(self.r.device())?;
        Ok((cpu, timing.total()))
    }
}
