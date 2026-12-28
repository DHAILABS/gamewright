//! Search sampled motion in actor space. A continuing segment advances at a
//! fractional rate. Search is sparse, but pose and contact solve run at 60 Hz.
use super::{
    Root, angle,
    motion::{Frame, Posture},
};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy)]
struct Feature {
    path: [Vec2; 3],
    velocity: [Vec3; 2],
}
pub(super) struct Index {
    features: Vec<Vec<Feature>>,
    weight: [f32; 5],
}
impl Index {
    pub fn build(clips: &[Vec<Frame>]) -> Self {
        // Pooled variance within each vector channel. A nearly constant axis
        // (straight-line source takes) cannot dominate the search.
        let mut sum = [[0.; 3]; 5];
        let mut sq = [0.; 5];
        let mut count = 0.;
        let features = clips
            .iter()
            .map(|c| {
                (0..c.len())
                    .map(|i| {
                        let mut path = [Vec2::ZERO; 3];
                        let mut p = Vec2::ZERO;
                        for j in 0..36 {
                            p += c[(i + j) % c.len()].velocity / 60.;
                            if j % 12 == 11 {
                                path[j / 12] = p
                            }
                        }
                        let velocity = derivative(c, i);
                        let feet = c[i].feet;
                        for (j, v) in [
                            path[0].extend(0.),
                            path[1].extend(0.),
                            path[2].extend(0.),
                            feet[0],
                            velocity[0],
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            for x in if j == 3 {
                                [v, feet[1]]
                            } else if j == 4 {
                                [v, velocity[1]]
                            } else {
                                [v, v]
                            } {
                                let x = x.as_dvec3();
                                sum[j] = (glam::DVec3::from(sum[j]) + x).to_array();
                                sq[j] += x.length_squared();
                            }
                        }
                        count += 2.;
                        Feature { path, velocity }
                    })
                    .collect()
            })
            .collect();
        let weight = std::array::from_fn(|i| {
            let variance = sq[i] / count - (glam::DVec3::from(sum[i]) / count).length_squared();
            [2., 1., 0.8, 0.52, 0.22][i] / (variance as f32).max(0.006)
        });
        Self { features, weight }
    }
    fn select(
        &self,
        clips: &[Vec<Frame>],
        player: &Player,
        wanted: Vec2,
        continuing: usize,
    ) -> (usize, usize) {
        let mut best = (f32::INFINITY, 0, 0);
        let w = self.weight;
        for (i, c) in clips.iter().enumerate() {
            for (j, record) in c.iter().enumerate() {
                let f = self.features[i][j];
                let mut cost = 0.;
                for (k, offset) in f.path.into_iter().enumerate() {
                    cost += offset.distance_squared(wanted * (k + 1) as f32 * 0.2) * w[k];
                }
                if cost > best.0 {
                    continue;
                }
                if player.valid {
                    let advance = i == player.clip && j == continuing;
                    if !advance {
                        // Do not repeatedly jump a few frames along the same take.
                        if i == player.clip {
                            continue;
                        }
                        cost += 0.26;
                    }
                    for k in 0..2 {
                        cost += (record.feet[k].distance_squared(player.points[k]) * w[3]
                            + f.velocity[k].distance_squared(player.velocity[k]) * w[4])
                            .min(1.25);
                        if record.contacts[k] != player.contacts[k] {
                            cost += 0.42
                        }
                    }
                }
                if cost < best.0 {
                    best = (cost, i, j)
                }
            }
        }
        (best.1, best.2)
    }
}
fn derivative(c: &[Frame], i: usize) -> [Vec3; 2] {
    std::array::from_fn(|k| {
        (c[(i + 1) % c.len()].feet[k] - c[(i + c.len() - 1) % c.len()].feet[k]) * 30.
    })
}

