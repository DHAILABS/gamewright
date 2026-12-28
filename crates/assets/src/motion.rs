//! Placed models and their parts can turn, slide, swing or follow a repeating path.
//! World time alone determines their poses, keeping wheels in mesh for every viewer.
//! Movement affects drawing only. Collision and navigation keep the original positions.
use glam::{Affine3A, DVec3, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

mod cycle;
pub use cycle::{Cycle, Heat, Track};

/// Lengths are metres in the model's own frame, a named part's measured from its node's origin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    /// A named part with its own heat and no motion.
    #[serde(skip)]
    Still,
    Turn(Turn),
    Slide(Slide),
    Swing(Swing),
    Cycle(#[serde(deserialize_with = "cycle::cycle")] &'static Cycle),
    Track(#[serde(deserialize_with = "cycle::track")] &'static Track),
}

/// Round and round.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    /// The axle's direction. Seen with it pointing at you, it turns anticlockwise.
    pub axis: [f32; 3],
    pub turns: Turns,
    /// Advance a tooth at a time, resting until the next tooth is due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Steps>,
    /// Degrees it is turned already at the beginning of time.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from: f64,
    /// A point on the axle.
    #[serde(default, skip_serializing_if = "is_origin")]
    pub at: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Steps {
    pub per_turn: u32,
    /// Seconds spent moving through one step.
    pub seconds: f64,
}

/// Turns a minute, below 0 the other way round. Two numbers are a fraction: `[60, 12]` is a wheel
/// of 12 teeth that 60 teeth a minute go past. Wheels in mesh share the first number, so none of
/// them is rounded and they never drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged, expecting = "a number or a fraction [numerator, denominator]")]
pub enum Turns {
    Whole(f64),
    Of([f64; 2]),
}

/// To and fro along a line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slide {
    /// The far end, from where the model stands.
    pub by: [f32; 3],
    /// Seconds there and back, both rests with it.
    pub period: Period,
    /// Seconds it rests at each end.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pause: f64,
    /// Override the rest at the far end, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_far: Option<f64>,
    /// Fraction of moving time spent on the outward stroke. Defaults to half.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up_share: Option<f64>,
    /// How many seconds into the period it is at the beginning of time.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from: f64,
}

/// To and fro about a hinge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swing {
    pub axis: [f32; 3],
    /// How far it opens, in the sense of `Turn::axis`.
    pub degrees: f32,
    /// A point on the hinge.
    #[serde(default, skip_serializing_if = "is_origin")]
    pub at: [f32; 3],
    /// Seconds there and back, both rests with it.
    pub period: Period,
    /// Seconds it rests at each end.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pause: f64,
    /// Override the rest at the far end, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_far: Option<f64>,
    /// Fraction of moving time spent on the outward stroke. Defaults to half.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up_share: Option<f64>,
    /// How many seconds into the period it is at the beginning of time.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub from: f64,
}

/// The time of a to and fro.
#[derive(Clone, Copy)]
struct Beat {
    period: Period,
    pause: f64,
    far: f64,
    up: f64,
    from: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.
}
fn is_origin(v: &[f32; 3]) -> bool {
    *v == [0.; 3]
}

impl Turns {
    fn ratio(self) -> [f64; 2] {
        match self {
            Self::Whole(turns) => [turns, 1.],
            Self::Of(of) => of,
        }
    }
}

fn ease(fraction: f64) -> f64 {
    0.5 - 0.5 * (TAU / 2. * fraction.min(1.)).cos()
}

impl Steps {
    fn interval(self, turns: Turns) -> f64 {
        let [passed, whole] = turns.ratio();
        whole / passed.abs() * 60. / f64::from(self.per_turn)
    }
}

