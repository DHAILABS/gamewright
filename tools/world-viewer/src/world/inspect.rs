//! Explicit debug inspection. No scene data is recorded unless the host requests it.
use super::{FrameStats, ObjectId, Transform, World};
use crate::{landscape::Landscape, paint::tile_stats, renderer::Renderer, timing::FrameTrace};
use serde::Serialize;

#[derive(Serialize, Debug)]
pub struct Node<'a> {
    pub path: &'a str,
    pub id: ObjectId,
    pub owner: Option<ObjectId>,
    pub prefab: &'a str,
    pub active: bool,
    pub enabled: bool,
    pub local: Transform,
    pub world: Transform,
    pub components: Vec<&'static str>,
}
#[derive(Serialize, Debug, Default)]
pub struct Census {
    pub nodes: usize,
    pub active: usize,
    pub instances: usize,
    pub placements: usize,
    pub bindings: usize,
    pub stale: Vec<String>,
    pub textures: usize,
    pub particles: usize,
    pub systems: usize,
    pub voices: usize,
    pub lights: usize,
    pub pending: usize,
}
impl Census {
    pub fn trace(&self, trace: &mut FrameTrace) {
        for (key, count) in [
            ("world_nodes", self.nodes),
            ("world_active", self.active),
            ("world_instances", self.instances),
            ("world_placements", self.placements),
            ("world_bindings", self.bindings),
            ("world_stale", self.stale.len()),
            ("renderer_tiles", self.textures),
            ("stage_particles", self.particles),
            ("stage_systems", self.systems),
            ("world_voices", self.voices),
            ("world_lights", self.lights),
            ("world_pending", self.pending),
        ] {
            trace.counter(key, count)
        }
    }
    /// Call after World::clear. Global renderer textures and other systems
    /// sharing the same landscape may remain resident.
    pub fn released(&self) -> bool {
        self.nodes == 0
            && self.bindings == 0
            && self.placements == 0
            && self.voices == 0
            && self.lights == 0
            && self.pending == 0
    }
}
impl World {
    /// Exact path or subtree. Empty path enumerates the complete scene.
    pub fn inspect<'a>(&'a self, root: &'a str) -> impl Iterator<Item = Node<'a>> + 'a {
        self.graph
            .iter()
            .filter(move |(_, n)| {
                root.is_empty()
                    || n.path() == root
                    || n.path()
                        .strip_prefix(root)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .map(|(h, n)| {
                let mut components = vec![];
                if let Some(c) = n.component() {
                    for (name, has) in [
                        #[cfg(feature = "gameplay")]
                        ("body", c.body.is_some()),
                        ("mesh", c.mesh.is_some()),
                        ("animation", c.animation.is_some()),
                        ("light", c.light.is_some()),
                        ("rect_light", c.rect_light.is_some()),
                        ("effect", c.effect.is_some()),
                        ("audio", c.audio.is_some()),
                        ("trigger", c.trigger.is_some()),
                        ("solid", c.solid.is_some()),
                        ("data", !c.data.is_null()),
                    ] {
                        if has {
                            components.push(name);
                        }
                    }
                }
                Node {
                    path: n.path(),
                    id: self.graph.id(h).unwrap(),
                    owner: self.graph.owner(h).and_then(|p| self.graph.id(p)),
                    prefab: self.graph.prefab(h).unwrap(),
                    enabled: n.enabled(),
                    active: n.active(),
                    local: n.local(),
                    world: n.world(),
                    components,
                }
            })
    }
    /// Inspect stale handles before sync. A nonempty result after sync points
    /// to a lifecycle defect. Include the most recent frame's binding counts.
    pub fn census(&self, r: &Renderer, stage: &Landscape, frame: &FrameStats) -> Census {
        let vfx = stage.vfx.stats();
        let mut c = Census {
            placements: self.models.iter().map(|b| b.placements().count()).sum(),
            textures: tile_stats(r).resident,
            particles: vfx.alive,
            systems: vfx.systems,
            voices: frame.voices,
            lights: frame.lights,
            pending: frame.pending_effects + frame.pending_voices,
            ..Default::default()
        };
        for (_, node) in self.graph.iter() {
            c.nodes += 1;
            c.active += usize::from(node.active());
            c.instances += usize::from(!node.path().contains('/'));
        }
        for (&h, entries) in &self.live {
            c.bindings += entries.len();
            for path in entries.keys() {
                let active = path
                    .split_once('/')
                    .and_then(|(id, relative)| {
                        if self.graph.handle(id) == Some(h) {
                            self.graph.get(h, relative)
                        } else {
                            None
                        }
                    })
                    .is_some_and(|n| n.active());
                if !active {
                    c.stale.push(path.clone());
                }
            }
        }
        c
    }
}
