//! Game-facing world scenes. See docs/WORLD-SCENES.md.
mod bindings;
#[cfg(feature = "gameplay")]
pub mod gameplay;
pub mod timeline;
pub mod session;
pub mod inspect;
use crate::{landscape::Batch, vfx::Effect};
use anyhow::{Context, Result, ensure};
pub use bindings::FrameStats;
use glam::Vec3;
use gw_audio::Clip;
pub use gw_scene::{
    graph::{Instance, Override, Scene, Transform},
    triggers::{Change, Contacts},
    world::{Handle, Object, ObjectId, Snapshot, World as Graph},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Components {
    pub mesh: Option<String>,
    pub animation: Option<Animation>,
    pub light: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rect_light: Option<Panel>,
    pub effect: Option<Particle>,
    pub audio: Option<Sound>,
    pub trigger: Option<Trigger>,
    pub solid: Option<Vec3>,
    #[cfg(feature = "gameplay")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<gw_physics::Body>,
    pub data: serde_json::Value,
}
/// Cycle prebound material or pose variants without rebuilding geometry.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Animation {
    pub frames: Vec<String>,
    pub fps: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub color: Vec3,
    pub range: f32,
    #[serde(default)]
    pub shadow: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    pub normal: Vec3,
    pub up: Vec3,
    pub size: glam::Vec2,
    pub color: Vec3,
    pub range: f32,
    #[serde(default)]
    pub two_sided: bool,
    #[serde(default)]
    pub shadow: bool,
}
impl Panel {
    fn placed(&self, t: Transform) -> crate::lights::RectLight {
        let mut light = crate::lights::RectLight::new(
            t.position,
            t.pose().vector3(self.normal),
            t.pose().vector3(self.up),
            self.size * t.scale,
            self.range * t.scale,
            self.color,
        );
        light.two_sided = self.two_sided;
        light.shadow = self.shadow;
        light
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Particle {
    pub name: String,
    #[serde(default)]
    pub target: Vec3,
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub repeat: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound {
    pub clip: String,
    pub gain: f32,
    pub near: f32,
    pub far: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    pub size: Vec3,
    pub event: String,
    pub destination: Option<String>,
}

#[derive(Default)]
pub struct Assets {
    pub meshes: BTreeMap<String, Batch>,
    pub sounds: BTreeMap<String, Clip>,
    pub effects: BTreeMap<String, Effect>,
}
fn positive(v: Vec3) -> bool {
    v.is_finite() && v.min_element() > 0.
}
pub(crate) fn validate<M>(
    meshes: &BTreeMap<String, M>,
    sounds: &BTreeMap<String, Clip>,
    effects: &mut BTreeMap<String, Effect>,
    c: &Components,
) -> Result<()> {
    if let Some(name) = &c.mesh {
        ensure!(meshes.contains_key(name), "missing mesh {name}");
    }
    if let Some(a) = &c.animation {
        ensure!(
            c.mesh.is_none() && !a.frames.is_empty() && a.fps.is_finite() && a.fps > 0.,
            "animation requires frames, positive fps and no static mesh"
        );
        for name in &a.frames {
            ensure!(meshes.contains_key(name), "missing frame {name}")
        }
    }
    if let Some(p) = &c.light {
        ensure!(
            p.color.is_finite()
                && p.color.min_element() >= 0.
                && p.range.is_finite()
                && p.range > 0.,
            "invalid light"
        );
    }
    if let Some(panel) = &c.rect_light {
        ensure!(panel.placed(Transform::default()).valid(), "invalid rectangular light");
    }
    if let Some(p) = &c.effect {
        ensure!(p.target.is_finite(), "invalid effect target");
        if !effects.contains_key(&p.name) {
            effects.insert(p.name.clone(), Effect::preset(&p.name)?);
        }
    }
    if let Some(s) = &c.audio {
        ensure!(sounds.contains_key(&s.clip), "missing sound {}", s.clip);
        ensure!(
            s.gain > 0. && s.gain <= 1. && s.near > 0. && s.far.is_finite() && s.far > s.near,
            "invalid audio range or gain"
        );
    }
    if let Some(t) = &c.trigger {
        ensure!(
            positive(t.size)
                && !t.event.is_empty()
                && t.destination.as_ref().is_none_or(|s| !s.is_empty()),
            "invalid trigger"
        );
    }
    ensure!(c.solid.is_none_or(positive), "invalid solid size");
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Contact {
    pub instance: Handle,
    pub path: String,
    pub event: String,
    pub destination: Option<String>,
}
/// Keep one observer per player. Exits retain their metadata after removal.
pub type Observer = Contacts<Contact>;

pub struct World {
    graph: Graph<Components>,
    models: Vec<Batch>,
    slots: BTreeMap<String, usize>,
    placements: Vec<Vec<[f32; 5]>>,
    sounds: BTreeMap<String, Clip>,
    effects: BTreeMap<String, Effect>,
    live: BTreeMap<Handle, BTreeMap<String, bindings::Live>>,
}
impl World {
    pub fn parse(json: &str, assets: Assets) -> Result<Self> {
        Self::new(Self::decode(json)?, assets)
    }
    fn decode(json: &str) -> Result<Scene<Components>> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        let scene = match serde_json::from_str::<Version>(json)?.version {
            1 => serde_json::from_str(json)?,
            2 => serde_json::from_str::<gw_scene::composition::Library<Components>>(json)?
                .compile().map_err(anyhow::Error::msg)?,
            other => anyhow::bail!("unsupported world version {other}"),
        };
        Ok(scene)
    }
    pub fn new(mut scene: Scene<Components>, mut assets: Assets) -> Result<Self> {
        let instances = std::mem::take(&mut scene.instances);
        for (name, nodes) in &scene.prefabs {
            let mut stack: Vec<_> = nodes.iter().collect();
            while let Some(node) = stack.pop() {
                if let Some(c) = &node.component {
                    validate(&assets.meshes, &assets.sounds, &mut assets.effects, c)
                        .with_context(|| format!("prefab {name}, node {}", node.id))?
                }
                stack.extend(&node.children);
            }
        }
        let graph = Graph::new(scene).map_err(anyhow::Error::msg)?;
        let slots = assets
            .meshes
            .keys()
            .enumerate()
            .map(|(i, name)| (name.clone(), i))
            .collect();
        let mut world = Self {
            graph,
            slots,
            placements: vec![vec![]; assets.meshes.len()],
            models: assets.meshes.into_values().collect(),
            sounds: assets.sounds,
            effects: assets.effects,
            live: BTreeMap::new(),
        };
        for instance in instances {
            world.spawn(instance)?;
        }
        Ok(world)
    }
    pub fn graph(&self) -> &Graph<Components> {
        &self.graph
    }
    /// Stage using current assets, then replace the graph. Sync before drawing again.
    pub fn restore(&mut self, snapshot: Snapshot<Components>) -> Result<()> {
        let graph = self.graph.restored(snapshot).map_err(anyhow::Error::msg)?;
        let mut effects = self.effects.clone();
        for (_, n) in graph.iter() {
            if let Some(c) = n.component() {
                validate(&self.slots, &self.sounds, &mut effects, c)
                    .with_context(|| n.path().to_owned())?;
            }
        }
        self.graph = graph;
        self.effects = effects;
        Ok(())
    }
    pub fn models(&self) -> &[Batch] {
        &self.models
    }
    pub fn spawn_at(&mut self, id: &str, prefab: &str, local: Transform) -> Result<Handle> {
        self.graph
            .spawn_at(id, prefab, local)
            .map_err(anyhow::Error::msg)
    }
    pub fn spawn(&mut self, instance: Instance<Components>) -> Result<Handle> {
        for (path, change) in &instance.overrides {
            if let Some(c) = &change.component {
                validate(&self.slots, &self.sounds, &mut self.effects, c)
                    .with_context(|| format!("{}/{path}", instance.id))?;
            }
        }
        self.graph.spawn(instance).map_err(anyhow::Error::msg)
    }
    pub fn set_local(&mut self, h: Handle, path: &str, t: Transform) -> Result<()> {
        self.graph.set_local(h, path, t).map_err(anyhow::Error::msg)
    }
    pub fn set_enabled(&mut self, h: Handle, path: &str, enabled: bool) -> Result<()> {
        self.graph
            .set_enabled(h, path, enabled)
            .map_err(anyhow::Error::msg)
    }
    /// Duplicate one live instance. Explicitly set ownership on the new copy if needed.
    pub fn duplicate(&mut self, source: Handle, name: &str) -> Result<Handle> {
        self.graph.duplicate(source, name).map_err(anyhow::Error::msg)
    }
    pub fn set_owner(&mut self, child: Handle, owner: Option<Handle>) -> Result<()> {
        self.graph.set_owner(child, owner).map_err(anyhow::Error::msg)
    }
    pub fn queue_free(&mut self, h: Handle) -> bool {
        self.graph.queue_free(h)
    }
    /// Flush at a tick boundary before syncing renderer and mixer bindings.
    pub fn flush_free(&mut self) -> Vec<ObjectId> {
        self.graph.flush_free()
    }
    pub fn despawn(&mut self, h: Handle) -> bool {
        self.graph.despawn(h)
    }
    /// Query an observer sphere against oriented boxes in local space.
    pub fn observe(
        &self,
        observer: &mut Observer,
        center: Vec3,
        radius: f32,
        emit: impl FnMut(Change<Contact>),
    ) {
        let inside = self.graph.active().filter_map(|(instance, node, c)| {
            let t = c.trigger.as_ref()?;
            let tr = node.world();
            let d = (tr.local(center).abs() - t.size * 0.5).max(Vec3::ZERO);
            (center.is_finite() && radius.is_finite() && d.length() <= radius / tr.scale).then(
                || Contact {
                    instance,
                    path: node.path().into(),
                    event: t.event.clone(),
                    destination: t.destination.clone(),
                },
            )
        });
        observer.update(inside, emit)
    }
    /// Resolve on demand so disabled or despawned destinations cannot teleport players.
    pub fn destination(&self, contact: &Contact) -> Option<Transform> {
        let source = self.graph.find(&contact.path)?;
        if !source.active()
            || self.graph.handle(contact.path.split_once('/')?.0)? != contact.instance
        {
            return None;
        }
        let target = self.graph.find(contact.destination.as_ref()?)?;
        target.active().then_some(target.world())
    }
    /// Oriented footprints for the existing movement solver, filtered by vertical overlap.
    pub fn obstacles(&self, bottom: f32, top: f32) -> impl Iterator<Item = gw_scene::Rect> + '_ {
        self.graph.active().filter_map(move |(_, n, c)| {
            let t = n.world();
            let half = c.solid? * t.scale * 0.5;
            let p = t.pose();
            (t.position.y + half.y > bottom && t.position.y - half.y < top).then(|| {
                gw_scene::Rect {
                    center: p.xz,
                    axis: p.axis(),
                    half: glam::vec2(half.x, half.z),
                }
            })
        })
    }
}
