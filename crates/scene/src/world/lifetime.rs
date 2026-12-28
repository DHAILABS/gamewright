//! Ownership controls lifetime only. Transforms and activation remain independent.
use super::*;
use crate::graph::Override;

impl<T> World<T> {
    pub fn owner(&self, h: Handle) -> Option<Handle> {
        self.trees.get(&h)?.owner
    }

    /// Reject cycles and stale handles before unlinking a previous owner.
    pub fn set_owner(&mut self, h: Handle, owner: Option<Handle>) -> Result<(), String> {
        let old = self.trees.get(&h).ok_or("unknown child")?.owner;
        if owner == old {
            return Ok(());
        }
        if let Some(parent) = owner {
            if !self.trees.contains_key(&parent) {
                return Err("unknown owner".into());
            }
            // Leaf nodes cannot contain the requested owner.
            if h == parent {
                return Err("self ownership".into());
            }
            if !self.trees[&h].owned.is_empty() {
                let mut cursor = Some(parent);
                while let Some(p) = cursor {
                    if p == h {
                        return Err("ownership cycle".into());
                    }
                    cursor = self.owner(p);
                }
            }
        }
        if let Some(previous) = old {
            self.trees.get_mut(&previous).unwrap().owned.remove(&h);
        }
        if let Some(next) = owner {
            self.trees.get_mut(&next).unwrap().owned.insert(h);
        }
        self.trees.get_mut(&h).unwrap().owner = owner;
        Ok(())
    }

    /// Idempotent. Returns true only for the first request on a live instance.
    pub fn queue_free(&mut self, h: Handle) -> bool {
        self.trees.contains_key(&h) && self.deferred.insert(h)
    }

    pub fn cancel_free(&mut self, h: Handle) -> bool {
        self.deferred.remove(&h)
    }

    /// Membership is evaluated at flush, allowing transfer of an owned object
    /// before its old owner leaves. Removed IDs appear once, children first.
    pub fn flush_free(&mut self) -> Vec<ObjectId> {
        let mut gone = vec![];
        while let Some(h) = self.deferred.pop_first() {
            self.remove_tree(h, &mut gone);
        }
        gone
    }

    pub(super) fn remove_tree(&mut self, h: Handle, gone: &mut Vec<ObjectId>) {
        let mut stack = vec![(h, false)];
        while let Some((key, exit)) = stack.pop() {
            if !exit {
                stack.push((key, true));
                stack.extend(
                    self.trees[&key]
                        .owned
                        .iter()
                        .rev()
                        .map(|child| (*child, false)),
                );
                continue;
            }
            let t = self.trees.remove(&key).unwrap();
            if let Some(owner) = t.owner {
                self.trees.get_mut(&owner).unwrap().owned.remove(&key);
            }
            self.deferred.remove(&key);
            self.ids.remove(&t.id);
            self.names.remove(&t.nodes[0].path);
            self.count -= t.nodes.len();
            gone.push(t.id);
        }
    }
}
impl<T: Clone> World<T> {
    /// Copy current pose, activation and component overrides, retaining prefab
    /// inheritance. External systems, queued deletion and ownership are not copied.
    pub fn duplicate(&mut self, source: Handle, name: &str) -> Result<Handle, String> {
        let t = self.trees.get(&source).ok_or("unknown source")?;
        let overrides = t
            .index
            .iter()
            .filter(|(_, i)| **i != 0)
            .map(|(path, &i)| {
                let n = &t.nodes[i];
                (
                    path.clone(),
                    Override {
                        local: Some(n.local),
                        component: if n.patched { n.component.clone() } else { None },
                    },
                )
            })
            .collect();
        let enabled: Vec<_> = t.nodes.iter().map(|n| (n.enabled, n.active)).collect();
        let h = self.spawn(Instance {
            id: name.into(),
            prefab: t.prefab.clone(),
            local: t.nodes[0].local,
            overrides,
        })?;
        for (node, (enabled, active)) in self.tree(h)?.nodes.iter_mut().zip(enabled) {
            node.enabled = enabled;
            node.active = active;
        }
        Ok(h)
    }
}

#[test]
fn transfer_at_tick_boundary_and_cancel() {
    let mut w = World::<u8>::new(Scene {
        version: 1,
        prefabs: BTreeMap::from([("room".into(), vec![])]),
        instances: vec![],
    })
    .unwrap();
    let a = w.spawn_at("a", "room", Transform::default()).unwrap();
    let b = w.duplicate(a, "b").unwrap();
    let lamp = w.duplicate(a, "lamp").unwrap();
    w.set_owner(lamp, Some(a)).unwrap();
    assert!(w.queue_free(a));
    assert!(w.queue_free(lamp));
    assert!(w.cancel_free(lamp));
    w.set_owner(lamp, Some(b)).unwrap();
    let old = w.id(a).unwrap();
    assert_eq!(w.flush_free(), [old]);
    assert!(w.set_owner(lamp, Some(a)).is_err());
    assert_eq!(w.owner(lamp), Some(b));
    assert!(!w.queue_free(a));
    assert!(w.queue_free(lamp));
    assert!(w.despawn(b));
    assert!(w.flush_free().is_empty());
    assert!(w.handle("lamp").is_none());
}
