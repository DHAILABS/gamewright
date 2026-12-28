//! Double precision scene hierarchy. Keep logical state across load/unload,
//! project visible instances into a camera-relative single precision frame.
use glam::{Affine3A, DAffine3, DQuat, DVec3, Mat3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Local {
    pub at: DVec3,
    pub rotation: DQuat,
    pub scale: DVec3,
}
impl Local {
    pub fn at(at: DVec3) -> Self {
        Self {
            at,
            rotation: DQuat::IDENTITY,
            scale: DVec3::ONE,
        }
    }
    fn affine(self) -> Result<DAffine3, &'static str> {
        if !self.at.is_finite()
            || !self.rotation.is_normalized()
            || !self.scale.is_finite()
            || self.scale.abs().min_element() < 1e-8
        {
            return Err("invalid local transform");
        }
        Ok(DAffine3::from_scale_rotation_translation(
            self.scale,
            self.rotation,
            self.at,
        ))
    }
}
#[derive(Clone, Debug)]
pub struct Part<T> {
    pub id: u64,
    pub parent: Option<u64>,
    pub pose: Local,
    pub radius: f64,
    pub item: T,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Edits {
    pub poses: BTreeMap<u64, Local>,
    pub removed: BTreeSet<u64>,
}
pub struct District<T> {
    parts: Vec<Part<T>>,
    parents: Vec<Option<usize>>,
    world: Vec<Option<DAffine3>>,
    edits: Edits,
}
pub struct Visible<'a, T> {
    pub id: u64,
    pub relative: Affine3A,
    pub item: &'a T,
}
impl<T> District<T> {
    /// Parents must precede children. A parent may group any number of streamed leaves.
    pub fn new(parts: Vec<Part<T>>) -> Result<Self, &'static str> {
        let mut ids = BTreeMap::new();
        let mut parents = Vec::new();
        for (i, p) in parts.iter().enumerate() {
            parents.push(
                p.parent
                    .map(|key| ids.get(&key).copied().ok_or("missing or cyclic parent"))
                    .transpose()?,
            );
            if ids.insert(p.id, i).is_some() || !p.radius.is_finite() || p.radius < 0. {
                return Err("duplicate ID or invalid radius");
            }
        }
        let mut out = Self {
            parts,
            parents,
            world: vec![],
            edits: Edits::default(),
        };
        out.apply(Edits::default())?;
        Ok(out)
    }
    /// Validate all deltas before publishing any of them.
    pub fn apply(&mut self, edits: Edits) -> Result<(), &'static str> {
        let mut world: Vec<Option<DAffine3>> = Vec::with_capacity(self.parts.len());
        let mut found = 0;
        for (i, p) in self.parts.iter().enumerate() {
            let changed = edits.poses.get(&p.id);
            let removed = edits.removed.contains(&p.id);
            found += changed.is_some() as usize + removed as usize;
            let pose = changed.copied().unwrap_or(p.pose).affine()?;
            let m = match self.parents[i] {
                Some(parent) => world[parent].map(|m| m * pose),
                None => Some(pose),
            };
            if m.is_some_and(|v| !v.is_finite()) {
                return Err("hierarchy overflow");
            }
            world.push(if removed { None } else { m });
        }
        if found != edits.poses.len() + edits.removed.len() {
            return Err("unknown scene edit");
        }
        self.world = world;
        self.edits = edits;
        Ok(())
    }
    pub fn edits(&self) -> &Edits {
        &self.edits
    }
    pub fn visible(&self, origin: DVec3, distance: f64) -> impl Iterator<Item = Visible<'_, T>> {
        self.parts
            .iter()
            .zip(&self.world)
            .filter_map(move |(part, m)| {
                let m = (*m)?;
                let delta = m.translation - origin;
                let linear = m.matrix3;
                let reach = part.radius
                    * (linear.x_axis.length_squared()
                        + linear.y_axis.length_squared()
                        + linear.z_axis.length_squared())
                    .sqrt();
                if !distance.is_finite() || distance < 0. || delta.length() > distance + reach {
                    return None;
                }
                let relative = Affine3A::from_mat3_translation(
                    Mat3::from_cols(
                        linear.x_axis.as_vec3(),
                        linear.y_axis.as_vec3(),
                        linear.z_axis.as_vec3(),
                    ),
                    delta.as_vec3(),
                );
                relative.is_finite().then_some(Visible {
                    id: part.id,
                    item: &part.item,
                    relative,
                })
            })
    }
}
#[test]
fn nested_edits_survive_stream_and_rebase() {
    let far = DVec3::splat(1e10);
    let mut pose = Local::at(far);
    pose.scale.x = 2.;
    pose.rotation = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    let mut d = District::new(vec![
        Part {
            id: 1,
            parent: None,
            pose,
            radius: 1.,
            item: (),
        },
        Part {
            id: 2,
            parent: Some(1),
            pose: Local::at(DVec3::X * 0.125),
            radius: 0.,
            item: (),
        },
    ])
    .unwrap();
    assert_eq!(d.visible(DVec3::ZERO, 100.).count(), 0);
    assert_eq!(
        d.visible(far, 1.).nth(1).unwrap().relative.translation.y,
        0.25
    );
    let mut edit = Edits::default();
    edit.removed.insert(1);
    d.apply(edit.clone()).unwrap();
    assert_eq!(d.visible(far, 1.).count(), 0);
    edit.removed.insert(3);
    assert!(d.apply(edit).is_err());
    assert_eq!(d.visible(far, 1.).count(), 0)
}