impl Turn {
    /// Angle at a nearby clock origin and angular velocity, both in radians.
    /// Keep the gear ratio and world clock in double precision until the phase is reduced.
    pub fn uniform_rotation(&self, origin: f64) -> Option<(f32, f32)> {
        let speed = (self.turns.seconds() * TAU / 60.) as f32;
        if self.steps.is_some() || !speed.is_finite() || speed == 0. { return None; }
        Some((((self.share(origin) + self.from / 360.) * TAU) as f32, speed))
    }
    fn share(&self, seconds: f64) -> f64 {
        let [passed, whole] = self.turns.ratio();
        let phase = seconds / 60. * passed;
        let Some(step) = self.steps else { return phase.rem_euclid(whole) / whole };
        // Apply direction after sampling so reverse wheels start each step together.
        let count = f64::from(step.per_turn);
        let tooth = (phase * passed.signum()).rem_euclid(whole) / whole * count;
        let moved = ease(tooth.fract() * step.interval(self.turns) / step.seconds);
        passed.signum() * (tooth.floor() + moved) / count
    }
}

/// Seconds per repetition. Keep both factors until after reducing the clock.
pub type Period = Turns;
impl Period {
    pub fn seconds(self) -> f64 {
        let [a, b] = self.ratio();
        a / b
    }
    pub fn valid(self) -> bool {
        let [a, b] = self.ratio();
        a > 0. && b > 0. && self.seconds().is_finite() && self.seconds() > 0.
    }
    /// Which repetition contains this time, including the offset supplied by the caller.
    pub fn round(self, seconds: f64) -> f64 {
        let [a, b] = self.ratio();
        (seconds * b / a).floor()
    }
    fn elapsed(self, seconds: f64) -> f64 {
        let [a, b] = self.ratio();
        (seconds * b).rem_euclid(a) / b
    }
}

impl Beat {
    /// 0 at the near end, 1 at the far one, gently in and out of both.
    fn share(self, seconds: f64) -> f64 {
        let moving = self.period.seconds() - (self.pause + self.far);
        let outward = moving * self.up;
        let back = outward + self.far;
        let now = self.period.elapsed(seconds + self.from);
        if now < back {
            ease(now / outward)
        } else {
            1. - ease((now - back) / (moving - outward))
        }
    }
}

impl Slide {
    fn beat(&self) -> Beat {
        Beat {
            period: self.period, pause: self.pause, far: self.pause_far.unwrap_or(self.pause),
            up: self.up_share.unwrap_or(0.5), from: self.from,
        }
    }
}
impl Swing {
    fn beat(&self) -> Beat {
        Beat {
            period: self.period, pause: self.pause, far: self.pause_far.unwrap_or(self.pause),
            up: self.up_share.unwrap_or(0.5), from: self.from,
        }
    }
}

fn about(axis: [f32; 3], at: [f32; 3], angle: f64) -> Affine3A {
    let turn = Quat::from_axis_angle(Vec3::from(axis).normalize(), angle as f32);
    let at = Vec3::from(at);
    Affine3A::from_rotation_translation(turn, at - turn * at)
}

impl Motion {
    /// Bounds of a local box throughout the motion, including extrema between stops.
    pub fn swept(&self, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
        match *self {
            Self::Still => (lo, hi),
            Self::Cycle(c) => c.swept(lo, hi),
            Self::Track(t) => t.swept(lo, hi),
            Self::Slide(s) => {
                let by = Vec3::from(s.by);
                (lo.min(lo + by), hi.max(hi + by))
            }
            Self::Swing(s) => Self::swept_arc(lo, hi, s.axis, s.at, s.degrees.to_radians()),
            Self::Turn(t) => Self::swept_arc(lo, hi, t.axis, t.at, std::f32::consts::TAU),
        }
    }

    fn swept_arc(lo: Vec3, hi: Vec3, axis: [f32; 3], at: [f32; 3], angle: f32) -> (Vec3, Vec3) {
        let at = Vec3::from(at);
        let axis = Vec3::from(axis).normalize() * angle.signum();
        let span = angle.abs().min(std::f32::consts::TAU);
        let (sin, cos) = span.sin_cos();
        let (mut low, mut high) = (lo, hi);
        for x in [lo.x, hi.x] {
            for y in [lo.y, hi.y] {
                for z in [lo.z, hi.z] {
                    let p = Vec3::new(x, y, z);
                    let centre = at + axis * axis.dot(p - at);
                    let u = p - centre;
                    let v = axis.cross(u);
                    let end = centre + u * cos + v * sin;
                    low = low.min(end);
                    high = high.max(end);
                    // Each coordinate is centre + u cos(t) + v sin(t).
                    for i in 0..3 {
                        let radius = u[i].hypot(v[i]);
                        let phase = v[i].atan2(u[i]);
                        if phase.rem_euclid(std::f32::consts::TAU) <= span {
                            high[i] = high[i].max(centre[i] + radius);
                        }
                        if phase + std::f32::consts::PI <= span {
                            low[i] = low[i].min(centre[i] - radius);
                        }
                    }
                }
            }
        }
        (low, high)
    }

