//! Live instances of version-one scene graphs. Handles belong to one world.
//! Components are immutable. Transform and activation changes propagate in preorder.
mod checkpoint;
mod lifetime;
use crate::graph::{Instance, Scene, Transform};
pub use checkpoint::{ObjectId, Saved, Snapshot};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Handle(u64);

#[derive(Debug)]
pub struct Object<T> {
    path: String,
    parent: usize,
    end: usize,
    local: Transform,
    world: Transform,
    enabled: bool,
    active: bool,
    component: Option<T>,
    patched: bool,
}

impl<T> Object<T> {
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn local(&self) -> Transform {
        self.local
    }
    pub fn world(&self) -> Transform {
        self.world
    }
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn component(&self) -> Option<&T> {
        self.component.as_ref()
    }
}

struct Tree<T> {
    nodes: Vec<Object<T>>,
    index: BTreeMap<String, usize>,
    prefab: String,
    id: ObjectId,
    owner: Option<Handle>,
    owned: BTreeSet<Handle>,
}

impl<T> Tree<T> {
    fn index(&self, path: &str) -> Result<usize, String> {
        self.index
            .get(path)
            .copied()
            .ok_or_else(|| format!("unknown node {path} in {}", self.nodes[0].path))
    }
}

/// A handle cannot silently bind to a replacement instance with the same name.
pub struct World<T> {
    library: Scene<T>,
    trees: BTreeMap<Handle, Tree<T>>,
    names: BTreeMap<String, Handle>,
    next: u64,
    serial: u64,
    ids: BTreeMap<ObjectId, Handle>,
    count: usize,
    scratch: Vec<Transform>,
    deferred: BTreeSet<Handle>,
}
impl<T: Clone> World<T> {
    pub fn new(mut scene: Scene<T>) -> Result<Self, String> {
        let instances = std::mem::take(&mut scene.instances);
        // Check even prefabs that will first be spawned during gameplay.
        for name in scene.prefabs.keys() {
            let probe = Instance {
                id: "preview".into(),
                prefab: name.clone(),
                local: Transform::default(),
                overrides: BTreeMap::new(),
            };
            scene
                .append(&probe, &mut Vec::new())
                .map_err(|e| format!("prefab {name}: {e}"))?;
        }
        let mut world = Self {
            library: scene,
            trees: BTreeMap::new(),
            names: BTreeMap::new(),
            next: 0,
            serial: 0,
            ids: BTreeMap::new(),
            count: 0,
            scratch: Vec::new(),
            deferred: BTreeSet::new(),
        };
        for instance in instances {
            world.spawn(instance)?;
        }
        Ok(world)
    }

    pub fn spawn_at(&mut self, id: &str, prefab: &str, local: Transform) -> Result<Handle, String> {
        self.spawn(Instance {
            id: id.into(),
            prefab: prefab.into(),
            local,
            overrides: BTreeMap::new(),
        })
    }

    /// Resolve all overrides before publishing the instance. The empty relative path names its root.
    pub fn spawn(&mut self, instance: Instance<T>) -> Result<Handle, String> {
        if self.names.contains_key(&instance.id) {
            return Err(format!("duplicate instance {}", instance.id));
        }
        let mut resolved = Vec::new();
        self.library.append(&instance, &mut resolved)?;
        if self.count + resolved.len() + 1 > 100_000 {
            return Err("world node limit exceeded".into());
        }
        let mut index = BTreeMap::from([(String::new(), 0usize)]);
        let mut nodes = Vec::with_capacity(resolved.len() + 1);
        nodes.push(Object {
            path: instance.id.clone(),
            parent: 0,
            end: 1,
            local: instance.local,
            world: instance.local,
            enabled: true,
            active: true,
            component: None,
            patched: false,
        });
        for item in resolved {
            let relative = &item.path[instance.id.len() + 1..];
            let parent = index[relative.rsplit_once('/').map_or("", |v| v.0)];
            index.insert(relative.to_owned(), nodes.len());
            nodes.push(Object {
                path: item.path,
                parent,
                end: nodes.len() + 1,
                local: item.local,
                world: item.world,
                enabled: true,
                active: true,
                component: item.component.cloned(),
                patched: item.component_override,
            });
        }
        for i in (1..nodes.len()).rev() {
            let p = nodes[i].parent;
            nodes[p].end = nodes[p].end.max(nodes[i].end);
        }
        let id = ObjectId(self.serial.checked_add(1).ok_or("object id exhausted")?);
        self.next = self.next.checked_add(1).ok_or("handle limit exceeded")?;
        let handle = Handle(self.next);
        self.serial = id.0;
        self.ids.insert(id, handle);
        self.count += nodes.len();
        self.names.insert(instance.id, handle);
        self.trees.insert(
            handle,
            Tree {
                nodes,
                index,
                prefab: instance.prefab,
                id,
                owner: None,
                owned: BTreeSet::new(),
            },
        );
        Ok(handle)
    }
}
impl<T> World<T> {
    pub fn handle(&self, name: &str) -> Option<Handle> {
        self.names.get(name).copied()
    }
    pub fn prefab(&self, h: Handle) -> Option<&str> {
        Some(&self.trees.get(&h)?.prefab)
    }
    pub fn get(&self, h: Handle, path: &str) -> Option<&Object<T>> {
        let tree = self.trees.get(&h)?;
        Some(&tree.nodes[*tree.index.get(path)?])
    }
    pub fn find(&self, path: &str) -> Option<&Object<T>> {
        let (id, relative) = path.split_once('/').unwrap_or((path, ""));
        self.get(self.handle(id)?, relative)
    }
    /// Includes instance roots and disabled nodes, in spawn and authored order.
    pub fn iter(&self) -> impl Iterator<Item = (Handle, &Object<T>)> {
        self.trees
            .iter()
            .flat_map(|(&h, t)| t.nodes.iter().map(move |o| (h, o)))
    }
    pub fn active(&self) -> impl Iterator<Item = (Handle, &Object<T>, &T)> {
        self.iter()
            .filter(|(_, n)| n.active)
            .filter_map(|(h, n)| Some((h, n, n.component()?)))
    }
    fn tree(&mut self, h: Handle) -> Result<&mut Tree<T>, String> {
        self.trees
            .get_mut(&h)
            .ok_or_else(|| "stale world handle".into())
    }

