//! Fixed tick world scenes. Implement Rules and launch `desktop::play::<Runtime<MyRules>>()`.
//! The simulation, including animation clocks and contacts, is independent of the GPU.
use super::{
    timeline::{Bookmark, Player, Timeline},
    *,
};
use crate::{
    desktop::{Game, Input, Quality, Retention},
    landscape::{Landscape, Rig},
    overlay::{Overlay, srgb},
    renderer::Renderer,
};
use anyhow::bail;
use audio::{Bus, Mixer, Output};
pub use gw_audio as audio;
pub use gw_physics as physics;
use physics::{
    ContactEvent, Shape,
    scene::{Checkpoint, Simulation},
};
use serde_json::{Value, json};
use std::{collections::VecDeque, time::Duration};
const STEP: Duration = Duration::from_nanos(16_666_667);
const CUE_WINDOW: u64 = 180;

pub trait Rules: Sized + Serialize + serde::de::DeserializeOwned {
    const NAME: &'static str;
    /// A version 1 scene or a version 2 composition.
    const SCENE: &'static str;
    fn camera() -> Result<Rig>;
    fn start(sim: &mut Sim) -> Result<Self>;
    fn load(r: &mut Renderer, q: Quality) -> Result<(Landscape, Assets)>;
    /// Map instance names to animation documents. Drivers bind to stable owners.
    fn clips() -> Result<BTreeMap<String, Timeline>> {
        Ok(BTreeMap::new())
    }
    fn before(&mut self, _sim: &mut Sim, _input: &Input) -> Result<()> {
        Ok(())
    }
    fn after(&mut self, _sim: &mut Sim) -> Result<()> {
        Ok(())
    }
    fn observe(&self, sim: &Sim) -> Value;
    fn hud(&self, _sim: &Sim, _ui: &mut Overlay) {}
    fn edit(&mut self, _sim: &mut Sim, _path: &str, _value: Value) -> Result<()> {
        bail!("no editable fields")
    }
    fn diagnostics(&self, _sim: &Sim) -> Value {
        Value::Null
    }
    fn retention() -> Retention {
        Retention::default()
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Marker {
    pub owner: String,
    pub state: String,
    pub event: String,
    pub data: Value,
}
#[derive(Serialize, Deserialize, Clone)]
struct Cue {
    tick: u64,
    from: Vec3,
    to: Vec3,
    effect: Option<String>,
    sound: Option<String>,
    seed: u32,
}
pub struct Sim {
    pub world: World,
    pub camera: Rig,
    pub tick: u64,
    pub physics: Simulation,
    pub players: BTreeMap<String, Player>,
    pub contacts: Vec<ContactEvent>,
    pub markers: Vec<Marker>,
    cues: VecDeque<Cue>,
}
impl Sim {
    fn empty<R: Rules>() -> Result<Self> {
        let graph = Graph::new(World::decode(R::SCENE)?).map_err(anyhow::Error::msg)?;
        let world = World {
            graph,
            slots: Default::default(),
            models: vec![],
            placements: vec![],
            sounds: Default::default(),
            effects: Default::default(),
            live: Default::default(),
        };
        Ok(Self {
            world,
            camera: R::camera()?,
            tick: 0,
            physics: Simulation::default(),
            players: BTreeMap::new(),
            contacts: vec![],
            markers: vec![],
            cues: VecDeque::new(),
        })
    }
    /// Spawn an instance with component overrides. The view checks asset
    /// references against its own registry before issuing any draw.
    pub fn spawn(&mut self, instance: Instance<Components>) -> Result<Handle> {
        self.world.graph.spawn(instance).map_err(anyhow::Error::msg)
    }
    pub fn handle(&self, id: &str) -> Result<Handle> {
        self.world
            .graph
            .handle(id)
            .with_context(|| format!("unknown instance {id}"))
    }
    pub fn at(&self, path: &str) -> Result<Transform> {
        self.world
            .graph
            .find(path)
            .map(Object::world)
            .with_context(|| format!("unknown path {path}"))
    }
    pub fn signal(&mut self, owner: &str, event: &str, fade: Duration) -> Result<bool> {
        self.players
            .get_mut(owner)
            .context("missing animation")?
            .signal(&mut self.world, event, fade)
    }
    /// Cues survive skipped renders. Only visual cues are reconstructed on seek.
    pub fn cue(
        &mut self,
        from: Vec3,
        to: Vec3,
        effect: Option<&str>,
        sound: Option<&str>,
        seed: u32,
    ) -> Result<()> {
        ensure!(
            from.is_finite() && to.is_finite() && (effect.is_some() || sound.is_some()),
            "invalid gameplay cue"
        );
        if self.cues.len() == 1024 {
            self.cues.pop_front();
        }
        self.cues.push_back(Cue {
            tick: self.tick,
            from,
            to,
            effect: effect.map(str::to_owned),
            sound: sound.map(str::to_owned),
            seed,
        });
        Ok(())
    }
    fn remove_unbound(&mut self) {
        self.players.retain(|_, p| p.bound_to(&self.world));
    }
    fn update(&mut self) -> Result<()> {
        self.markers.clear();
        self.remove_unbound();
        for (name, player) in &mut self.players {
            player.advance(&mut self.world, STEP, |e| {
                self.markers.push(Marker {
                    owner: name.clone(),
                    state: e.state,
                    event: e.marker.event,
                    data: e.marker.data,
                });
            })?;
        }
        self.contacts = self
            .physics
            .tick_with(&mut self.world.graph, |c| c.body.as_ref())
            .map_err(anyhow::Error::msg)?;
        Ok(())
    }
    fn debug(&self) -> Value {
        let players = self
            .players
            .iter()
            .map(|(name, p)| {
                (
                    name,
                    json!({"state":p.state(),"seconds":p.seconds(),"finished":p.finished()}),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let shapes = self
            .world
            .graph
            .active()
            .filter_map(|(_, n, c)| Some((n.path(), c.body.as_ref()?)))
            .collect::<BTreeMap<_, _>>();
        json!({"tick":self.tick,"camera":self.camera,"nodes":self.world.inspect("").collect::<Vec<_>>(),
            "animation":players,"markers":self.markers,"contacts":self.contacts,"bodies":self.physics.world().states(),
            "colliders":shapes,"recent_cues":self.cues})
    }
}
#[derive(Serialize, Deserialize)]
struct Save<R> {
    rules: R,
    tick: u64,
    scene: Snapshot<Components>,
    camera: Rig,
    physics: Checkpoint,
    contacts: Vec<ContactEvent>,
    markers: Vec<Marker>,
    players: BTreeMap<String, Bookmark>,
    cues: VecDeque<Cue>,
}
pub struct Runtime<R> {
    pub rules: R,
    pub sim: Sim,
}
pub struct View {
    pub stage: Landscape,
    bindings: World,
    offline: Mixer,
    device: Option<Output>,
    visual: Option<u64>,
    audio: Option<u64>,
    debug: bool,
    suspended: bool,
}
impl View {
    fn cues(&mut self, sim: &Sim) -> Result<()> {
        if self.suspended {
            return Ok(());
        }
        for c in sim
            .cues
            .iter()
            .filter(|c| self.audio.is_none_or(|t| c.tick > t))
        {
            if let Some(key) = &c.sound {
                let clip = self
                    .bindings
                    .sounds
                    .get(key)
                    .with_context(|| format!("unknown sound {key}"))?;
                if let Some(out) = &self.device {
                    out.mixer().play(Bus::Effects, clip, 1.)
                } else {
                    self.offline.play(Bus::Effects, clip, 1.)
                }
            }
        }
        self.audio = Some(sim.tick);
        Ok(())
    }
    fn sync(&mut self, sim: &Sim, r: &Renderer) -> Result<()> {
        let graph = sim.world.graph();
        for (_, node, c) in graph.active() {
            validate(
                &self.bindings.slots,
                &self.bindings.sounds,
                &mut self.bindings.effects,
                c,
            )
            .with_context(|| node.path().to_owned())?;
        }
        let delta = sim.tick.saturating_sub(self.visual.unwrap_or(0));
        // Schedule bursts at their simulation tick, including when a render
        // covers multiple updates. Rebuild at most three seconds on a cut.
        let from = self
            .visual
            .map_or(sim.tick.saturating_sub(CUE_WINDOW), |t| t + 1);
        for tick in from..=sim.tick {
            if tick > 0 {
                self.stage.vfx.advance(1. / 60.);
            }
            for cue in sim.cues.iter().filter(|c| c.tick == tick) {
                if let Some(key) = &cue.effect {
                    if !self.bindings.effects.contains_key(key) {
                        self.bindings
                            .effects
                            .insert(key.clone(), Effect::preset(key)?);
                    }
                    self.stage.vfx.play_cue(
                        &self.bindings.effects[key],
                        cue.from,
                        cue.to,
                        cue.seed,
                    );
                }
            }
        }
        self.visual = Some(sim.tick);
        self.cues(sim)?;
        let mut output = self.device.as_ref().map(Output::mixer);
        let mixer = output.as_deref_mut().unwrap_or(&mut self.offline);
        self.bindings.sync_source(
            r,
            &mut self.stage,
            mixer,
            Duration::from_secs_f64(delta as f64 / 60.),
            Some(graph),
        );
        Ok(())
    }
}

impl<R: Rules> Game for Runtime<R> {
    const NAME: &'static str = R::NAME;
    type View = View;
    fn start() -> Result<Self> {
        let mut sim = Sim::empty::<R>()?;
        for (name, clip) in R::clips()? {
            let h = sim.handle(&name)?;
            sim.players.insert(name, clip.bind(&mut sim.world, h)?);
        }
        let rules = R::start(&mut sim)?;
        Ok(Self { sim, rules })
    }
    fn tick(&mut self, input: &Input) -> Result<()> {
        let s = &mut self.sim;
        s.tick += 1;
        while s.cues.front().is_some_and(|c| s.tick - c.tick > CUE_WINDOW) {
            s.cues.pop_front();
        }
        self.rules.before(s, input)?;
        s.update()?;
        self.rules.after(s)?;
        s.world.flush_free();
        s.remove_unbound();
        Ok(())
    }
    fn retention() -> Retention {
        R::retention()
    }
    fn observe(&self) -> Value {
        self.rules.observe(&self.sim)
    }
    fn debug(&self) -> Value {
        let mut v = self.sim.debug();
        v["game"] = self.rules.diagnostics(&self.sim);
        v
    }
    fn pick(&self, at: [f32; 2]) -> Value {
        let Some(ray) = self.sim.camera.ray(at.into()) else {
            return Value::Null;
        };
        let nearest = self
            .sim
            .world
            .graph
            .active()
            .filter_map(|(_, n, c)| {
                let t = n.world();
                let shape = c.body.as_ref()?.shape;
                let rotated = crate::landscape::Ray {
                    origin: t.local(ray.origin),
                    direction: (t.local(ray.origin + ray.direction) - t.local(ray.origin))
                        .normalize_or_zero(),
                    length: ray.length / t.scale,
                };
                let d = match shape {
                    Shape::Box { size } => {
                        let h = Vec3::from(size) * 0.5;
                        rotated.bounds(-h, h)
                    }
                    Shape::Sphere { radius } => rotated.sphere(Vec3::ZERO, radius),
                    Shape::Capsule { radius, height } => {
                        let h = Vec3::new(radius, height * 0.5, radius);
                        rotated.bounds(-h, h)
                    }
                }?;
                Some((n.path(), d * t.scale))
            })
            .min_by(|x, y| x.1.total_cmp(&y.1));
        json!({"nearest_bounds":nearest,"ground":ray.plane(0.)})
    }
    fn edit(&mut self, path: &str, v: Value) -> Result<()> {
        self.rules.edit(&mut self.sim, path, v)
    }
    fn checkpoint(&self) -> Result<Option<Vec<u8>>> {
        let s = &self.sim;
        let players = s
            .players
            .iter()
            .map(|(k, p)| Ok((k.clone(), p.bookmark(&s.world)?)))
            .collect::<Result<_>>()?;
        Ok(Some(serde_json::to_vec(&Save {
            tick: s.tick,
            scene: s.world.graph.snapshot(),
            camera: s.camera,
            physics: s
                .physics
                .checkpoint(s.world.graph())
                .map_err(anyhow::Error::msg)?,
            players,
            rules: &self.rules,
            contacts: s.contacts.clone(),
            markers: s.markers.clone(),
            cues: s.cues.clone(),
        })?))
    }
    fn restore(bytes: &[u8]) -> Result<Self> {
        let snapshot: Save<R> = serde_json::from_slice(bytes)?;
        let mut sim = Sim::empty::<R>()?;
        sim.world
            .graph
            .restore(snapshot.scene)
            .map_err(anyhow::Error::msg)?;
        sim.physics =
            Simulation::restore(snapshot.physics, sim.world.graph()).map_err(anyhow::Error::msg)?;
        ensure!(
            sim.physics.world().tick() == snapshot.tick,
            "simulation clocks disagree"
        );
        sim.camera = snapshot.camera;
        sim.contacts = snapshot.contacts;
        sim.markers = snapshot.markers;
        sim.tick = snapshot.tick;
        sim.cues = snapshot.cues;
        let clips = R::clips()?;
        for (key, b) in snapshot.players {
            let clip = clips.get(&key).context("missing restored animation")?;
            sim.players.insert(key, clip.resume(&mut sim.world, b)?);
        }
        Ok(Self {
            sim,
            rules: snapshot.rules,
        })
    }
    fn load(r: &mut Renderer, q: Quality) -> Result<View> {
        let (stage, assets) = R::load(r, q)?;
        Ok(View {
            stage,
            bindings: World::parse(R::SCENE, assets)?,
            offline: Mixer::default(),
            device: if r.is_live() {
                Output::open(R::NAME).ok()
            } else {
                None
            },
            visual: None,
            audio: None,
            debug: false,
            suspended: false,
        })
    }
    fn diagnostics(v: &mut View, enabled: bool) {
        v.debug = enabled;
    }
    fn suspended(v: &mut View, paused: bool) {
        if paused != v.suspended
            && let Some(out) = &v.device
        {
            out.mixer()
                .master(if paused { 0. } else { 1. }, Duration::ZERO);
        }
        v.suspended = paused;
    }
    fn on_seek(&self, v: &mut View, _: &mut Renderer) -> Result<()> {
        v.visual = None;
        v.audio = Some(self.sim.tick);
        v.stage.vfx.clear();
        v.bindings.live.clear();
        v.offline = Mixer::default();
        if let Some(out) = &v.device {
            let mut mixer = out.mixer();
            *mixer = Mixer::default();
            if v.suspended {
                mixer.master(0., Duration::ZERO);
            }
        }
        Ok(())
    }
    fn draw(&self, v: &mut View, r: &mut Renderer, target: Option<&wgpu::Texture>) -> Result<()> {
        v.sync(&self.sim, r)?;
        let rig = self.sim.camera;
        v.stage.draw(
            r,
            target,
            rig.target(),
            rig.camera(v.bindings.models()),
            |ui| {
                self.rules.hud(&self.sim, ui);
                if v.debug {
                    wireframe(&self.sim, ui);
                }
            },
        );
        Ok(())
    }
    fn capture_audio(&mut self, v: &mut View, stereo: &mut [[i16; 2]]) -> Result<()> {
        v.cues(&self.sim)?;
        v.offline.render(stereo);
        Ok(())
    }
}
fn wireframe(sim: &Sim, ui: &mut Overlay) {
    for (_, node, c) in sim.world.graph.active() {
        let Some(b) = &c.body else { continue };
        let color = srgb(if b.sensor { 0xffb52e } else { 0x48eaff });
        let t = node.world();
        let mut line = |a, b| {
            if let (Some(a), Some(b)) = (ui.visible(t.point(a)), ui.visible(t.point(b))) {
                ui.line(a, b, 1.6, color, 0.95);
            }
        };
        match b.shape {
            Shape::Box { size } => {
                let h = Vec3::from(size) * 0.5;
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    for a in [-1., 1.] {
                        for b in [-1., 1.] {
                            let p = (axis.yzx() * a + axis.zxy() * b) * h;
                            line(p - axis * h, p + axis * h);
                        }
                    }
                }
            }
            shape => {
                let (r, h) = match shape {
                    Shape::Sphere { radius } => (radius, 0.),
                    Shape::Capsule { radius, height } => (radius, height * 0.5 - radius),
                    _ => unreachable!(),
                };
                for (x, y) in [(Vec3::X, Vec3::Y), (Vec3::Z, Vec3::Y), (Vec3::X, Vec3::Z)] {
                    let point = |i| {
                        let (a, b) = (i as f32 * std::f32::consts::TAU / 32.).sin_cos();
                        x * a * r + y * b * r + Vec3::Y * h * (y.y * b).signum()
                    };
                    for i in 0..32 {
                        line(point(i), point(i + 1));
                    }
                }
            }
        }
    }
}
use glam::Vec3Swizzles;
