//! Shared CPU queries for surface meshes, wake events, immersion and pontoons.
//! Y up. Lengths in metres, velocities in m/s, times in seconds.
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wave {
    pub direction: Vec2,
    pub wavelength: f32,
    pub amplitude: f32,
    pub phase: f32,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bank {
    pub center: Vec3,
    pub width: f32,
    pub speed: f32,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wake {
    pub center: Vec2,
    pub start: f32,
    pub amplitude: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum Water {
    Ocean {
        level: f32,
        waves: Vec<Wave>,
        drift: Vec2,
    },
    River {
        channel: Vec<Bank>,
    },
    Lake {
        level: f32,
        center: Vec2,
        radii: Vec2,
    },
}
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub level: f32,
    pub normal: Vec3,
    pub velocity: Vec3,
}
fn xz(p: Vec3) -> Vec2 {
    Vec2::new(p.x, p.z)
}
impl Water {
    pub fn valid(&self) -> bool {
        match self {
            Self::Lake {
                level,
                center,
                radii,
            } => {
                level.is_finite()
                    && center.is_finite()
                    && radii.is_finite()
                    && radii.min_element() > 0.
            }
            Self::Ocean {
                level,
                waves,
                drift,
            } => {
                level.is_finite()
                    && drift.is_finite()
                    && waves.iter().all(|w| {
                        w.direction.try_normalize().is_some()
                            && w.wavelength.is_finite()
                            && w.wavelength > 0.001
                            && w.amplitude.is_finite()
                            && w.phase.is_finite()
                    })
            }
            Self::River { channel } => {
                channel.len() > 1
                    && channel.iter().all(|b| {
                        b.center.is_finite()
                            && b.width.is_finite()
                            && b.width > 0.
                            && b.speed.is_finite()
                    })
                    && channel
                        .windows(2)
                        .all(|p| xz(p[1].center - p[0].center).length_squared() > 1e-6)
            }
        }
    }
    pub fn sample(&self, p: Vec2, t: f32, wakes: &[Wake]) -> Option<Sample> {
        if !p.is_finite() || !t.is_finite() || !self.valid() {
            return None;
        }
        let mut grad = Vec2::ZERO;
        let (mut h, mut velocity) = match self {
            Self::Lake {
                level,
                center,
                radii,
            } => {
                if ((p - *center) / *radii).length_squared() > 1. {
                    return None;
                }
                (*level, Vec3::ZERO)
            }
            Self::Ocean {
                level,
                waves,
                drift,
            } => {
                let mut h = *level;
                let mut v = Vec3::new(drift.x, 0., drift.y);
                for w in waves {
                    let axis = w.direction.normalize();
                    let k = std::f32::consts::TAU / w.wavelength;
                    let omega = (9.81 * k).sqrt();
                    let (s, c) = (k * axis.dot(p - *drift * t) - omega * t + w.phase).sin_cos();
                    h += w.amplitude * s;
                    grad += axis * (k * c * w.amplitude);
                    v += Vec3::new(axis.x * s, -c, axis.y * s) * (omega * w.amplitude);
                }
                (h, v)
            }
            Self::River { channel } => {
                let (_, h, v, g) = channel
                    .windows(2)
                    .filter_map(|seg| {
                        let (a, b) = (seg[0], seg[1]);
                        let d = b.center - a.center;
                        let delta = p - xz(a.center);
                        let along = (delta.dot(xz(d)) / xz(d).length_squared()).clamp(0., 1.);
                        let offset = (delta - along * xz(d)).length() * 2.
                            / (a.width + (b.width - a.width) * along);
                        (offset <= 1.).then(|| {
                            (
                                offset,
                                a.center.y + d.y * along,
                                d.normalize()
                                    * ((a.speed + (b.speed - a.speed) * along)
                                        * (1. - offset.powi(4))),
                                xz(d) * d.y / xz(d).length_squared(),
                            )
                        })
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))?;
                grad = g;
                (h, v)
            }
        };
        for w in wakes {
            let dt = t - w.start;
            if !(0.0..=6.).contains(&dt) {
                continue;
            }
            let d = p - w.center;
            let u = d.length() - dt * 2.4;
            let f = w.amplitude * (-3. * u * u - 1.25 * dt).exp();
            let (s, c) = (12. * u).sin_cos();
            let derivative = f * (12. * c - 6. * u * s);
            h += f * s;
            grad += d * derivative / d.length().max(0.001);
            velocity.y -= 2.4 * derivative + 1.25 * f * s;
        }
        (velocity.is_finite() && grad.is_finite() && h.is_finite()).then(|| Sample {
            level: h,
            normal: Vec3::new(-grad.x, 1., -grad.y).normalize(),
            velocity,
        })
    }
}
/// Sheet edge pairs, from the lip to impact. Sample UV by time of flight.
pub fn falls(lip: Bank, direction: Vec2, pool: f32, steps: u16) -> Option<Vec<[Vec3; 2]>> {
    let d = direction.try_normalize()?;
    if steps == 0
        || !pool.is_finite()
        || !lip.center.is_finite()
        || pool >= lip.center.y
        || !lip.width.is_finite()
        || lip.width <= 0.
        || !lip.speed.is_finite()
    {
        return None;
    }
    let end = (2. * (lip.center.y - pool) / 9.81).sqrt();
    let side = Vec3::new(-d.y, 0., d.x) * lip.width * 0.5;
    Some(
        (0..=steps)
            .map(|i| {
                let t = end * i as f32 / steps as f32;
                let p = lip.center + Vec3::new(d.x * lip.speed, -4.905 * t, d.y * lip.speed) * t;
                [p - side, p + side]
            })
            .collect(),
    )
}
/// Free surface in a rectangular glass. Coordinates are local to its base
/// centre. Integrate the wet volume exactly by clipping the footprint.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vessel {
    pub size: Vec3,
    pub litres: f32,
    #[serde(default)]
    slope: Vec2,
    #[serde(default)]
    velocity: Vec2,
}
#[derive(Clone, Copy, Debug)]
pub struct Fill {
    pub level: f32,
    pub slope: Vec2,
    pub spilled_litres: f32,
}
impl Vessel {
    pub fn new(size: Vec3, litres: f32) -> Option<Self> {
        let s = Self {
            size,
            litres,
            slope: Vec2::ZERO,
            velocity: Vec2::ZERO,
        };
        s.valid().then_some(s)
    }
    pub fn valid(&self) -> bool {
        self.size.is_finite()
            && self.size.min_element() > 0.
            && self.litres.is_finite()
            && (0.0..=self.size.element_product() * 1000.).contains(&self.litres)
            && self.slope.is_finite()
            && self.velocity.is_finite()
    }
    fn volume(&self, h: f32) -> f32 {
        let d = xz(self.size) * self.slope.abs();
        let (a, b) = (d.max_element() as f64, d.min_element() as f64);
        let x = h as f64 + (a + b) * 0.5;
        let wet = if a < 1e-6 {
            x.max(0.)
        } else if b < 1e-6 {
            (x.max(0.).powi(2) - (x - a).max(0.).powi(2)) / (2. * a)
        } else {
            let v = |x: f64| x.max(0.).powi(3);
            (v(x) - v(x - a) - v(x - b) + v(x - a - b)) / (6. * a * b)
        };
        wet as f32 * self.size.x * self.size.z * 1000.
    }
    /// Effective acceleration in vessel space, including gravity minus base acceleration.
    pub fn advance(&mut self, dt: f32, gravity: Vec3, damping: f32, open: bool) -> Option<Fill> {
        if !self.valid()
            || !gravity.is_finite()
            || !(0.0..=1.).contains(&dt)
            || !(0.0..=40.).contains(&damping)
        {
            return None;
        }
        let goal = (xz(gravity) / (-gravity.y).max(0.1)).clamp_length_max(10.);
        let n = (dt * 120.).ceil().max(1.) as usize;
        let step = dt / n as f32;
        for _ in 0..n {
            self.velocity =
                (self.velocity + (goal - self.slope) * (144. * step)) * (-damping * step).exp();
            self.slope += self.velocity * step;
        }
        let edge = xz(self.size).dot(self.slope.abs()) * 0.5;
        let capacity = if !open {
            self.size.element_product() * 1000.
        } else if gravity.y >= 0. {
            0.
        } else {
            self.volume(self.size.y - edge)
        };
        let spilled_litres = (self.litres - capacity).max(0.);
        self.litres -= spilled_litres;
        let (mut lo, mut hi) = (-edge, self.size.y + edge);
        for _ in 0..30 {
            let h = (lo + hi) * 0.5;
            if self.volume(h) - self.volume(h - self.size.y) < self.litres {
                lo = h
            } else {
                hi = h
            }
        }
        Some(Fill {
            level: lo,
            slope: self.slope,
            spilled_litres,
        })
    }
}
#[test]
fn current_ripples_and_spill() {
    let lip = Bank {
        center: Vec3::Y * 3.,
        width: 2.,
        speed: 2.,
    };
    let stream = Water::River {
        channel: vec![
            lip,
            Bank {
                center: Vec3::Z * 10.,
                ..lip
            },
        ],
    };
    let p = Vec2::Y * 5.;
    let s = stream.sample(p, 1., &[]).unwrap();
    assert_eq!(s.level, 1.5);
    assert!(s.velocity.z > 1. && s.normal.z > 0.);
    assert!(stream.sample(p + Vec2::X * 2., 1., &[]).is_none());
    assert_ne!(
        stream
            .sample(
                p,
                1.,
                &[Wake {
                    center: p,
                    start: 0.9,
                    amplitude: 0.1
                }]
            )
            .unwrap()
            .level,
        s.level
    );
    assert!(falls(lip, Vec2::X, 0., 8).unwrap()[8][0].y.abs() < 1e-5);
    let mut v = Vessel::new(Vec3::splat(0.1), 0.9).unwrap();
    let tilted = Vec3::new(5., -9., 1.);
    let f = v.advance(0.5, tilted, 9., false).unwrap();
    assert_eq!(f.spilled_litres, 0.);
    assert!((v.volume(f.level) - v.volume(f.level - 0.1) - 0.9).abs() < 1e-4);
    let f = v.advance(0.1, tilted, 9., true).unwrap();
    assert!(f.spilled_litres > 0.1);
    assert!((v.litres + f.spilled_litres - 0.9).abs() < 1e-5);
}
