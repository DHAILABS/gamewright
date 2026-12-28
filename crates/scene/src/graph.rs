//! Serializable upright scene prefabs. Paths are relative to each instance.
//! Uniform scale and yaw keep transformed collision boxes exact.
use crate::{Pose, Rect};
use glam::{Vec2, Vec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Transform {
    pub position: Vec3,
    pub yaw_deg: f32,
    pub scale: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            yaw_deg: 0.,
            scale: 1.,
        }
    }
}
impl Transform {
    pub fn valid(self) -> bool {
        self.position.is_finite()
            && self.yaw_deg.is_finite()
            && self.scale.is_finite()
            && self.scale > 0.
    }
    pub fn pose(self) -> Pose {
        Pose {
            xz: self.position.xz(),
            yaw_deg: self.yaw_deg,
        }
    }
    pub fn point(self, local: Vec3) -> Vec3 {
        self.position + self.pose().vector3(local * self.scale)
    }
    pub fn local(self, point: Vec3) -> Vec3 {
        Pose {
            xz: Vec2::ZERO,
            yaw_deg: -self.yaw_deg,
        }
        .vector3(point - self.position)
            / self.scale
    }
    pub fn child(self, local: Self) -> Self {
        Self {
            position: self.point(local.position),
            yaw_deg: self.yaw_deg + local.yaw_deg,
            scale: self.scale * local.scale,
        }
    }
    pub fn rect(self, r: Rect) -> Rect {
        let pose = self.pose();
        Rect {
            center: pose.point(r.center * self.scale),
            axis: pose.axis().rotate(r.axis),
            half: r.half * self.scale,
        }
    }
    pub fn instance(self) -> [f32; 5] {
        let [x, y, z] = self.position.to_array();
        [x, y, z, self.scale, self.yaw_deg.to_radians()]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "T: Deserialize<'de>"))]
pub struct Node<T> {
    pub id: String,
    #[serde(default)]
    pub local: Transform,
    pub component: Option<T>,
    #[serde(default)]
    pub children: Vec<Node<T>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Override<T> {
    pub local: Option<Transform>,
    pub component: Option<T>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "T: Deserialize<'de>"))]
pub struct Instance<T> {
    pub id: String,
    pub prefab: String,
    #[serde(default)]
    pub local: Transform,
    #[serde(default)]
    pub overrides: BTreeMap<String, Override<T>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene<T> {
    pub version: u32,
    pub prefabs: BTreeMap<String, Vec<Node<T>>>,
    pub instances: Vec<Instance<T>>,
}
#[derive(Debug, Serialize)]
pub struct Entity<'a, T> {
    pub path: String,
    pub prefab: &'a str,
    pub local: Transform,
    pub local_override: bool,
    pub component_override: bool,
    pub world: Transform,
    pub component: Option<&'a T>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

impl<T> Scene<T> {
    /// Resolve in authored order. Reject stale overrides before exposing any entities.
    pub fn resolve(&self) -> Result<Vec<Entity<'_, T>>, String> {
        if self.version != 1 {
            return Err(format!("unsupported graph version {}", self.version));
        }
        let mut output = Vec::new();
        let mut roots = std::collections::BTreeSet::new();
        for instance in &self.instances {
            let id = &instance.id;
            if !roots.insert(id) {
                return Err(format!("invalid or duplicate instance {id}"));
            }
            self.append(instance, &mut output)?;
        }
        Ok(output)
    }

