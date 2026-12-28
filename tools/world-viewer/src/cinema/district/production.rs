//! One authored package joins the normal scene graph, material recipe,
//! runtime direction and simulation at a common integer time base.
use super::*;
use gw_audio::Clip;
use gw_scene::water::{Wake, Water};
use gw_scene::{
    agents::community::Community,
    direction::{Cue, Cursor, Script, Timeline},
    gait::rig::{Bone, humanoid::Humanoid},
};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Character {
    pub names: Vec<String>,
    pub parents: Vec<usize>,
    pub rest: Vec<Bone>,
    pub roles: [String; 15],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Production {
    pub scene: Value,
    pub materials: String,
    pub atlas: Atlas,
    pub script: Script,
    #[serde(default)]
    pub characters: BTreeMap<String, Character>,
    #[serde(default)]
    pub sounds: BTreeMap<String, String>,
    #[serde(default)]
    pub rooms: Vec<Room>,
    #[serde(default)]
    pub community: Community,
    #[serde(default)]
    pub water: Option<Water>,
    #[serde(default)]
    pub wakes: Vec<Wake>,
}
/// Persistent game state. The host retains its assets and starts new temporal
/// history, probe captures and audio voices when it loads this checkpoint.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub scene: crate::world::Snapshot<Components>,
    pub community: Community,
    pub cursor: Cursor,
    pub ticks: u64,
    pub hz: u16,
    pub wakes: Vec<Wake>,
}
pub struct Runtime {
    pub root: PathBuf,
    pub recipe: Recipe,
    pub graph: Graph<Components>,
    pub atlas: Atlas,
    pub actors: BTreeMap<String, Humanoid>,
    pub sounds: BTreeMap<String, Clip>,
    pub timeline: Timeline,
    pub cursor: Cursor,
    pub community: Community,
    pub water: Option<Water>,
    pub wakes: Vec<Wake>,
    pub rooms: Option<Rooms>,
    pub frame: Frame,
    binding: Binding,
    elapsed: u64,
}
impl Production {
    pub fn load(file: &Path) -> Result<Runtime> {
        let doc: Self = serde_json::from_slice(&std::fs::read(file)?)?;
        doc.build(file.parent().unwrap_or(Path::new(".")))
    }
    pub fn build(self, base: &Path) -> Result<Runtime> {
        let recipe_path = recipe::asset(base, &self.materials)?;
        let root = recipe_path.parent().context("no material root")?.to_owned();
        let recipe = Recipe::load(&recipe_path)?;
        let (plan, _) = recipe.compile_with_effects(Quality::Full, WORLD_EFFECTS)?;
        recipe.compile_with_effects(Quality::Economy, WORLD_EFFECTS)?;
        let mesh = MeshData::read(&root)?;
        check_slots(mesh.required_slots, &plan)?;
        self.atlas.validate((mesh.elements.len() / 4).try_into()?)?;
        let scene = match self.scene["version"].as_u64() {
            Some(1) => serde_json::from_value(self.scene)?,
            Some(2) => {
                serde_json::from_value::<gw_scene::composition::Library<Components>>(self.scene)?
                    .compile()
                    .map_err(anyhow::Error::msg)?
            }
            _ => anyhow::bail!("unsupported scene version"),
        };
        let graph = Graph::new(scene).map_err(anyhow::Error::msg)?;
        let mut sounds = BTreeMap::new();
        for (name, file) in self.sounds {
            sounds.insert(name, Clip::load(recipe::asset(base, &file)?)?);
        }
        validate_graph(&graph, &self.atlas, &sounds)?;
        let mut actors = BTreeMap::new();
        for (id, a) in self.characters {
            ensure!(graph.find(&id).is_some(), "unknown actor {id}");
            let names = a.names.iter().map(String::as_str).collect::<Vec<_>>();
            let rig = Humanoid::bind(
                &names,
                &a.parents,
                &a.rest,
                a.roles.each_ref().map(String::as_str),
            )
            .map_err(anyhow::Error::msg)?;
            actors.insert(id, rig);
        }
        for t in self.script.takes.values() {
            for (_, cue) in &t.cues {
                ensure!(
                    graph.find(cue.target()).is_some(),
                    "missing cue target {}",
                    cue.target()
                );
                if let Cue::Line { voice: clip, .. } | Cue::Sound { clip, .. } = cue {
                    ensure!(sounds.contains_key(clip), "unresolved sound {clip}");
                }
            }
        }
        self.community.validate().map_err(anyhow::Error::msg)?;
        ensure!(
            self.water.as_ref().is_none_or(Water::valid)
                && self.wakes.iter().all(|w| w.center.is_finite()
                    && w.amplitude.is_finite()
                    && w.start.is_finite()),
            "invalid water"
        );
        let rooms = if self.rooms.is_empty() {
            None
        } else {
            Some(Rooms::new(self.rooms)?)
        };
        let timeline = self.script.compile().map_err(anyhow::Error::msg)?;
        let cursor = timeline.start();
        Ok(Runtime {
            root,
            recipe,
            graph,
            atlas: self.atlas,
            actors,
            sounds,
            timeline,
            cursor,
            community: self.community,
            water: self.water,
            wakes: self.wakes,
            rooms,
            frame: Frame::default(),
            elapsed: 0,
            binding: Binding::default(),
        })
    }
}
impl Runtime {
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            scene: self.graph.snapshot(),
            community: self.community.clone(),
            cursor: self.cursor.clone(),
            ticks: self.elapsed,
            hz: self.timeline.hz(),
            wakes: self.wakes.clone(),
        }
    }
    pub fn restore(&mut self, save: Checkpoint, history: &mut History) -> Result<()> {
        ensure!(
            save.hz == self.timeline.hz()
                && save.wakes.iter().all(|w| w.center.is_finite()
                    && w.start.is_finite()
                    && w.amplitude.is_finite()),
            "invalid save timebase or wakes"
        );
        let mut test = save.cursor.clone();
        self.timeline
            .advance(&mut test, 0, None)
            .map_err(anyhow::Error::msg)?;
        save.community.validate().map_err(anyhow::Error::msg)?;
        let graph = self
            .graph
            .restored(save.scene)
            .map_err(anyhow::Error::msg)?;
        validate_graph(&graph, &self.atlas, &self.sounds)?;
        if let Some(rooms) = &mut self.rooms {
            rooms.clear()?;
        }
        self.graph = graph;
        self.wakes = save.wakes;
        self.community = save.community;
        self.elapsed = save.ticks;
        self.cursor = save.cursor;
        self.frame.time = save.ticks as f32 / save.hz as f32;
        self.binding = Binding::default();
        history.reset();
        Ok(())
    }
    pub fn ticks(&self) -> u64 {
        self.elapsed
    }
    /// Return frame-relative tick offsets for sound, animation, text and game logic.
    /// A choice consumes only ticks before the wait. Read cursor.current() for local time.
    pub fn advance(
        &mut self,
        ticks: u32,
        choice: Option<&str>,
        size: [u32; 2],
    ) -> Result<Vec<(u32, Cue)>> {
        self.advance_with(ticks, choice, size, |c| {
            c.step(&[], |_, _| true, |_, p| Some(p))
                .map_err(anyhow::Error::msg)
        })
    }
    /// Override the population step with game-specific perception and routing.
    pub fn advance_with(
        &mut self,
        ticks: u32,
        choice: Option<&str>,
        size: [u32; 2],
        mut step: impl FnMut(&mut Community) -> Result<()>,
    ) -> Result<Vec<(u32, Cue)>> {
        ensure!(
            size.into_iter().all(|v| v >= 8),
            "invalid output dimensions"
        );
        let mut next = self.cursor.clone();
        let playback = self
            .timeline
            .advance(&mut next, ticks, choice)
            .map_err(anyhow::Error::msg)?;
        let events = playback
            .events
            .into_iter()
            .map(|e| (e.after, e.cue.clone()))
            .collect::<Vec<_>>();
        let hz = u64::from(self.timeline.hz());
        let end = self
            .elapsed
            .checked_add(u64::from(ticks - playback.remaining))
            .context("clock overflow")?;
        if !self.community.people.is_empty() {
            let mut next_community = self.community.clone();
            for _ in self.elapsed / hz..end / hz {
                step(&mut next_community)?;
            }
            self.community = next_community;
        }
        self.community
            .apply(&mut self.graph)
            .map_err(anyhow::Error::msg)?;
        for (_, cue) in &events {
            if let Cue::Effect { node, enabled } = cue {
                let (id, path) = node.split_once('/').unwrap_or((node, ""));
                let h = self.graph.handle(id).context("cue target despawned")?;
                self.graph
                    .set_enabled(h, path, *enabled)
                    .map_err(anyhow::Error::msg)?;
            }
        }
        let shot = playback.camera;
        self.cursor = next;
        self.elapsed = end;
        let f = &mut self.frame;
        f.time = end as f32 / hz as f32;
        f.view = Mat4::look_at_lh(shot.eye, shot.target, Vec3::Y);
        f.projection = Mat4::perspective_lh(
            shot.fov.to_radians(),
            size[0] as f32 / size[1] as f32,
            0.015,
            1500.,
        );
        f.focus = shot.eye.distance(shot.target);
        if let Some(w) = &self.water {
            let sample = w.sample(glam::Vec2::new(shot.eye.x, shot.eye.z), f.time, &self.wakes);
            f.environment.underwater = sample.is_some_and(|x| shot.eye.y < x.level);
            if let Some(s) = sample {
                f.environment.water_level = s.level;
            }
        }
        Ok(events)
    }
    /// Call after game pose and light edits. Budget counts probe positions per frame.
    pub fn packet(
        &mut self,
        height: u32,
        depth: Option<&Pyramid>,
        budget: usize,
    ) -> Result<Packet> {
        let mut p = self
            .binding
            .sync(&self.graph, &self.atlas, &mut self.frame, height, depth)?;
        if let Some(rooms) = &mut self.rooms {
            rooms.update(&self.graph, &mut self.frame, &mut p, budget, 2, 0.35)?;
        }
        if let Some(w @ Water::Ocean { .. }) = &self.water {
            p.ocean(w)?;
        }
        for w in &self.wakes {
            if (0.0..=6.).contains(&(self.frame.time - w.start)) {
                p.wake(w.center.x, w.center.y, w.start, w.amplitude)?
            }
        }
        Ok(p)
    }
}

