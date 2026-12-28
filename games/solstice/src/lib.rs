//! Solstice. The web game and the offline film share the world, controls and 60 Hz simulation.
use glam::{Mat4, Vec3, vec2, vec3};
use std::f32::consts::{PI, TAU};
pub mod mesh;
pub fn gate() -> gw_spatial::Portal {
    use glam::Quat;
    gw_spatial::Portal::new(
        vec3(0., 2.72, 49.),
        Quat::IDENTITY,
        vec3(132., 18., -61.),
        Quat::from_rotation_y(0.76),
        2.17,
    )
    .unwrap()
}

const STEP: f32 = 1. / 60.;
pub fn smooth(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
pub fn ease(x: f32, a: f32, b: f32) -> f32 {
    smooth((x - a) / (b - a))
}
pub fn hash(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e3779b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x as f32 / u32::MAX as f32
}
pub fn water(x: f32, z: f32) -> f32 {
    vec2((x + 0.78 * (z * 0.58).sin()) / 14., (z - 27.) / 9.2).length()
}
pub fn ground(x: f32, z: f32) -> f32 {
    let d = water(x, z);
    let noise = (x * 0.87 + z * 0.7).sin() * 0.13
        + (x * 0.27 - z * 0.37).sin() * 0.4
        + (x * 0.45 + z * 0.29).cos() * 0.25;
    let bank = (x.abs() - 4.).max(0.) * 0.24;
    let trail = (x - (z * 0.42).sin()).abs();
    let path = 0.35 + noise * 0.09 + ease(z, 37., 48.) * 0.33;
    let y = path + (noise + bank) * ease(trail, 2.5, 7.5) * ease(d, 1., 1.5);
    let shore = ease(d, 0.88, 1.17);
    (-1.1 + (d * 0.9).min(0.78)) * (1. - shore) + y * shore
}
pub fn at(x: f32, z: f32) -> Vec3 {
    vec3(x, ground(x, z), z)
}
#[derive(Clone, Copy, Default)]
pub struct Controls {
    pub x: f32,
    pub z: f32,
    pub turn: f32,
    pub cast: u32,
}
#[derive(Clone, Copy)]
pub struct Cast {
    pub start: f32,
    pub from: Vec3,
    pub target: Vec3,
    pub kind: u32,
}
pub struct Game {
    pub tick: u32,
    pub pos: Vec3,
    pub yaw: f32,
    pub stride: f32,
    pub speed: f32,
    pub cast: Cast,
    pub events: [f32; 4],
    pub marks: [Vec3; 28],
    pub foot: u32,
    pub level: u32,
    pub finished: f32,
}
impl Default for Game {
    fn default() -> Self {
        Self {
            tick: 0,
            pos: at(0., -3.),
            yaw: 0.,
            stride: 0.,
            speed: 0.,
            cast: Cast {
                start: -100.,
                from: Vec3::ZERO,
                target: Vec3::ZERO,
                kind: 0,
            },
            events: [-100.; 4],
            marks: [Vec3::splat(-90.); 28],
            foot: 0,
            level: 0,
            finished: -1.,
        }
    }
}
pub const TARGETS: [Vec3; 4] = [
    vec3(0., 1.84, 9.),
    vec3(0., 0., 19.),
    vec3(0., 1.62, 39.6),
    vec3(0., 2.36, 49.),
];
pub const STOPS: [f32; 4] = [5., 15.8, 36.95, 45.8];
pub const SPELLS: [u32; 4] = [1, 2, 1, 3];
pub const CAST_TIMES: [f32; 4] = [6., 12.5, 23., 31.];
pub const DURATION: f32 = 46.;
impl Game {
    pub fn seconds(&self) -> f32 {
        self.tick as f32 * STEP
    }
    pub fn age(&self, i: usize) -> f32 {
        if self.events[i] < 0. {
            -100.
        } else {
            self.seconds() - self.events[i]
        }
    }
    pub fn stage(&self) -> usize {
        self.level.min(3) as usize
    }
    pub fn frozen(&self) -> f32 {
        ease(self.age(1), 0., 3.5)
    }
    pub fn available(&self) -> bool {
        self.level < 4 && self.pos.distance(TARGETS[self.stage()]) < 6.4
    }
    /// The guide steers using the same movement, cast range, collisions and cooldown as a player.
    pub fn guide(&self) -> Controls {
        let i = self.stage();
        let t = self.seconds();
        let z = self.pos.z;
        let resume = if self.level == 0 {
            1.9
        } else {
            CAST_TIMES[self.level as usize - 1]
                + match self.level {
                    2 => 3.55,
                    3 => 3.7,
                    4 => 3.85,
                    _ => 2.42,
                }
        };
        let goal = if self.level == 4 { 69. } else { STOPS[i] };
        let desired = (z * 0.36).sin() * 0.92 * ease(z, 48., 38.);
        let mut c = Controls::default();
        if t >= resume && z < goal {
            c.z = 1.;
            c.x = ((desired - self.pos.x) * 0.65).clamp(-0.25, 0.25);
        }
        if self.level < 4 && t >= CAST_TIMES[i] && self.available() {
            c.cast = SPELLS[i]
        }
        c
    }
    pub fn step(&mut self, c: Controls) {
        self.tick += 1;
        let t = self.seconds();
        self.yaw += c.turn * STEP;
        let forward = vec3(self.yaw.sin(), 0., self.yaw.cos());
        let motion = (forward * c.z + vec3(forward.z, 0., -forward.x) * c.x).clamp_length_max(1.);
        let mut q = self.pos + motion * (4.12 * STEP);
        // Keep the walkable corridor on solid ground, even when the ice retreats.
        let width = 2.21
            + 1.28 * ease(q.z, 18., 22.) * ease(q.z, 36., 32.) * (1. - ease(self.age(3), 0., 3.));
        q.x = q.x.clamp(-width, width);
        q.z = q.z.clamp(-6., 73.);
        if self.age(0) < 1.65 {
            q.z = q.z.min(7.6);
        }
        if self.age(2) < 2.76 {
            q.z = q.z.min(38.2);
        }
        if self.age(3) < 2.17 {
            q.z = q.z.min(47.95);
        }
        let aperture = gate();
        let h = Vec3::Y * 1.04;
        let floor = if q.z >= 49. { 0.68 } else { ground(q.x, q.z) };
        q.y = floor.max(0.048);
        let back = self.pos.z >= 49.;
        if back != (q.z >= 49.) {
            let (a, b) = if back { (q, self.pos) } else { (self.pos, q) };
            if !aperture.crossed(a + h, b + h, 0.45) {
                q.z = self.pos.z;
            } else if !back && self.finished < 0. {
                self.finished = t;
            }
        }
        if floor < 0.036 && self.frozen() * 24. < q.distance(TARGETS[1]) + 0.12 {
            q = self.pos;
        } else {
            q.y = floor.max(0.048);
        }
        let d = vec2(self.pos.x - q.x, self.pos.z - q.z).length();
        self.pos = q;
        self.speed += (d / STEP - self.speed) * 0.2;
        self.stride += d * 3.3;
        let count = (self.stride / PI) as u32;
        if count != self.foot {
            self.foot = count;
            self.marks[count as usize % 28] =
                vec3(q.x + if count % 2 == 0 { -0.115 } else { 0.115 }, t, q.z);
        }
        if c.cast > 0 && t - self.cast.start > 1.05 && self.level < 4 {
            let i = self.stage();
            let hit = c.cast == SPELLS[i] && self.available();
            let target = if hit {
                TARGETS[i]
            } else {
                self.pos + forward * 4. + Vec3::Y * 0.35
            };
            self.cast = Cast {
                start: t,
                kind: c.cast,
                target,
                from: self.pos
                    + Vec3::Y * 1.93
                    + forward * 0.32
                    + vec3(forward.z, 0., -forward.x) * 0.45,
            };
            if hit {
                self.events[i] = t + 0.58;
                self.level += 1;
            }
        }
    }
    pub fn camera(&self, auto: bool) -> (Vec3, Vec3) {
        let t = self.seconds();
        let p = self.pos;
        let side = (t * 0.6).sin();
        let f = vec3(self.yaw.sin(), 0., self.yaw.cos());
        let mut arm: f32 = 4.85;
        if !auto {
            let mut wall = Vec::new();
            if self.age(0) < 1.65 {
                wall.push(9.);
            }
            if self.age(2) < 2.76 {
                wall.push(39.6);
            }
            if self.age(3) > 0. && self.age(3) < 2.2 {
                wall.push(49.);
            }
            for z in wall {
                if (z - p.z) * f.z < 0. {
                    arm = arm.min(((p.z - z) / f.z - 0.58).max(1.22));
                }
            }
            if f.x.abs() > 0.001 {
                arm = arm.min((3.8 + p.x * f.x.signum()) / f.x.abs());
            }
        }
        let follow = (p + Vec3::Y * 2.34 - f * arm, p + Vec3::Y * 1.48 + f * 3.3);
        if !auto {
            return follow;
        }
        let shot = |a: f32, b: f32, h: f32, d: f32| (p + vec3(a, h, b), p + vec3(0., 1.5, d));
        if t < 3.1 {
            let s = t / 3.1;
            return (
                vec3(1.6 - s * 1.4, 6.85 - 4. * s, -9. + s * 2.),
                vec3(0., 2.7, 15. - s * 9.),
            );
        }
        if (5.32..8.5).contains(&t) {
            return shot(-3.24 + 1.28 * ease(t, 5.3, 8.6), -2.2, 1.85, 2.85);
        }
        if (11.8..16.2).contains(&t) {
            return shot(
                2.1 - (t - 12.) * 0.46,
                -2.65,
                1.86 + ease(t, 12.55, 16.35) * 0.93,
                5.2,
            );
        }
        if (17.65..20.28).contains(&t) {
            return shot(-5.9, -1.8 + (t - 18.) * 0.88, 1.55, 1.4);
        }
        if (22.35..26.64).contains(&t) {
            let s = ease(t, 22.3, 26.9);
            return shot(2.76 - 3.55 * s, -3.22 + 0.41 * s, 1.92 - 0.79 * s, 2.5);
        }
        if (30.3..34.5).contains(&t) {
            return shot(-1.82 + ease(t, 30.3, 34.5) * 1.42, -3.7, 1.52, 3.9);
        }
        if t >= 34.5 {
            let s = ease(t, 39.8, 46.6);
            let drift = ease(t, 34.5, 37.);
            return (
                p + vec3(
                    -0.4 + 0.56 * drift + s * 9.,
                    1.56 + drift * 0.65 + s * 7.,
                    -3.7 - drift - s * 6.,
                ),
                p + vec3(0., 1.5 + 1.65 * s, 3.9 + s * 3.),
            );
        }
        (
            follow.0 + vec3(0.68 + side * 0.48, 0.2 * side, 0.),
            follow.1 + vec3(0., 0.06 * side, 0.),
        )
    }
    pub fn uniform(&self, auto: bool, aspect: f32) -> Vec<f32> {
        let (eye, aim) = self.camera(auto);
        let f = (aim - eye).normalize();
        let right = Vec3::Y.cross(f).normalize();
        let scale = (0.51_f32).tan();
        let camera =
            Mat4::perspective_lh(1.02, aspect, 0.07, 175.) * Mat4::look_at_lh(eye, aim, Vec3::Y);
        let sun = vec3(-0.55, 0.74, 0.47).normalize();
        let focus = vec3(0., 0., ((self.pos.z + 8.) / 14.).round() * 14.);
        let shadow = Mat4::orthographic_lh(-27., 27., -27., 27., 0.5, 130.)
            * Mat4::look_at_lh(focus + sun * 55., focus, Vec3::Y);
        let mut v = camera.to_cols_array().to_vec();
        v.extend(shadow.to_cols_array());
        for (p, s) in [
            (eye, self.seconds()),
            (f, scale),
            (right, aspect),
            (sun, self.frozen()),
            (self.pos, self.speed),
            (self.cast.from, self.cast.kind as f32),
            (self.cast.target, self.seconds() - self.cast.start),
        ] {
            v.extend([p.x, p.y, p.z, s]);
        }
        v.extend((0..4).map(|i| self.age(i)));
        for p in self.marks {
            v.extend([p.x, p.y, p.z, 0.]);
        }
        let portal = gate();
        v.extend(portal.view_projection(camera).to_cols_array());
        v.extend(portal.map().to_cols_array());
        v.extend(portal.clip_plane().to_array());
        v.extend(
            portal
                .entry
                .w_axis
                .truncate()
                .extend(portal.radius)
                .to_array(),
        );
        v
    }
    pub fn project(
        data: &[f32],
        points: &[gw_spatial::splat::Gaussian],
        size: [u32; 2],
        out: &mut gw_spatial::splat::Projected,
    ) {
        let remote = Mat4::from_cols_slice(&data[176..192]);
        out.update(points, remote, size, Some(gate().clip_plane()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route() {
        let mut g = Game::default();
        for _ in 0..2340 {
            g.step(g.guide());
        }
        println!("{:?} events {:?} end {}", g.pos, g.events, g.finished);
        assert!(g.finished > 0.);
    }
    #[test]
    fn walk_and_cast_without_the_guide() {
        let mut g = Game::default();
        let mut visited = 0;
        for _ in 0..1800 {
            let cast = if g.available() { SPELLS[g.stage()] } else { 0 };
            g.step(Controls {
                z: 1.,
                cast,
                ..Default::default()
            });
            if g.pos.z > 18. && g.pos.z < 35. {
                assert!(g.frozen() > 0.);
                visited += 1;
            }
        }
        assert!(visited > 120 && g.finished > 0. && g.level == 4);
        assert_eq!(g.uniform(false, 16. / 9.).len(), 216);
    }

    #[test]
    fn open_water_holds_until_the_ice_reaches_the_traveler() {
        let mut g = Game::default();
        for _ in 0..540 {
            g.step(Controls {
                z: 1.,
                cast: 1,
                ..Default::default()
            });
        }
        assert_eq!(g.level, 1);
        assert!(g.pos.z > 15. && g.pos.z < 19.);
        for _ in 0..70 {
            g.step(Controls {
                z: 1.,
                ..Default::default()
            });
        }
        let edge = g.pos.z;
        g.step(Controls {
            cast: 2,
            ..Default::default()
        });
        for _ in 0..30 {
            g.step(Controls {
                z: 1.,
                ..Default::default()
            });
        }
        assert_eq!(g.pos.z, edge);
        for _ in 0..150 {
            g.step(Controls {
                z: 1.,
                ..Default::default()
            });
        }
        assert!(g.pos.z > edge + 3.);
    }

    #[test]
    fn round_trip() {
        let mut g = Game::default();
        for _ in 0..2250 {
            g.step(g.guide());
        }
        let arrival = g.finished;
        assert!(arrival > 0. && g.pos.z > 49.);
        for _ in 0..150 {
            g.step(Controls {
                z: -1.,
                ..Default::default()
            });
        }
        assert!(g.pos.z < 49.);
        for _ in 0..150 {
            g.step(Controls {
                z: 1.,
                ..Default::default()
            });
        }
        assert!(g.pos.z > 49. && g.finished == arrival);
    }
    #[test]
    fn obstacles() {
        let mut g = Game::default();
        for _ in 0..720 {
            g.step(Controls {
                x: 0.,
                z: 1.,
                turn: 0.,
                cast: 2,
            });
        }
        assert!(g.pos.z < 8. && g.level == 0);
    }
}

#[cfg(target_arch = "wasm32")]
mod browser;
