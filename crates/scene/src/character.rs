//! Fixed-step character controls. Metres, Y up, yaw in radians from X toward Z.
use crate::gait::{matching::bend, rig::humanoid::performance::Mouth};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

mod fabric;
pub mod locomotion;
pub mod motion;
pub mod performer;
pub mod social;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Root {
    pub at: Vec3,
    pub yaw: f32,
}
impl Root {
    pub fn rotation(self) -> Quat {
        Quat::from_rotation_y(-self.yaw)
    }
    pub fn world(self, p: Vec3) -> Vec3 {
        self.at + self.rotation() * p
    }
    pub fn local(self, p: Vec3) -> Vec3 {
        self.rotation().inverse() * (p - self.at)
    }
    fn valid(self) -> bool {
        self.at.is_finite() && self.yaw.is_finite()
    }
}
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Foot {
    // Locked in support space, including the toe angle.
    at: Vec3,
    from: Vec3,
    yaw: f32,
    start_yaw: f32,
    elapsed: f32,
    duration: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct Stride {
    pub feet: [Root; 2],
    pub grounded: [bool; 2],
    pub lift: f32,
    pub lean: Vec3,
    pub swing: f32,
}
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub struct Stepper {
    feet: [Foot; 2],
    prior: Option<Root>,
    next: usize,
    velocity: Vec3,
    lean: Vec3,
    support: u64,
}
fn angle(v: f32) -> f32 {
    v.sin().atan2(v.cos())
}
fn ease(x: f32) -> f32 {
    x * x * (3. - 2. * x)
}
impl Stepper {
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    /// Sample both soles against a height query in world coordinates. Use a
    /// different support ID after transferring from a moving platform.
    pub fn step(
        &mut self,
        root: Root,
        support: (u64, Root),
        leg: f32,
        dt: f32,
        mut height: impl FnMut(Vec3) -> Option<f32>,
    ) -> Option<Stride> {
        let (id, base) = support;
        if !root.valid()
            || !base.valid()
            || !(0.15..=4.).contains(&leg)
            || !(0.0001..=0.1).contains(&dt)
        {
            return None;
        }
        let mut next = *self;
        let local = Root {
            at: base.local(root.at),
            yaw: angle(root.yaw - base.yaw),
        };
        let previous = next.prior.unwrap_or(local);
        let displacement = local.at - previous.at;
        let reset = next.prior.is_none()
            || next.support != id
            || displacement.length() > leg * 0.75
            || angle(local.yaw - previous.yaw).abs() > 1.3;
        if reset {
            next = Self::default();
        }
        next.support = id;
        next.prior = Some(local);
        let velocity = if reset {
            Vec3::ZERO
        } else {
            (displacement / dt).with_y(0.).clamp_length_max(4. * leg)
        };
        let dv = velocity - next.velocity;
        next.velocity += dv * (1. - (-dt * 15.).exp());
        next.lean = next
            .lean
            .lerp((dv * 0.19).clamp_length_max(0.24), 1. - (-dt * 8.).exp());
        let speed = next.velocity.length() / leg;
        let duration = (0.31 - 0.086 * speed).clamp(0.14, 0.31);
        let mut result = Stride {
            feet: [Root::default(); 2],
            grounded: [true; 2],
            lift: 0.,
            lean: local.rotation().inverse() * next.lean,
            swing: 0.,
        };
        let mut free = next.feet.iter().all(|f| f.duration == 0.);
        // Only one swing is allowed. Finish a step even if the actor stops.
        for i in [next.next, 1 - next.next] {
            let side = if i == 0 { 1. } else { -1. };
            let ideal = local.world(Vec3::X * side * leg * 0.146);
            let foot = &mut next.feet[i];
            if reset {
                foot.at = ideal;
                foot.yaw = local.yaw;
            }
            let error = (ideal - foot.at).with_y(0.).length();
            if free
                && (error > leg * (0.07 + 0.045 * speed)
                    || angle(local.yaw - foot.yaw).abs() > 0.22)
            {
                foot.from = foot.at;
                foot.start_yaw = foot.yaw;
                foot.duration = duration;
                foot.elapsed = 0.;
                next.next = 1 - i;
                free = false;
            }
            let mut up = 0.;
            if foot.duration > 0. {
                foot.elapsed += dt;
                let t = (foot.elapsed / foot.duration).min(1.);
                let goal =
                    ideal + (next.velocity * foot.duration * 0.47).clamp_length_max(0.27 * leg);
                let ground = height(base.world(goal))? - base.at.y;
                foot.at = foot.from.lerp(goal.with_y(ground), ease(t));
                let arc = (std::f32::consts::PI * t).sin().max(0.);
                up = (0.11 * leg + (ground - foot.from.y).abs() * 0.61) * arc;
                foot.yaw = foot.start_yaw + angle(local.yaw - foot.start_yaw) * ease(t);
                if t >= 1. {
                    foot.duration = 0.;
                } else {
                    result.grounded[i] = false;
                    result.lift = arc * 0.023 * leg;
                }
            }
            let mut sole = base.world(foot.at);
            let ground = height(sole)?;
            if !ground.is_finite() || !sole.is_finite() {
                return None;
            }
            if result.grounded[i] {
                foot.at.y = ground - base.at.y;
                sole.y = ground;
            } else {
                sole.y = sole.y.max(ground) + up;
            }
            result.feet[i] = Root {
                at: sole,
                yaw: base.yaw + foot.yaw,
            };
            result.swing += side * root.local(sole).z / leg;
        }
        *self = next;
        Some(result)
    }
}

/// Two-bone solve in model space. Apply the rotations to the rest axes,
/// preserving segment lengths. A target beyond reach reports a residual.
#[derive(Clone, Copy, Debug)]
pub struct Limb {
    pub joint: Vec3,
    pub tip: Vec3,
    pub rotations: [Quat; 2],
    pub residual: f32,
}
pub fn reach(rest: [Vec3; 3], origin: Vec3, goal: Vec3, pole: Vec3) -> Option<Limb> {
    let [a, b, c] = rest;
    let [joint, tip] = bend(origin, goal, pole, [a.distance(b), b.distance(c)])?;
    let spin = |u: Vec3, v: Vec3| {
        Some(Quat::from_rotation_arc(
            u.try_normalize()?,
            v.try_normalize()?,
        ))
    };
    Some(Limb {
        joint,
        tip,
        rotations: [spin(b - a, joint - origin)?, spin(c - b, tip - joint)?],
        residual: tip.distance(goal),
    })
}

/// Blend authored local-space position targets. Zero weights skip a whole
/// shape. Validate before mutating output so rejected clips preserve the face.
pub fn blend_shapes(targets: &[Vec3], weights: &[f32], out: &mut [Vec3]) -> bool {
    if out.is_empty()
        || out.len().checked_mul(weights.len()) != Some(targets.len())
        || !weights.iter().all(|x| x.is_finite() && x.abs() <= 2.)
        || !targets.iter().all(|v| v.is_finite())
    {
        return false;
    }
    out.fill(Vec3::ZERO);
    for (target, &w) in targets.chunks_exact(out.len()).zip(weights) {
        if w.abs() > 0.00001 {
            for (v, &d) in out.iter_mut().zip(target) {
                *v += d * w;
            }
        }
    }
    true
}

/// Estimate articulation from the audio alone. 25 ms windows at 100 Hz.
/// Low formants bias rounding, upper bands favour spread and unvoiced sounds.
pub fn articulate(samples: &[i16], rate: u32) -> Option<Vec<Mouth>> {
    if !(8000..=192000).contains(&rate) || samples.is_empty() {
        return None;
    }
    let peak = samples.iter().map(|x| x.unsigned_abs()).max()?.max(1) as f32;
    let rate = rate as usize;
    let mut out = vec![];
    for t in 0..(samples.len() * 100).div_ceil(rate) {
        let center = t * rate / 100;
        let s = &samples[center.saturating_sub(rate / 80)..(center + rate / 80).min(samples.len())];
        let power = s.iter().map(|&x| (x as f32 / peak).powi(2)).sum::<f32>() / s.len() as f32;
        let band = |hz: f32| {
            let c = 2. * (std::f32::consts::TAU * hz / rate as f32).cos();
            let (mut p, mut q) = (0., 0.);
            for &x in s {
                let r = x as f32 / peak + c * p - q;
                q = p;
                p = r;
            }
            (p * p + q * q - c * p * q).max(0.).sqrt()
        };
        let a = band(340.) + band(500.) + band(750.);
        let b = band(1300.) + band(2150.) + band(2600.);
        // A soft knee preserves the peaks of successive vowels in loud speech.
        let open = 0.87 * (1. - (-4.5 * (power.sqrt() - 0.009).max(0.)).exp());
        let spread = b / (a + b + 0.0001);
        let shift = (rate / 9600).max(1).min(s.len());
        let slope = s
            .iter()
            .zip(&s[shift..])
            .map(|(&x, &y)| ((x as f32 - y as f32) / peak).powi(2))
            .sum::<f32>();
        let noise = (slope / (power * s.len() as f32 + 1e-7)).sqrt();
        let nasal = (0.46 - noise).max(0.);
        let hiss = (noise - 0.78).max(0.).min(0.35);
        out.push(Mouth {
            jaw: open,
            round: open * (1. - spread).powi(2),
            spread: open * spread,
            // Energy dips reveal short stops. Strongly voiced nasals have
            // little upper-band energy even though the low band stays active.
            seal: (0.5 + 8. * (0.174 - open + nasal * 0.64 - hiss)).clamp(0., 1.),
        });
    }
    // Release the final consonant into the same neutral pose used when
    // playback stops. This is also the last sample in a non-looping clip.
    if peak > 1. {
        out.push(Mouth::default());
    }
    Some(out)
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Capsule {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
}
impl Capsule {
    fn closest(self, p: Vec3) -> Vec3 {
        let ab = self.b - self.a;
        self.a + ab * ((p - self.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0., 1.)
    }
    pub fn depth(self, p: Vec3) -> f32 {
        self.radius - p.distance(self.closest(p))
    }
}
/// World-space cloth strips, hair or hanging equipment. Pins follow the
/// skeleton, edges constrain stretch and capsules project out of the body.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Drape {
    pub points: Vec<Vec3>,
    previous: Vec<Vec3>,
    anchor: Vec3,
    #[serde(default)]
    step: f32,
}
impl Drape {
    pub fn advance(
        &mut self,
        rest: &[Vec3],
        cols: usize,
        dt: f32,
        wind: Vec3,
        body: &[Capsule],
    ) -> bool {
        if cols == 0
            || rest.is_empty()
            || rest.len() % cols != 0
            || !(0.0001..=0.1).contains(&dt)
            || !wind.is_finite()
            || !rest.iter().all(|p| p.is_finite())
            || !body.iter().all(|c| {
                c.radius.is_finite() && c.radius > 0. && c.a.is_finite() && c.b.is_finite()
            })
        {
            return false;
        }
        if self.points.len() != rest.len()
            || self.previous.len() != rest.len()
            || self.anchor.distance(rest[0]) > 1.
        {
            self.anchor = rest[0];
            self.points = rest.to_vec();
            self.previous = self.points.clone();
            self.step = 0.;
        }
        let steps = (dt * 90.).ceil() as usize;
        let h = dt / steps as f32;
        for step in 0..steps {
            let ratio = if self.step > 0. { h / self.step } else { 1. };
            self.step = h;
            let delta = (rest[0] - self.anchor) * (1. - (step + 1) as f32 / steps as f32);
            for (i, &r) in rest.iter().enumerate() {
                let p = self.points[i];
                self.points[i] = if i < cols {
                    r - delta
                } else {
                    p + ((p - self.previous[i]) * ratio * (-h * 7.).exp()).clamp_length_max(h * 5.)
                        + (wind - Vec3::Y * 9.81 + (r - p) * 15.) * h * h
                };
                self.previous[i] = p;
            }
            fabric::solve(&mut self.points, rest, cols, h, body);
        }
        self.anchor = rest[0];
        self.points.iter().all(|p| p.is_finite())
    }
}

#[cfg(test)]
mod tests;
