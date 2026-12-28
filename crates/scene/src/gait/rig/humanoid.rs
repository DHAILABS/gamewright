//! Retarget a canonical humanoid motion in model space. Rigs may use different
//! joint ordering, bind axes, proportions and intervening helper joints.
pub mod performance;
use super::{Bone, Pose, solve};
use glam::{Quat, Vec3};

#[derive(Debug, Clone, Copy)]
#[repr(usize)]
pub enum Joint {
    Hips,
    Spine,
    Head,
    LeftThigh,
    LeftShin,
    LeftFoot,
    RightThigh,
    RightShin,
    RightFoot,
    LeftArm,
    LeftForearm,
    LeftHand,
    RightArm,
    RightForearm,
    RightHand,
}
const ANCESTOR: [usize; 15] = [0, 0, 1, 0, 3, 4, 0, 6, 7, 1, 9, 10, 1, 12, 13];

pub struct Humanoid {
    parents: Vec<usize>,
    slot: [usize; 15],
    by_node: Vec<Option<usize>>,
    rest: Pose,
    world: Pose,
    stride: f32,
}

fn evaluate(parents: &[usize], pose: &[Bone]) -> Option<Pose> {
    if parents.len() != pose.len() {
        return None;
    }
    let mut abs: Pose = Vec::with_capacity(pose.len());
    for (i, &b) in pose.iter().enumerate() {
        if !b.valid() {
            return None;
        }
        if i == 0 {
            abs.push(b);
            continue;
        }
        let a = abs.get(parents[i])?;
        let world = Bone {
            offset: a.offset + a.spin * b.offset,
            spin: (a.spin * b.spin).normalize(),
        };
        if !world.valid() {
            return None;
        }
        abs.push(world);
    }
    Some(abs)
}

impl Humanoid {
    /// Joint zero is the hips. Parents precede children. Supply the node name
    /// for each semantic slot in Joint order, including palms and feet.
    pub fn bind(
        names: &[&str],
        parents: &[usize],
        rest: &[Bone],
        slots: [&str; 15],
    ) -> Result<Self, String> {
        use std::collections::BTreeMap;
        if names.len() != rest.len() || parents.first() != Some(&0) {
            return Err("invalid humanoid root".into());
        }
        let world = evaluate(parents, rest).ok_or("invalid bind pose or parent order")?;
        let mut index = BTreeMap::new();
        for (i, name) in names.iter().enumerate() {
            if name.trim().is_empty() || index.insert(*name, i).is_some() {
                return Err(format!("ambiguous bone {name:?}"));
            }
        }
        let mut by_node = vec![None; rest.len()];
        let mut slot = [0; 15];
        for (i, name) in slots.iter().enumerate() {
            let node = *index
                .get(name)
                .ok_or_else(|| format!("missing bone {name}"))?;
            if by_node[node].replace(i).is_some() || ((i == 0) != (node == 0)) {
                return Err(format!("invalid binding {name}"));
            }
            slot[i] = node;
        }
        for i in 1..15 {
            let mut parent = parents[slot[i]];
            while by_node[parent].is_none() {
                parent = parents[parent];
            }
            if by_node[parent] != Some(ANCESTOR[i]) {
                return Err(format!("unexpected ancestor of {}", slots[i]));
            }
        }
        let mut stride = 0.;
        for i in [4, 5, 7, 8] {
            let len = world[slot[i]].offset.distance(world[slot[i - 1]].offset);
            if len < 1e-5 || !len.is_finite() {
                return Err(format!("degenerate leg at {}", slots[i]));
            }
            stride += len * 0.5;
        }
        Ok(Self {
            parents: parents.to_vec(),
            slot,
            by_node,
            rest: rest.to_vec(),
            world,
            stride,
        })
    }
    pub fn node(&self, role: Joint) -> usize {
        self.slot[role as usize]
    }
    pub fn positions(&self, local: &[Bone]) -> Option<Vec<Vec3>> {
        Some(
            evaluate(&self.parents, local)?
                .into_iter()
                .map(|b| b.offset)
                .collect(),
        )
    }
    /// Transfer world-space angular changes and scale root displacement by
    /// leg length. Unmapped helper nodes retain their parent-local rest pose.
    pub fn transfer(&self, source: &Self, sample: &[Bone]) -> Option<Pose> {
        let motion = evaluate(&source.parents, sample)?;
        let mut result = self.rest.clone();
        let mut spin = vec![Quat::IDENTITY; result.len()];
        for (i, dst) in result.iter_mut().enumerate() {
            let parent = spin[self.parents[i]];
            if let Some(role) = self.by_node[i] {
                let j = source.slot[role];
                let delta = motion[j].spin * source.world[j].spin.inverse();
                dst.spin = (parent.inverse() * delta * self.world[i].spin).normalize();
                if i == 0 {
                    dst.offset +=
                        (motion[0].offset - source.world[0].offset) * (self.stride / source.stride);
                }
            }
            spin[i] = (parent * dst.spin).normalize();
            if !dst.valid() {
                return None;
            }
        }
        Some(result)
    }
    /// Blend simulated joint positions back to animation with smooth end
    /// velocities and project onto the original link lengths and contacts.
    pub fn recover(
        &self,
        ragdoll: &[Vec3],
        pose: &[Bone],
        phase: f32,
        contacts: &[(Joint, Vec3)],
    ) -> Option<Vec<Vec3>> {
        let t = phase.clamp(0., 1.);
        let bind = self.world.iter().map(|b| b.offset).collect::<Vec<_>>();
        let pins = contacts
            .iter()
            .map(|&(joint, p)| (self.node(joint), p))
            .collect::<Vec<_>>();
        solve(
            &self.parents,
            &bind,
            ragdoll,
            &self.positions(pose)?,
            t * t * (3. - 2. * t),
            &pins,
        )
    }
}

