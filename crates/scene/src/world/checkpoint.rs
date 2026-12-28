//! Persistent identity is scoped to a save lineage. Runtime handles never go on disk.
use super::*;
use crate::graph::Override;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ObjectId(pub(super) u64);
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved<T> {
    pub id: ObjectId,
    pub instance: Instance<T>,
    pub disabled: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<ObjectId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot<T> {
    pub format: u32,
    pub serial: u64,
    pub objects: Vec<Saved<T>>,
}
impl<T> World<T> {
    pub fn id(&self, h: Handle) -> Option<ObjectId> {
        Some(self.trees.get(&h)?.id)
    }
    pub fn resolve(&self, id: ObjectId) -> Option<Handle> {
        self.ids.get(&id).copied()
    }
}
impl<T: Clone> World<T> {
    pub fn snapshot(&self) -> Snapshot<T> {
        let objects = self
            .trees
            .iter()
            .map(|(h, t)| {
                let mut disabled = BTreeSet::new();
                let mut overrides = BTreeMap::new();
                for (path, &i) in &t.index {
                    let node = &t.nodes[i];
                    if !node.enabled {
                        disabled.insert(path.clone());
                    }
                    if i != 0 {
                        overrides.insert(
                            path.clone(),
                            Override {
                                local: Some(node.local),
                                component: if node.patched {
                                    node.component.clone()
                                } else {
                                    None
                                },
                            },
                        );
                    }
                }
                Saved {
                    id: t.id,
                    instance: Instance {
                        id: t.nodes[0].path.clone(),
                        prefab: t.prefab.clone(),
                        local: t.nodes[0].local,
                        overrides,
                    },
                    disabled,
                    owner: t.owner.and_then(|h| self.id(h)),
                    queued: self.deferred.contains(h),
                }
            })
            .collect();
        Snapshot {
            format: 1,
            serial: self.serial,
            objects,
        }
    }
    /// Stage against this world's prefab library. Only swap after validating the entire save.
    pub fn restored(&self, save: Snapshot<T>) -> Result<Self, String> {
        if save.format != 1 || save.serial == u64::MAX {
            return Err("unsupported scene checkpoint".into());
        }
        let mut staged = Self::new(self.library.clone())?;
        staged.next = self.next;
        let mut ids = BTreeMap::new();
        let mut links = Vec::new();
        for item in save.objects {
            let id = item.id;
            if id.0 == 0 || id.0 > save.serial {
                return Err("invalid persistent id".into());
            }
            let h = staged.spawn(item.instance)?;
            if ids.insert(id, h).is_some() {
                return Err("duplicate persistent id".into());
            }
            if let Some(owner) = item.owner {
                links.push((h, owner));
            }
            if item.queued {
                staged.deferred.insert(h);
            }
            let tree = staged.tree(h)?;
            tree.id = id;
            for path in item.disabled {
                let i = tree.index(&path)?;
                tree.nodes[i].enabled = false;
            }
            for i in 0..tree.nodes.len() {
                let node = &tree.nodes[i];
                tree.nodes[i].active = node.enabled && (i == 0 || tree.nodes[node.parent].active);
            }
        }
        staged.ids = ids;
        for (child, id) in links {
            let parent = staged.resolve(id).ok_or("missing owner")?;
            staged.set_owner(child, Some(parent))?;
        }
        staged.serial = save.serial.max(self.serial);
        Ok(staged)
    }
    pub fn restore(&mut self, save: Snapshot<T>) -> Result<(), String> {
        *self = self.restored(save)?;
        Ok(())
    }
}
