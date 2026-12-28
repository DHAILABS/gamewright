//! Progressive damage to pre-fractured assemblies of instanced rigid pieces.
use super::{Effect, Vec3, Vfx};
use anyhow::{Result, ensure};
use glam::{Affine3A, Quat};

#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub pose: Affine3A,
    pub strength: f32,
    /// Index of the piece immediately supporting this one. None means grounded.
    pub support: Option<usize>,
    /// Centre-to-ground distance at rest.
    pub clearance: f32,
}
struct Body {
    spec: Piece,
    remaining: f32,
    loose: bool,
    velocity: Vec3,
    spin: Vec3,
    asleep: bool,
}
pub struct Structure {
    bodies: Vec<Body>,
    remainder: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Break {
    pub index: usize,
    pub center: Vec3,
}
impl Structure {
    /// Parents precede dependents. Origins are centres of rotation.
    pub fn new(pieces: impl IntoIterator<Item = Piece>) -> Result<Self> {
        let mut bodies = vec![];
        for spec in pieces {
            ensure!(
                spec.pose.is_finite()
                    && spec.pose.matrix3.determinant().abs() > 1e-9
                    && spec.strength.is_finite()
                    && spec.strength > 0.
                    && spec.clearance.is_finite()
                    && spec.clearance >= 0.
                    && spec.support.is_none_or(|i| i < bodies.len()),
                "invalid fracture piece or support order"
            );
            bodies.push(Body {
                spec,
                remaining: spec.strength,
                loose: false,
                velocity: Vec3::ZERO,
                spin: Vec3::ZERO,
                asleep: false,
            });
        }
        Ok(Self {
            bodies,
            remainder: 0.,
        })
    }
    pub fn poses(&self) -> impl Iterator<Item = Affine3A> + '_ {
        self.bodies.iter().map(|b| b.spec.pose)
    }
    pub fn health(&self, index: usize) -> Option<f32> {
        self.bodies
            .get(index)
            .map(|b| b.remaining / b.spec.strength)
    }
    /// Return each detached piece once, including pieces that lose support.
    pub fn damage(&mut self, at: Vec3, radius: f32, amount: f32, impulse: f32) -> Vec<Break> {
        let mut events = vec![];
        if !at.is_finite()
            || !radius.is_finite()
            || radius <= 0.
            || !amount.is_finite()
            || amount <= 0.
            || !(0.0..=100.).contains(&impulse)
        {
            return events;
        }
        for index in 0..self.bodies.len() {
            let (parents, current) = self.bodies.split_at_mut(index);
            let b = &mut current[0];
            if b.loose {
                continue;
            }
            let center: Vec3 = b.spec.pose.translation.into();
            let delta = center - at;
            let weight = (1. - delta.length() / radius).max(0.);
            b.remaining = (b.remaining - amount * weight).max(0.);
            if b.remaining > 0. && !b.spec.support.is_some_and(|i| parents[i].loose) {
                continue;
            }
            b.remaining = 0.;
            b.loose = true;
            let angle = index as f32 * 2.399963;
            let scatter = Vec3::new(angle.sin(), 0.35, angle.cos());
            b.velocity = impulse * (weight * delta.normalize_or_zero() + scatter * 0.35);
            b.spin = Vec3::new(angle.cos(), 1., angle.sin()) * impulse;
            events.push(Break { index, center });
        }
        events
    }
    /// Integrate decorative pieces at 120 Hz. Host physics owns gameplay colliders.
    pub fn advance(&mut self, dt: f32, floor: impl Fn(f32, f32) -> f32) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        self.remainder += f64::from(dt.min(0.5)) * 120.;
        let ticks = (self.remainder + 1e-6).floor();
        self.remainder -= ticks;
        for _ in 0..ticks as usize {
            for b in &mut self.bodies {
                if !b.loose || b.asleep {
                    continue;
                }
                b.velocity.y -= 9.81 / 120.;
                let mut p = Vec3::from(b.spec.pose.translation) + b.velocity / 120.;
                let h = floor(p.x, p.z) + b.spec.clearance;
                if p.y < h && h.is_finite() {
                    p.y = h;
                    b.velocity *= Vec3::new(0.76, -0.24, 0.76);
                    b.spin *= 0.69;
                    b.asleep = b.velocity.length_squared() < 0.008;
                }
                b.spec.pose.matrix3 = glam::Mat3A::from_quat(Quat::from_scaled_axis(b.spin / 120.))
                    * b.spec.pose.matrix3;
                b.spec.pose.translation = p.into();
            }
        }
    }
}
/// Bound secondary dust and fragments separately from the number of broken pieces.
pub fn scatter(events: &[Break], v: &mut Vfx, fx: &Effect, limit: usize) -> usize {
    events
        .iter()
        .take(limit)
        .filter(|e| v.play(fx, e.center, e.center, e.index as u32).is_some())
        .count()
}
#[test]
fn breaks_are_ordered_and_repeatable() {
    let piece = |i: usize| Piece {
        pose: Affine3A::from_translation(Vec3::Y * i as f32),
        support: i.checked_sub(1),
        strength: 2.,
        clearance: 0.1,
    };
    assert!(Structure::new([piece(1)]).is_err());
    let mut s = Structure::new((0..3).map(piece)).unwrap();
    assert!(s.damage(Vec3::Y, 0.3, 1., 2.).is_empty());
    assert_eq!(s.health(1), Some(0.5));
    let events = s.damage(Vec3::Y, 0.3, 1., 2.);
    assert_eq!(
        events.iter().map(|e| e.index).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert!(s.damage(Vec3::Y, 0.3, 1., 2.).is_empty());
    for _ in 0..12 {
        s.advance(0.5, |_, _| 0.);
    }
    assert!(
        s.poses()
            .skip(1)
            .all(|m| (m.translation.y - 0.1).abs() < 0.001)
    );
}