    pub(crate) fn append<'a>(
        &'a self,
        instance: &'a Instance<T>,
        output: &mut Vec<Entity<'a, T>>,
    ) -> Result<(), String> {
        let id = &instance.id;
        if !valid_id(id) || !instance.local.valid() {
            return Err(format!("invalid instance {id}"));
        }
        let nodes = self
            .prefabs
            .get(&instance.prefab)
            .ok_or_else(|| format!("{id}: unknown prefab {}", instance.prefab))?;
        let mut pending = vec![(String::new(), instance.local, nodes.as_slice(), 0)];
        let mut seen = std::collections::BTreeSet::new();
        while let Some((prefix, parent, siblings, index)) = pending.pop() {
            let Some(node) = siblings.get(index) else {
                continue;
            };
            let path = format!("{prefix}{}", node.id);
            if !valid_id(&node.id) || !seen.insert(path.clone()) {
                return Err(format!("{id}/{path}: invalid or duplicate node"));
            }
            let patch = instance.overrides.get(&path);
            let local = patch.and_then(|p| p.local).unwrap_or(node.local);
            let world = parent.child(local);
            if !local.valid() || !world.valid() || path.len() > 2048 || output.len() >= 100_000 {
                return Err(format!(
                    "{id}/{path}: invalid transform or scene limit exceeded"
                ));
            }
            let component = patch
                .and_then(|p| p.component.as_ref())
                .or(node.component.as_ref());
            output.push(Entity {
                path: format!("{id}/{path}"),
                prefab: &instance.prefab,
                local,
                local_override: patch.is_some_and(|v| v.local.is_some()),
                component_override: patch.is_some_and(|v| v.component.is_some()),
                world,
                component,
            });
            pending.push((prefix, parent, siblings, index + 1));
            pending.push((format!("{path}/"), world, &node.children, 0));
        }
        if let Some(key) = instance.overrides.keys().find(|k| !seen.contains(*k)) {
            return Err(format!("{id}/{key}: override has no target"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_transform_roundtrip() {
        let parent = Transform {
            position: Vec3::new(5., 2., -4.),
            scale: 2.,
            yaw_deg: 90.,
        };
        let child = Transform {
            position: Vec3::X,
            scale: 0.5,
            yaw_deg: -30.,
        };
        let world = parent.child(child);
        assert!(world.position.distance(Vec3::new(5., 2., -2.)) < 1e-5);
        for point in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::ONE] {
            assert!(
                world
                    .point(point)
                    .distance(parent.point(child.point(point)))
                    < 1e-5
            );
            assert!(world.local(world.point(point)).distance(point) < 1e-5);
        }
        let r = Rect {
            center: Vec2::X,
            half: Vec2::ONE,
            axis: Vec2::X,
        };
        let w = world.rect(r);
        assert!(w.center.distance(world.point(Vec3::X).xz()) < 1e-5);
        assert_eq!(w.half, Vec2::ONE);
    }
    #[test]
    fn overrides_follow_ids_and_propagate_to_children() {
        let node = Node {
            id: "a".into(),
            component: Some(2),
            local: Transform::default(),
            children: vec![Node {
                id: "b".into(),
                component: Some(3),
                local: Transform {
                    position: Vec3::X,
                    ..Default::default()
                },
                children: vec![],
            }],
        };
        let root = Instance {
            id: "one".into(),
            prefab: "p".into(),
            local: Transform::default(),
            overrides: BTreeMap::new(),
        };
        let mut other = root.clone();
        other.id = "two".into();
        other.overrides.insert(
            "a".into(),
            Override {
                local: Some(Transform {
                    scale: 2.,
                    ..Default::default()
                }),
                component: Some(9),
            },
        );
        let mut scene = Scene {
            version: 1,
            prefabs: BTreeMap::from([("p".into(), vec![node])]),
            instances: vec![root, other],
        };
        for _ in 0..2 {
            scene.instances.reverse();
            let nodes = scene.resolve().unwrap();
            let get = |key| nodes.iter().find(|n| n.path == key).unwrap();
            assert_eq!(get("two/a").component, Some(&9));
            assert_eq!(get("one/a").component, Some(&2));
            assert_eq!(get("two/a/b").world.position, 2. * Vec3::X);
            assert_eq!(get("one/a/b").world.position, Vec3::X);
        }
        scene.instances[1].local.scale = 0.;
        assert!(scene.resolve().is_err());
        scene.instances[1].local.scale = 1.;
        scene.instances[1].id = "one".into();
        assert!(scene.resolve().is_err());
    }
}