/// An idle pose has no swing phase of its own. Store the start relative to
/// the support so a slow step also works on a rotating platform.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct Adjustment {
    foot: usize,
    start: Root,
    tick: u8,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Player {
    valid: bool,
    pub clip: usize,
    cursor: f32,
    wait: u8,
    pub searches: u64,
    pub switches: u64,
    previous_speed: Vec2,
    points: [Vec3; 4],
    velocity: [Vec3; 4],
    offset: [Vec3; 4],
    residual: [Vec3; 4],
    contacts: [bool; 2],
    anchors: [Option<Root>; 2],
    support: u64,
    last: [Vec3; 2],
    #[serde(default)]
    posture: Posture,
    #[serde(default)]
    last_root: Option<Vec3>,
    #[serde(default)]
    adjustment: Option<Adjustment>,
}
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub struct Performance {
    pub feet: [Root; 2],
    pub hands: [Vec3; 2],
    pub planted: [bool; 2],
    pub velocity: Vec2,
    pub phase: f32,
    pub pitch: [f32; 2],
    #[serde(default)]
    pub posture: Option<Posture>,
}
impl Player {
    pub fn frame(&self) -> u32 {
        self.cursor.floor() as u32
    }
    /// Root and contacts are in world space. Motion samples use metres in
    /// heading space. Support changes and teleports invalidate old anchors.
    pub fn step(
        &mut self,
        library: &super::motion::Motions,
        root: Root,
        support: (u64, Root),
        speed: Vec2,
        mut ground: impl FnMut(Vec3) -> f32,
    ) -> Option<Performance> {
        if !root.valid() || !support.1.valid() || !speed.is_finite() {
            return None;
        }
        let mut s = self.clone();
        let clips = &library.clips;
        if s.last_root.is_some_and(|p| p.distance(root.at) > 1.5)
            || s.support != support.0
            || s.clip >= clips.len()
            || !s.cursor.is_finite()
            || s.cursor < 0.
            || s.cursor >= clips[s.clip].len() as f32
        {
            s = Self::default()
        }
        s.support = support.0;
        s.last_root = Some(root.at);
        let travel = speed.length().min(8.);
        let source = clips[s.clip][s.frame() as usize].velocity.length();
        let rate = if source > 0.01 {
            (travel / source).clamp(0.65, 1.44)
        } else {
            1.
        };
        s.cursor = (s.cursor + rate) % clips[s.clip].len() as f32;
        let mut jump = false;
        if !s.valid || s.wait == 0 || speed.distance(s.previous_speed) > 0.65 {
            // The bundled database has forward cycles. Match stride length
            // during a pivot, then warp the foot path onto actual travel.
            let query = if library.forward_only {
                Vec2::Y * travel
            } else {
                speed
            };
            let (i, j) = library.index.select(clips, &s, query, s.frame() as usize);
            if !s.valid || i != s.clip {
                jump = s.valid;
                s.switches += jump as u64;
                s.clip = i;
                s.cursor = j as f32;
            }
            s.wait = 5;
            s.searches += 1;
        } else {
            s.wait -= 1
        }
        s.previous_speed = speed;
        let c = &clips[s.clip];
        let i = s.frame() as usize;
        let a = c[i];
        let b = c[(i + 1) % c.len()];
        let contact = if s.cursor.fract() < 0.5 {
            a.contacts
        } else {
            b.contacts
        };
        let clip_speed = a.velocity.length();
        let scale = if clip_speed > 0.01 {
            (travel / clip_speed).clamp(0.55, 1.55)
        } else {
            1.
        };
        let stride = scale / scale.clamp(0.65, 1.44);
        let v = speed.try_normalize().unwrap_or(Vec2::Y);
        let transform = |x: Vec3, foot: bool| {
            if !foot || !library.forward_only {
                return x;
            }
            Vec3::new(x.x + x.z * stride * v.x, x.y, x.z * stride * v.y)
        };
        for k in 0..4 {
            let at = |f: Frame| if k < 2 { f.feet[k] } else { f.hands[k - 2] };
            let raw = transform(at(a).lerp(at(b), s.cursor.fract()), k < 2);
            let derivative = transform(at(b) - at(a), k < 2) * 60. * scale.clamp(0.65, 1.44);
            if jump {
                s.offset[k] = s.points[k] - raw;
                s.residual[k] = (s.velocity[k] - derivative).clamp_length_max(4.);
            }
            // Exact critically damped decay of position and velocity error.
            let damping = 28.;
            let inter = s.residual[k] + s.offset[k] * damping;
            let decay = (-damping / 60.).exp();
            s.offset[k] = (s.offset[k] + inter / 60.) * decay;
            s.residual[k] = (s.residual[k] - inter * (damping / 60.)) * decay;
            s.points[k] = raw + s.offset[k];
            s.velocity[k] = derivative + s.residual[k];
        }
        let mut out = Performance {
            velocity: speed,
            phase: s.cursor / c.len() as f32,
            ..Default::default()
        };
        if let Some(postures) = &library.posture {
            let take = &postures[s.clip];
            let next = take[i].mix(take[(i + 1) % take.len()], s.cursor.fract());
            s.posture = if s.valid {
                s.posture.mix(next, 0.42)
            } else {
                next
            };
            out.posture = Some(s.posture);
        }
        let base = support.1;
        // Moving very slowly, turning on the spot, or coming to rest with a
        // wide stance can leave the best match at idle. Lift the foot with
        // the greatest error and keep the other anchored until touchdown.
        let idle = clip_speed < 0.01 && contact == [true; 2] && travel < 0.58;
        if !idle {
            s.adjustment = None;
        } else if s.adjustment.is_none() && s.anchors.iter().all(Option::is_some) {
            let mut threshold = 1.;
            for k in 0..2 {
                let start = s.anchors[k]?;
                let delta = base.world(start.at) - root.world(a.feet[k]);
                let twist = angle(start.yaw + base.yaw - root.yaw);
                let error =
                    delta.with_y(0.).length_squared() / 0.105_f32.powi(2) + (twist / 0.48).powi(2);
                if error > threshold {
                    threshold = error;
                    s.adjustment = Some(Adjustment {
                        foot: k,
                        start,
                        tick: 0,
                    });
                }
            }
        }
        for k in 0..2 {
            let mut p = root.world(s.points[k]);
            let desired = p.with_y(ground(p));
            let mut planted = contact[k];
            if !planted {
                s.anchors[k] = None;
            }
            if !idle && let Some(lock) = s.anchors[k] {
                let foot = base.world(lock.at);
                if (foot - root.at).with_y(0.).length() > 0.49
                    || angle(lock.yaw + base.yaw - root.yaw).abs() > 0.86
                {
                    s.anchors[k] = None;
                    planted = false;
                }
            }
            let yaw;
            if let Some(step) = s.adjustment.filter(|step| step.foot == k) {
                let tick = step.tick.saturating_add(1);
                let t = (tick as f32 / 13.).min(1.);
                let blend = super::ease(t);
                let end = root.world(a.feet[k]);
                p = base.world(step.start.at).lerp(end, blend);
                p.y = ground(p) + 0.045 * 4. * t * (1. - t);
                let start = base.yaw + step.start.yaw;
                yaw = start + angle(root.yaw - start) * blend;
                planted = tick >= 13;
                s.anchors[k] = planted.then_some(Root {
                    at: base.local(p),
                    yaw: yaw - base.yaw,
                });
                s.adjustment = (!planted).then_some(Adjustment { tick, ..step });
            } else if planted {
                let mut plant = base.local(desired);
                if s.valid && s.anchors[k].is_none() {
                    let delta = (plant - s.last[k]).with_y(0.);
                    if delta.length_squared() > 0.125 * 0.125 {
                        plant = s.last[k] + delta.clamp_length_max(0.125);
                        plant.y = ground(base.world(plant)) - base.at.y;
                    }
                }
                let lock = s.anchors[k].get_or_insert(Root {
                    at: plant,
                    yaw: root.yaw - base.yaw,
                });
                p = base.world(lock.at);
                yaw = base.yaw + lock.yaw;
            } else {
                p.y = desired.y + s.points[k].y.max(0.);
                if s.valid {
                    let prev = base.world(s.last[k]);
                    p = prev + (p - prev).clamp_length_max(0.145);
                    p.y = p.y.max(ground(p));
                }
                yaw = root.yaw;
            }
            let probe = glam::Quat::from_rotation_y(-yaw) * Vec3::Z * 0.12;
            let slope = ((ground(p - probe) - ground(p + probe)) / 0.24).atan();
            if !p.is_finite() || !slope.is_finite() {
                return None;
            }
            out.pitch[k] = (slope
                + if planted {
                    0.
                } else {
                    (-s.points[k].z * 1.45).clamp(-0.28, 0.9)
                })
            .clamp(-0.6, 1.12);
            s.last[k] = base.local(p);
            out.feet[k] = Root { at: p, yaw };
            out.planted[k] = planted;
            out.hands[k] = s.points[k + 2];
        }
        s.contacts = out.planted;
        s.valid = true;
        *self = s;
        Some(out)
    }
}
