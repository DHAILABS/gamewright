//! Continuous contact and dialogue controls. Positions use metres, time uses seconds.
use super::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Warp {
    pub start: f32,
    pub end: f32,
    pub translation: Vec3,
    pub yaw: f32,
}
impl Warp {
    /// Author the residual from the unwarped final pose to the target.
    pub fn apply(self, root: Bone, time: f32) -> Option<Bone> {
        if self.start >= self.end
            || ![self.start, self.end, self.yaw, time]
                .iter()
                .all(|v| v.is_finite())
            || !self.translation.is_finite()
        {
            return None;
        }
        let x = ((time - self.start) / (self.end - self.start)).clamp(0., 1.);
        let t = x * x * (3. - 2. * x);
        let b = Bone {
            offset: root.offset + self.translation * t,
            spin: Quat::from_rotation_y(self.yaw * t) * root.spin,
        };
        b.valid().then_some(b)
    }
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mouth {
    pub jaw: f32,
    pub round: f32,
    pub spread: f32,
    pub seal: f32,
}
impl Mouth {
    pub fn valid(self) -> bool {
        [self.jaw, self.round, self.spread, self.seal]
            .iter()
            .all(|x| (0.0..=1.).contains(x))
    }
}
/// Blend neighbouring timed visemes. A short lead anticipates consonants.
pub struct Speech(Vec<(f32, Mouth)>);
impl Speech {
    pub fn new(keys: Vec<(f32, Mouth)>) -> Option<Self> {
        (keys
            .iter()
            .all(|(t, k)| t.is_finite() && *t >= 0. && k.valid())
            && keys.windows(2).all(|w| w[0].0 < w[1].0))
        .then_some(Self(keys))
    }
    pub fn sample(&self, seconds: f32) -> Mouth {
        let t = seconds + 0.035;
        let i = self.0.partition_point(|k| k.0 <= t);
        let mut m = Mouth::default();
        let mut weight = 0.;
        for &(at, k) in &self.0[i.saturating_sub(2)..(i + 2).min(self.0.len())] {
            let a = (1. - (t - at).abs() / 0.135).clamp(0., 1.);
            let w = a * a * (3. - 2. * a);
            weight += w;
            m.jaw += w * k.jaw;
            m.round += w * k.round;
            m.spread += w * k.spread;
            m.seal += w * k.seal;
        }
        let d = weight.max(1.);
        m.seal /= d;
        m.jaw = m.jaw / d * (1. - m.seal);
        m.round /= d;
        m.spread /= d;
        m
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Face {
    /// Parent-local additive rotations, +Z forward.
    pub head: Quat,
    pub eyes: [Quat; 2],
    pub blink: f32,
    pub mouth: Mouth,
}
impl Face {
    pub fn track(local_target: Vec3, seconds: f32, mouth: Mouth, phase: f32) -> Option<Self> {
        if ![seconds, phase].iter().all(|v| v.is_finite())
            || !mouth.valid()
            || !local_target.is_finite()
        {
            return None;
        }
        let dir = local_target.try_normalize()?;
        let turn = |v: Vec3, limit: f32| {
            let v = v.normalize_or_zero();
            Quat::from_rotation_y(v.x.atan2(v.z).clamp(-limit, limit))
                * Quat::from_rotation_x(
                    -v.y.clamp(-1., 1.).asin().clamp(-limit * 0.64, limit * 0.64),
                )
        };
        let head = Quat::IDENTITY.slerp(turn(dir, 1.19), 0.71);
        let eyes = [-0.032, 0.032].map(|x| turn(head.inverse() * local_target - Vec3::X * x, 0.49));
        let cycle = (seconds + phase).rem_euclid(3.47);
        let blink = (1. - (cycle - 0.103).abs() / 0.095).max(0.);
        Some(Self {
            head,
            eyes,
            blink: blink * blink * (3. - 2. * blink),
            mouth,
        })
    }
    /// Morph channels in jaw, round, spread, seal, left lid, right lid order.
    pub fn weights(self) -> [f32; 6] {
        [
            self.mouth.jaw,
            self.mouth.round,
            self.mouth.spread,
            self.mouth.seal,
            self.blink,
            self.blink,
        ]
    }
}
#[derive(Clone, Default)]
pub struct Walker {
    locks: [Option<Vec3>; 2],
}
pub struct ContactPose {
    pub local: Pose,
    pub contacts: [bool; 2],
    pub landed: [bool; 2],
    pub residual: f32,
}
impl Walker {
    pub fn reset(&mut self) {
        self.locks = [None; 2];
    }
    /// Provide an already retargeted world-root pose. The height query may return
    /// None for a gap. A teleport or cut must reset both support points.
    pub fn pose(
        &mut self,
        rig: &Humanoid,
        pose: &[Bone],
        stride: crate::gait::Stride,
        sole: f32,
        hands: &[(Joint, Vec3)],
        mut surface: impl FnMut(Vec3) -> Option<f32>,
    ) -> Option<ContactPose> {
        if !sole.is_finite() || !stride.phase.is_finite() || !stride.weight.is_finite() {
            return None;
        }
        let prior = evaluate(&rig.parents, pose)?;
        let mut pins = hands.to_vec();
        let mut locks = self.locks;
        let mut landed = [false; 2];
        for (i, foot) in [Joint::LeftFoot, Joint::RightFoot].into_iter().enumerate() {
            let p = prior[rig.node(foot)].offset;
            let phase = (stride.phase + i as f32 * 0.5).rem_euclid(1.);
            let support = phase < 0.54 || stride.weight < 0.03;
            let at = if support { locks[i].unwrap_or(p) } else { p };
            if let Some(y) = surface(at) {
                if !y.is_finite() {
                    return None;
                }
                let mut q = at.with_y(y + sole);
                if support {
                    landed[i] = locks[i].is_none();
                    locks[i] = Some(q);
                } else {
                    locks[i] = None;
                    let swing = ((phase - 0.54) / 0.46 * std::f32::consts::PI).sin();
                    q.y = p.y.max(q.y + 0.097 * swing * stride.weight.clamp(0., 1.));
                }
                pins.push((foot, q));
            } else {
                locks[i] = None;
            }
        }
        let p = prior.iter().map(|b| b.offset).collect::<Vec<_>>();
        let solved = rig.recover(&p, pose, 1., &pins)?;
        // Preserve twist from the source, rotate the primary child axis onto
        // the solved direction and keep every authored segment length.
        let mut child = vec![None; pose.len()];
        for i in (1..pose.len()).rev() {
            child[rig.parents[i]] = Some(i);
        }
        let mut spin = vec![Quat::IDENTITY; pose.len()];
        let mut local = pose.to_vec();
        local[0].offset = solved[0];
        for i in 0..pose.len() {
            let mut desired = prior[i].spin;
            if let Some(j) = child[i] {
                let a = (p[j] - p[i]).try_normalize()?;
                let b = (solved[j] - solved[i]).try_normalize()?;
                desired = (Quat::from_rotation_arc(a, b) * desired).normalize();
            }
            let parent = if i == 0 {
                Quat::IDENTITY
            } else {
                spin[rig.parents[i]]
            };
            spin[i] = desired;
            local[i].spin = (parent.inverse() * desired).normalize();
        }
        let final_points = rig.positions(&local)?;
        let residual = pins
            .iter()
            .map(|&(j, q)| q.distance(final_points[rig.node(j)]))
            .fold(0f32, f32::max);
        self.locks = locks;
        Some(ContactPose {
            local,
            landed,
            contacts: locks.map(|x| x.is_some()),
            residual,
        })
    }
}
#[test]
fn articulation_and_timing() {
    let keys = Speech::new(vec![
        (
            0.1,
            Mouth {
                jaw: 1.,
                ..Default::default()
            },
        ),
        (
            0.3,
            Mouth {
                seal: 1.,
                ..Default::default()
            },
        ),
    ])
    .unwrap();
    assert!(keys.sample(0.06).jaw > 0.95);
    assert_eq!(keys.sample(0.265).jaw, 0.);
    let f = Face::track(Vec3::Z, 0.103, keys.sample(0.1), 0.).unwrap();
    assert!(f.eyes[0].y > 0. && f.eyes[1].y < 0. && f.blink > 0.99);
    let w = Warp {
        start: 2.,
        end: 3.,
        translation: Vec3::X,
        yaw: 0.8,
    };
    let root = Bone {
        offset: Vec3::ZERO,
        spin: Quat::IDENTITY,
    };
    assert_eq!(w.apply(root, 2.5).unwrap().offset.x, 0.5);
    assert_eq!(w.apply(root, 8.).unwrap().offset, Vec3::X);
}