    pub fn set_enabled(&mut self, h: Handle, path: &str, enabled: bool) -> Result<(), String> {
        let tree = self.tree(h)?;
        let start = tree.index(path)?;
        let nodes = &mut tree.nodes;
        nodes[start].enabled = enabled;
        for i in start..nodes[start].end {
            nodes[i].active = nodes[i].enabled && (i == 0 || nodes[nodes[i].parent].active);
        }
        Ok(())
    }

    /// Atomic even if composing a descendant transform overflows.
    pub fn set_local(&mut self, h: Handle, path: &str, local: Transform) -> Result<(), String> {
        let tree = self
            .trees
            .get_mut(&h)
            .ok_or_else(|| "stale world handle".to_string())?;
        let start = tree.index(path)?;
        let nodes = &mut tree.nodes;
        if !local.valid() {
            return Err(format!("invalid transform at {}", nodes[start].path));
        }
        if nodes[start].local == local {
            return Ok(());
        }
        let end = nodes[start].end;
        let staged = &mut self.scratch;
        staged.clear();
        for i in start..end {
            let t = if i == start { local } else { nodes[i].local };
            let p = nodes[i].parent;
            let world = if i == 0 {
                t
            } else if i == start {
                nodes[p].world.child(t)
            } else {
                staged[p - start].child(t)
            };
            if !world.valid() {
                return Err(format!("invalid transform at {}", nodes[i].path));
            }
            staged.push(world);
        }
        nodes[start].local = local;
        for (n, w) in nodes[start..end].iter_mut().zip(staged.drain(..)) {
            n.world = w
        }
        Ok(())
    }
    /// Apply a multi-track pose in one hierarchy pass. Validate before publishing any node.
    pub fn set_pose<'a>(
        &mut self,
        h: Handle,
        tracks: impl IntoIterator<Item = (&'a str, Transform)>,
    ) -> Result<(), String> {
        let tree = self.trees.get_mut(&h).ok_or("stale world handle")?;
        let mut changes = BTreeMap::new();
        for (path, t) in tracks {
            if !t.valid() || changes.insert(tree.index(path)?, t).is_some() {
                return Err(format!("invalid or duplicate pose track {path}"));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        self.scratch.clear();
        for (i, n) in tree.nodes.iter().enumerate() {
            let t = changes.get(&i).copied().unwrap_or(n.local);
            let world = if i == 0 {
                t
            } else {
                self.scratch[n.parent].child(t)
            };
            if !world.valid() {
                return Err(format!("invalid pose at {}", n.path));
            }
            self.scratch.push(world);
        }
        for (i, t) in changes {
            tree.nodes[i].local = t;
        }
        for (n, t) in tree.nodes.iter_mut().zip(self.scratch.drain(..)) {
            n.world = t
        }
        Ok(())
    }
    /// Immediate removal also removes owned instances, even when separately queued.
    pub fn despawn(&mut self, h: Handle) -> bool {
        if !self.trees.contains_key(&h) {
            return false;
        }
        self.remove_tree(h, &mut Vec::new());
        true
    }
    pub fn clear(&mut self) {
        self.deferred.clear();
        self.trees.clear();
        self.names.clear();
        self.ids.clear();
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Node, Override};
    use glam::Vec3;

    fn node(id: &str, children: Vec<Node<u32>>) -> Node<u32> {
        Node {
            id: id.into(),
            local: Transform {
                position: Vec3::X,
                scale: 2.,
                ..Default::default()
            },
            component: Some(1),
            children,
        }
    }
    fn fixture() -> World<u32> {
        World::new(Scene {
            version: 1,
            prefabs: BTreeMap::from([(
                "gate".into(),
                vec![node("arm", vec![node("tip", vec![])]), node("base", vec![])],
            )]),
            instances: vec![],
        })
        .unwrap()
    }
    #[test]
    fn subtree_recomputes_without_mutating_siblings_or_templates() {
        let mut w = fixture();
        let a = w.spawn_at("east", "gate", Transform::default()).unwrap();
        let b = w.spawn_at("west", "gate", Transform::default()).unwrap();
        w.set_local(
            a,
            "arm",
            Transform {
                yaw_deg: 90.,
                scale: 3.,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            w.get(a, "arm/tip")
                .unwrap()
                .world()
                .position
                .distance(Vec3::Z * 3.)
                < 1e-5
        );
        assert_eq!(w.get(a, "base").unwrap().world().position, Vec3::X);
        assert_eq!(w.get(b, "arm/tip").unwrap().world().position, Vec3::X * 3.);
        w.set_enabled(a, "arm/tip", false).unwrap();
        w.set_enabled(a, "", false).unwrap();
        assert_eq!(w.active().count(), 3);
        w.set_enabled(a, "", true).unwrap();
        assert_eq!(w.active().count(), 5);
        assert!(!w.find("east/arm/tip").unwrap().active());
    }
    #[test]
    fn handle_lifetime_and_failed_edits_are_atomic() {
        let mut w = fixture();
        let mut spec = Instance {
            id: "gate1".into(),
            prefab: "gate".into(),
            local: Transform::default(),
            overrides: BTreeMap::from([(
                "missing".into(),
                Override {
                    component: Some(5),
                    local: None,
                },
            )]),
        };
        assert!(w.spawn(spec.clone()).is_err());
        assert_eq!(w.iter().count(), 0);
        let change = spec.overrides.remove("missing").unwrap();
        spec.overrides.insert("arm/tip".into(), change);
        let h = w.spawn(spec.clone()).unwrap();
        assert_eq!(w.get(h, "arm/tip").unwrap().component(), Some(&5));
        assert!(w.spawn(spec.clone()).is_err());
        let before: Vec<_> = w.iter().map(|(_, n)| n.world()).collect();
        assert!(
            w.set_local(
                h,
                "",
                Transform {
                    scale: f32::MAX / 3.,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(before, w.iter().map(|(_, n)| n.world()).collect::<Vec<_>>());
        assert!(w.despawn(h));
        assert!(!w.despawn(h));
        let fresh = w.spawn(spec.clone()).unwrap();
        assert_ne!(fresh, h);
        assert!(w.set_enabled(h, "", false).is_err());
        w.clear();
        assert_ne!(fresh, w.spawn(spec).unwrap());
    }
}

#[cfg(test)]
mod saves {
    use super::*;
    use crate::graph::{Node, Override};
    #[test]
    fn lineage_and_component_upgrades() {
        let build = |value| {
            World::new(Scene {
                version: 1,
                prefabs: BTreeMap::from([(
                    "p".into(),
                    vec![Node {
                        id: "a".into(),
                        local: Transform::default(),
                        component: Some(value),
                        children: vec![],
                    }],
                )]),
                instances: vec![],
            })
            .unwrap()
        };
        let mut w = build(1);
        let root = w.spawn_at("one", "p", Transform::default()).unwrap();
        let id = w.id(root).unwrap();
        w.set_enabled(root, "", false).unwrap();
        w.set_local(
            root,
            "a",
            Transform {
                scale: 2.,
                ..Default::default()
            },
        )
        .unwrap();
        let second = w
            .spawn(Instance {
                id: "two".into(),
                prefab: "p".into(),
                local: Transform::default(),
                overrides: BTreeMap::from([(
                    "a".into(),
                    Override {
                        local: None,
                        component: Some(7),
                    },
                )]),
            })
            .unwrap();
        let save = w.snapshot();
        let mut bad = save.clone();
        bad.objects[1].id = id;
        assert!(w.restore(bad).is_err());
        assert!(w.get(second, "").is_some());
        w.despawn(root);
        let replacement = w.spawn_at("one", "p", Transform::default()).unwrap();
        let interim = w.id(replacement).unwrap();
        w.restore(save.clone()).unwrap();
        assert_eq!(w.resolve(interim), None);
        assert!(w.get(second, "a").is_none());
        let h = w.resolve(id).unwrap();
        assert_ne!(root, h);
        assert!(!w.get(h, "a").unwrap().active());
        assert!(w.get(h, "a").unwrap().enabled());
        assert_eq!(w.get(h, "a").unwrap().local().scale, 2.);
        let next = w.spawn_at("three", "p", Default::default()).unwrap();
        assert_ne!(w.id(next), Some(interim));
        let fresh = build(5).restored(save).unwrap();
        assert_eq!(fresh.find("one/a").unwrap().component(), Some(&5));
        assert_eq!(fresh.find("two/a").unwrap().component(), Some(&7));
    }
}