#[test]
fn transfer_between_rigs_with_different_helpers_and_axes() {
    let slots = [
        "hips", "spine", "head", "thigh.l", "calf.l", "foot.l", "thigh.r", "calf.r", "foot.r",
        "arm.l", "elbow.l", "palm.l", "arm.r", "elbow.r", "palm.r",
    ];
    let offsets = [
        Vec3::Y,
        Vec3::Y * 0.4,
        Vec3::Y * 0.3,
        -Vec3::X * 0.15,
        -Vec3::Y * 0.5,
        -Vec3::Y * 0.5,
        Vec3::X * 0.15,
        -Vec3::Y * 0.5,
        -Vec3::Y * 0.5,
        -Vec3::X * 0.22,
        -Vec3::X * 0.32,
        -Vec3::X * 0.3,
        Vec3::X * 0.22,
        Vec3::X * 0.32,
        Vec3::X * 0.3,
    ];
    let local = offsets.map(|offset| Bone {
        offset,
        spin: Quat::IDENTITY,
    });
    let src = Humanoid::bind(&slots, &ANCESTOR, &local, slots).unwrap();
    let mut walker = performance::Walker::default();
    let step = walker
        .pose(
            &src,
            &local,
            crate::gait::Stride::default(),
            0.,
            &[],
            |_| Some(0.),
        )
        .unwrap();
    assert_eq!(step.landed, [true, true]);
    assert!(step.residual < 0.001);
    assert_eq!(
        walker
            .pose(
                &src,
                &local,
                crate::gait::Stride::default(),
                0.,
                &[],
                |_| Some(0.)
            )
            .unwrap()
            .landed,
        [false, false]
    );
    let mut names = slots.to_vec();
    names.insert(10, "twist.l");
    let mut rest = local.to_vec();
    for b in &mut rest {
        b.offset *= 1.4;
    }
    rest[9].spin = Quat::from_rotation_x(0.65);
    rest.insert(
        10,
        Bone {
            offset: -Vec3::X * 0.08,
            spin: Quat::from_rotation_x(-0.65),
        },
    );
    let parents = [0, 0, 1, 0, 3, 4, 0, 6, 7, 1, 9, 10, 11, 1, 13, 14];
    let dst = Humanoid::bind(&names, &parents, &rest, slots).unwrap();
    let mut motion = local;
    motion[0].offset.z = 2.;
    motion[9].spin = Quat::from_rotation_z(-0.74);
    let pose = dst.transfer(&src, &motion).unwrap();
    assert!((pose[0].offset.z - 2.8).abs() < 1e-5);
    let points = dst.positions(&pose).unwrap();
    assert!(points[12].y > points[9].y + 0.4);
    let ragdoll = points
        .iter()
        .map(|v| Vec3::new(v.x, v.y * 0.95, v.z))
        .collect::<Vec<_>>();
    let pins = [
        (Joint::LeftFoot, points[5]),
        (Joint::RightFoot, points[8]),
        (Joint::LeftHand, points[12]),
    ];
    for i in 0..=30 {
        let r = dst.recover(&ragdoll, &pose, i as f32 / 30., &pins).unwrap();
        for (joint, at) in pins {
            assert_eq!(r[dst.node(joint)], at);
        }
        for j in 1..r.len() {
            assert!((r[j].distance(r[parents[j]]) - rest[j].offset.length()).abs() < 0.015);
        }
    }
    let mut bad = slots;
    bad.swap(10, 13);
    assert!(Humanoid::bind(&slots, &ANCESTOR, &local, bad).is_err());
    let mut invalid = parents;
    invalid[9] = 10;
    assert!(Humanoid::bind(&names, &invalid, &rest, slots).is_err());
}
