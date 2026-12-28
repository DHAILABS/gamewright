//! Fixed-step pose search, contact constraints and active point-mass bodies.
//! Recordings store feet and hands relative to the root (positive Z forward).
use super::{
    Capsule, Drape, Root,
    locomotion::{Index, Performance, Player},
};
use crate::gait::matching::{Library, Sample, bend};
use glam::{Vec2, Vec3, vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub feet: [Vec3; 2],
    pub hands: [Vec3; 2],
    pub contacts: [bool; 2],
    pub velocity: Vec2,
}
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Posture {
    /// Absolute scaled rotation axes in heading space, and vertical bob in metres.
    pub hip: Vec3,
    pub chest: Vec3,
    pub lift: f32,
}
impl Posture {
    pub(super) fn mix(self, b: Self, t: f32) -> Self {
        Self {
            hip: self.hip.lerp(b.hip, t),
            chest: self.chest.lerp(b.chest, t),
            lift: self.lift + (b.lift - self.lift) * t,
        }
    }
}
pub struct Motions {
    pub(super) forward_only: bool,
    pub(super) posture: Option<Vec<Vec<Posture>>>,
    db: Library,
    pub(super) clips: Vec<Vec<Frame>>,
    pub(super) index: Index,
}
impl Motions {
    pub fn new(clips: Vec<Vec<Frame>>) -> Option<Self> {
        if clips.is_empty() || clips.len() > u16::MAX as usize {
            return None;
        }
        let mut samples = vec![];
        for (i, clip) in clips.iter().enumerate() {
            if clip.is_empty() || clip.len() > 60000 {
                return None;
            }
            for (j, f) in clip.iter().enumerate() {
                if !f.velocity.is_finite()
                    || f.velocity.length() > 100.
                    || !f
                        .hands
                        .iter()
                        .chain(&f.feet)
                        .all(|v| v.is_finite() && v.length() < 5.)
                {
                    return None;
                }
                let future = (0..18)
                    .map(|n| clip[(j + n) % clip.len()].velocity / 60.)
                    .sum();
                samples.push(Sample {
                    clip: i as u16,
                    frame: j as u32,
                    mode: 0,
                    speed: f.velocity,
                    future,
                    feet: f.feet,
                    contacts: f.contacts,
                });
            }
        }
        Some(Self {
            forward_only: clips
                .iter()
                .flatten()
                .all(|f| f.velocity.y >= 0. && f.velocity.x.abs() < 0.0001),
            posture: None,
            db: Library::new(samples).ok()?,
            index: Index::build(&clips),
            clips,
        })
    }
    pub fn with_posture(mut self, postures: Vec<Vec<Posture>>) -> Option<Self> {
        if self.clips.len() != postures.len()
            || self.clips.iter().zip(&postures).any(|(c, p)| {
                c.len() != p.len()
                    || p.iter().any(|x| {
                        !(x.hip.length() <= 3.15 && x.chest.length() <= 3.15 && x.lift.abs() <= 0.5)
                    })
            })
        {
            return None;
        }
        self.posture = Some(postures);
        Some(self)
    }
    pub fn search(&self, query: Sample) -> Option<(u16, u32, Frame)> {
        let s = self.db.nearest(&query)?;
        Some((
            s.clip,
            s.frame,
            self.clips[s.clip as usize][s.frame as usize],
        ))
    }
}
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
pub enum Move {
    Vault,
    Climb,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Traversal {
    pub kind: Move,
    from: Vec3,
    to: Vec3,
    lip: Vec3,
    pub duration: u32,
}
impl Traversal {
    /// Caller supplies a swept clear landing and the near top of the obstacle.
    pub fn plan(from: Vec3, lip: Vec3, to: Vec3, clear: bool) -> Option<Self> {
        let height = lip.y - from.y;
        if !clear
            || ![from, lip, to].iter().all(|v| v.is_finite())
            || !(0.15..=2.3).contains(&height)
            || (lip - from).with_y(0.).length() > 1.45
            || (to - lip).with_y(0.).length() > 2.8
            || (to.y - lip.y).abs() > 2.3
        {
            return None;
        }
        let kind = if height <= 1.05 {
            Move::Vault
        } else {
            Move::Climb
        };
        Some(Self {
            kind,
            from,
            lip,
            to,
            duration: if kind == Move::Vault { 32 } else { 68 },
        })
    }
    pub fn sample(self, tick: u32) -> (Vec3, Option<Vec3>) {
        let t = (tick as f32 / self.duration as f32).min(1.);
        let ease = |v: f32| v * v * (3. - 2. * v);
        let mut p = self
            .from
            .lerp(self.to, ease(((t - 0.24) / 0.76).clamp(0., 1.)));
        let top = self.lip.y + 0.15;
        p.y = if t < 0.40 {
            self.from.y + (top - self.from.y) * ease(t / 0.40)
        } else {
            top + (self.to.y - top) * ease(((t - 0.74) / 0.26).clamp(0., 1.))
        };
        (p, (0.1..0.68).contains(&t).then_some(self.lip))
    }
}
pub const LINKS: [(usize, usize); 14] = [
    (0, 1),
    (1, 2),
    (0, 3),
    (3, 4),
    (4, 5),
    (0, 6),
    (6, 7),
    (7, 8),
    (1, 9),
    (9, 10),
    (10, 11),
    (1, 12),
    (12, 13),
    (13, 14),
];
/// Pelvis, chest, head, two leg chains and two arm chains. Shared joints let
/// conflicting wrist and ankle constraints move the torso rather than stretch.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Body {
    pub joints: [Vec3; 15],
    previous: [Vec3; 15],
    root: Option<Root>,
    #[serde(default)]
    pub player: Player,
    #[serde(default)]
    pub performance: Performance,
    pub cape: Drape,
    pub hair: Drape,
    pub clip: u16,
    pub frame: u32,
}
impl Body {
    pub fn impulse(&mut self, joint: usize, velocity: Vec3) -> bool {
        if self.root.is_none() || joint >= 15 || !velocity.is_finite() {
            return false;
        }
        self.previous[joint] -= velocity.clamp_length_max(20.) / 60.;
        true
    }
    /// 'drive' zero releases the whole body, one tracks the matched pose.
    pub fn solve(
        &mut self,
        root: Root,
        motions: &Motions,
        hands: [Option<Vec3>; 2],
        drive: f32,
        mut floor: impl FnMut(Vec3) -> f32,
        wind: Vec3,
    ) -> Option<()> {
        if !root.valid()
            || !wind.is_finite()
            || !(0.0..=1.).contains(&drive)
            || !hands.iter().flatten().all(|v| v.is_finite())
        {
            return None;
        }
        let mut next = self.clone();
        let reset = self.root.is_none_or(|p| p.at.distance(root.at) > 1.5);
        let v = if reset {
            Vec3::ZERO
        } else {
            root.rotation().inverse() * (root.at - self.root?.at) * 60.
        };
        let speed = Vec2::new(v.x, v.z);
        if reset {
            next.player = Player::default();
        }
        let s = next
            .player
            .step(motions, root, (0, Root::default()), speed, &mut floor)?;
        next.performance = s;
        next.clip = next.player.clip as u16;
        next.frame = next.player.frame();
        next.root = Some(root);
        let mut targets = [Vec3::ZERO; 15];
        let forward = root.rotation() * Vec3::Z;
        let side = root.rotation() * Vec3::X;
        targets[0] =
            root.at + Vec3::Y * (0.87 + (s.feet[0].at.y.max(s.feet[1].at.y) - root.at.y) * 0.09);
        targets[1] = targets[0] + Vec3::Y * 0.49 + forward * 0.035;
        targets[2] = targets[1] + Vec3::Y * 0.29;
        for i in 0..2 {
            let sign = if i == 0 { 1. } else { -1. };
            let l = 3 + 3 * i;
            let a = l + 6;
            targets[l] = targets[0] + side * (0.13 * sign);
            targets[a] = targets[1] + side * (0.21 * sign);
            let foot = s.feet[i].at + Vec3::Y * 0.065;
            let goal = foot;
            let [k, end] = bend(targets[l], goal, forward, [0.45, 0.46])?;
            targets[l + 1] = k;
            targets[l + 2] = end;
            let [elbow, end] = bend(
                targets[a],
                hands[i].unwrap_or_else(|| root.world(s.hands[i])),
                -forward + side * sign * 0.4 - Vec3::Y,
                [0.31, 0.34],
            )?;
            targets[a + 1] = elbow;
            targets[a + 2] = end;
        }
        for i in 0..15 {
            let mut p = self.joints[i];
            if reset {
                p = targets[i]
            }
            let velocity = if reset {
                Vec3::ZERO
            } else {
                (p - self.previous[i]).clamp_length_max(0.28) * 0.96
            };
            next.joints[i] = (p + velocity - Vec3::Y * 0.002725).lerp(targets[i], drive * 0.44);
            next.previous[i] = p;
        }
        let p = &mut next.joints;
        for _ in 0..12 {
            for i in 0..2 {
                if s.planted[i] {
                    let k = 5 + 3 * i;
                    p[k] = p[k].lerp(s.feet[i].at + Vec3::Y * 0.065, drive);
                }
                if let Some(hand) = hands[i] {
                    let k = 11 + 3 * i;
                    p[k] = p[k].lerp(p[k] + (hand - p[k]).clamp_length_max(0.12), drive);
                }
            }
            for (a, b) in LINKS {
                let d = p[b] - p[a];
                let rest = targets[a].distance(targets[b]);
                let adjust = (d - d.normalize_or_zero() * rest) * 0.5;
                p[a] += adjust;
                p[b] -= adjust;
            }
            for j in p.iter_mut() {
                let h = floor(*j);
                if !h.is_finite() {
                    return None;
                }
                j.y = j.y.max(h + 0.06);
            }
        }
        let body = [Capsule {
            a: p[0],
            b: p[1],
            radius: 0.19,
        }];
        let mut cloth = vec![];
        let mut hair = vec![];
        for r in 0..6 {
            let t = r as f32 / 5.;
            for c in [-1., 0., 1.] {
                cloth.push(
                    p[1] + side * c * (0.21 + t * 0.12)
                        - forward * (0.22 + t * 0.1)
                        - Vec3::Y * t * 0.8,
                );
            }
            hair.push(p[2] - forward * 0.19 - Vec3::Y * t * 0.4);
        }
        if !next.cape.advance(&cloth, 3, 1. / 60., wind, &body)
            || !next.hair.advance(&hair, 1, 1. / 60., wind * 1.5, &body)
        {
            return None;
        }
        if !p.iter().all(|p| p.is_finite()) {
            return None;
        }
        *self = next;
        Some(())
    }
}
/// A critically damped grip. Heavy objects lag and break away beyond reach.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Held {
    pub at: Vec3,
    pub velocity: Vec3,
}
impl Held {
    pub fn step(&mut self, hand: Option<Vec3>, mass: f32, ground: f32) -> bool {
        if !mass.is_finite() || mass <= 0. || !ground.is_finite() {
            return false;
        }
        let grip = hand.filter(|p| p.distance(self.at) < 1.4);
        if let Some(p) = grip {
            let k = 36. / mass.sqrt().max(1.);
            self.velocity += ((p - self.at) * k * k - self.velocity * (2. * k)) / 60.;
        } else {
            self.velocity.y -= 9.81 / 60.;
        }
        self.at += self.velocity / 60.;
        if self.at.y < ground {
            self.at.y = ground;
            self.velocity *= vec3(0.85, -0.25, 0.85);
        }
        grip.is_some()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn climb_and_fall() {
        let m = Motions::new(vec![vec![Frame {
            velocity: Vec2::ZERO,
            feet: [Vec3::ZERO; 2],
            contacts: [true; 2],
            hands: [Vec3::Y; 2],
        }]])
        .unwrap();
        let mut b = Body::default();
        let solve = |b: &mut Body, d| {
            b.solve(
                Root::default(),
                &m,
                [None, Some(vec3(-0.3, 1.1, 0.38))],
                d,
                |v| v.x * 0.1,
                Vec3::X,
            )
            .unwrap()
        };
        for _ in 0..30 {
            solve(&mut b, 1.)
        }
        assert!(b.joints[14].distance(vec3(-0.3, 1.1, 0.38)) < 0.03);
        assert!(b.impulse(2, Vec3::X * 6.));
        for _ in 0..120 {
            solve(&mut b, 0.)
        }
        assert!(b.joints[2].y < 0.5);
        for _ in 0..60 {
            solve(&mut b, 1.)
        }
        assert!(b.joints[2].y > 1.5);
        for (y, kind) in [(0.7, Move::Vault), (1.6, Move::Climb)] {
            let t = Traversal::plan(
                Vec3::ZERO,
                vec3(0., y, 0.8),
                Vec3::Z * 2. + Vec3::Y * y,
                true,
            )
            .unwrap();
            assert_eq!(t.kind, kind);
            assert_eq!(t.sample(t.duration).0.y, y);
            assert!(t.sample(15).1.is_some());
        }
    }
}