    /// Where the world's time has it, from where it stands without a motion.
    pub fn pose(&self, seconds: f64) -> Affine3A {
        match self {
            Self::Still => Affine3A::IDENTITY,
            Self::Cycle(c) => c.pose(seconds),
            Self::Track(t) => t.pose(seconds),
            Self::Turn(t) => about(t.axis, t.at, (t.share(seconds) + t.from / 360.) * TAU),
            Self::Slide(s) => Affine3A::from_translation((Vec3::from(s.by).as_dvec3() * s.beat().share(seconds)).as_vec3()),
            Self::Swing(s) => about(s.axis, s.at, f64::from(s.degrees).to_radians() * s.beat().share(seconds)),
        }
    }
    /// How far it carries a thing beyond the thing's own reach about its origin, at most.
    pub fn reach(&self) -> f32 {
        match self {
            Self::Turn(Turn { at, .. }) | Self::Swing(Swing { at, .. }) => 2. * Vec3::from(*at).length(),
            Self::Slide(s) => Vec3::from(s.by).length(),
            Self::Still => 0.,
            Self::Cycle(c) => c.reach,
            Self::Track(t) => t.reach,
        }
    }
    /// Why its values cannot move anything as written, if so.
    pub fn fault(&self) -> Option<&'static str> {
        let finite = |v: [f32; 3]| v.iter().all(|v| v.is_finite());
        let axis = |v: [f32; 3]| finite(v) && DVec3::from(v.map(f64::from)).length() > 1e-6;
        let beat = |b: Beat| {
            b.from.is_finite() && b.period.valid() && b.pause >= 0. && b.far >= 0.
                && b.pause + b.far < b.period.seconds() && b.up > 0. && b.up < 1.
        };
        const AXIS: &str = "motion: axis must be a direction and at three numbers of metres";
        const BEAT: &str = "motion: rests must leave time to move and up_share must be between 0 and 1";
        match self {
            Self::Still | Self::Cycle(_) | Self::Track(_) => None, // checked when building the tables
            Self::Slide(Slide { period, .. }) | Self::Swing(Swing { period, .. }) if !period.valid() =>
                Some("motion: period needs positive seconds or a fraction of positive numbers"),
            Self::Turn(t) => {
                let runs = match t.turns {
                    Turns::Whole(n) => n.is_finite(),
                    Turns::Of([n, of]) => n.is_finite() && of.is_finite() && of > 0.,
                };
                if !axis(t.axis) || !finite(t.at) {
                    Some(AXIS)
                } else if !runs || !t.from.is_finite() {
                    Some("motion: turns must be a number a minute, or two of which the second is above 0")
                } else if t.steps.is_some_and(|s| {
                    let interval = s.interval(t.turns);
                    s.per_turn == 0 || !interval.is_finite() || !s.seconds.is_finite()
                        || s.seconds <= 0. || s.seconds > interval
                }) {
                    Some("motion: steps need a moving wheel and positive steps that fit the turn")
                } else {
                    None
                }
            }
            Self::Slide(s) if !finite(s.by) => Some("motion: by must be three numbers of metres"),
            Self::Swing(s) if !axis(s.axis) || !finite(s.at) => Some(AXIS),
            Self::Swing(s) if !s.degrees.is_finite() => Some("motion: degrees must be a number"),
            Self::Slide(s) => (!beat(s.beat())).then_some(BEAT),
            Self::Swing(s) => (!beat(s.beat())).then_some(BEAT),
        }
    }
}