impl Runtime {
    /// Call at the tick returned by advance. Voice and sound cues inherit
    /// placement and distance settings from the named scene node.
    pub fn play_cue(
        &self,
        mix: &mut gw_audio::Mixer,
        cue: &Cue,
        path: Option<gw_audio::acoustics::Path>,
    ) -> Result<Option<gw_audio::VoiceId>> {
        use gw_audio::{Bus, Emitter};
        let (bus, key) = match cue {
            Cue::Sound { clip, .. } => (Bus::Effects, clip),
            Cue::Line { voice, .. } => (Bus::Voice, voice),
            _ => return Ok(None),
        };
        let node = self
            .graph
            .find(cue.target())
            .context("missing audio target")?;
        if !node.active() {
            return Ok(None);
        }
        let t = node.world();
        let settings = node.component().and_then(|c| c.audio.as_ref());
        let source = Emitter {
            position: t.position.to_array(),
            near: settings.map_or(1., |p| p.near) * t.scale,
            far: settings.map_or(32., |p| p.far) * t.scale,
        };
        let clip = self.sounds.get(key).context("missing voice asset")?;
        let id = mix
            .play_at(bus, clip, settings.map_or(1., |p| p.gain), source)
            .context("cannot start voice")?;
        if let Some(p) = path {
            if !mix.route(id, Some(p), std::time::Duration::ZERO) {
                mix.stop_voice(id, std::time::Duration::ZERO);
                anyhow::bail!("invalid acoustic path");
            }
        }
        Ok(Some(id))
    }
}
fn validate_graph(
    graph: &Graph<Components>,
    atlas: &Atlas,
    sounds: &BTreeMap<String, Clip>,
) -> Result<()> {
    let mut effects = BTreeMap::new();
    for (_, node) in graph.iter() {
        if let Some(c) = node.component() {
            let mut base = c.clone();
            if let Some(p) = base.effect.take() {
                ensure!(
                    p.target.is_finite() && atlas.effects.contains_key(&p.name),
                    "invalid emitter at {}",
                    node.path()
                );
            }
            crate::world::validate(&atlas.meshes, sounds, &mut effects, &base)
                .with_context(|| node.path().to_string())?;
        }
    }
    Ok(())
}
