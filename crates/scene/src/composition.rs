//! Compile authored variants and mounts into the same flat library used by World.
use crate::graph::{Instance, Node, Override, Scene};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "T: Deserialize<'de>"))]
pub struct Library<T> {
    pub version: u32,
    pub prefabs: BTreeMap<String, Variant<T>>,
    #[serde(default)]
    pub instances: Vec<Instance<T>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "T: Deserialize<'de>"))]
pub struct Variant<T> {
    pub extends: Option<String>,
    #[serde(default)]
    pub nodes: Vec<Node<T>>,
    #[serde(default)]
    pub mounts: Vec<Mount<T>>,
    #[serde(default)]
    pub overrides: BTreeMap<String, Override<T>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "T: Deserialize<'de>"))]
pub struct Mount<T> {
    #[serde(default)]
    pub parent: String,
    pub instance: Instance<T>,
}

fn find<'a, T>(mut nodes: &'a mut [Node<T>], path: &str) -> Result<&'a mut Node<T>, String> {
    let mut parts = path.split('/').peekable();
    loop {
        let name = parts.next().ok_or("empty path")?;
        let node = nodes
            .iter_mut()
            .find(|n| n.id == name)
            .ok_or_else(|| format!("unknown composition path {path}"))?;
        if parts.peek().is_none() {
            return Ok(node);
        }
        nodes = &mut node.children;
    }
}
fn patch<T: Clone>(
    nodes: &mut [Node<T>],
    changes: &BTreeMap<String, Override<T>>,
) -> Result<(), String> {
    for (path, change) in changes {
        let n = find(nodes, path)?;
        if let Some(local) = change.local {
            n.local = local;
        }
        if let Some(value) = &change.component {
            n.component = Some(value.clone());
        }
    }
    Ok(())
}

struct Builder<'a, T> {
    source: &'a BTreeMap<String, Variant<T>>,
    library: Scene<T>,
    visiting: BTreeSet<String>,
    room: usize,
}
impl<T: Clone> Builder<'_, T> {
    fn copy(&mut self, nodes: &[Node<T>], depth: usize) -> Result<Vec<Node<T>>, String> {
        if !nodes.is_empty() && depth >= 64 {
            return Err("composition exceeds 64 levels".into());
        }
        self.room = self
            .room
            .checked_sub(nodes.len())
            .ok_or("expanded library exceeds 100000 nodes")?;
        nodes
            .iter()
            .map(|n| {
                Ok(Node {
                    id: n.id.clone(),
                    local: n.local,
                    component: n.component.clone(),
                    children: self.copy(&n.children, depth + 1)?,
                })
            })
            .collect()
    }
    fn dependency(&mut self, name: &str, depth: usize) -> Result<Vec<Node<T>>, String> {
        self.build(name)?;
        let nodes = self.library.prefabs.remove(name).unwrap();
        let copy = self.copy(&nodes, depth)?;
        self.library.prefabs.insert(name.into(), nodes);
        Ok(copy)
    }
    fn build(&mut self, name: &str) -> Result<(), String> {
        if self.library.prefabs.contains_key(name) {
            return Ok(());
        }
        if self.visiting.len() >= 64 || !self.visiting.insert(name.to_owned()) {
            return Err(format!("cyclic or too deep prefab dependency at {name}"));
        }
        let spec = self
            .source
            .get(name)
            .ok_or_else(|| format!("missing prefab {name}"))?;
        let mut nodes = if let Some(base) = &spec.extends {
            self.dependency(base, 0)?
        } else {
            vec![]
        };
        nodes.extend(self.copy(&spec.nodes, 0)?);
        for mount in &spec.mounts {
            let instance = &mount.instance;
            let depth = if mount.parent.is_empty() {
                0
            } else {
                mount.parent.split('/').count()
            };
            if depth >= 64 {
                return Err("mount exceeds 64 levels".into());
            }
            self.room = self
                .room
                .checked_sub(1)
                .ok_or("expanded library too large")?;
            let mut children = self.dependency(&instance.prefab, depth + 1)?;
            patch(&mut children, &instance.overrides)?;
            let dest = if depth == 0 {
                &mut nodes
            } else {
                &mut find(&mut nodes, &mount.parent)?.children
            };
            dest.push(Node {
                id: instance.id.clone(),
                local: instance.local,
                component: None,
                children,
            });
        }
        patch(&mut nodes, &spec.overrides)?;
        self.library.prefabs.insert(name.into(), nodes);
        self.library
            .append(
                &Instance {
                    id: "check".into(),
                    prefab: name.into(),
                    local: Default::default(),
                    overrides: BTreeMap::new(),
                },
                &mut vec![],
            )
            .map_err(|e| format!("prefab {name}: {e}"))?;
        self.visiting.remove(name);
        Ok(())
    }
}
impl<T: Clone> Library<T> {
    /// Resolve every dependency before publishing. Inheritance precedes additions,
    /// mount overrides precede variant overrides, and live instances have final say.
    pub fn compile(self) -> Result<Scene<T>, String> {
        if self.version != 2 {
            return Err("expected version 2 prefab library".into());
        }
        let mut builder = Builder {
            source: &self.prefabs,
            library: Scene {
                version: 1,
                prefabs: BTreeMap::new(),
                instances: self.instances,
            },
            visiting: BTreeSet::new(),
            room: 100_000,
        };
        for name in self.prefabs.keys() {
            builder.build(name)?;
        }
        builder.library.resolve()?;
        Ok(builder.library)
    }
}
