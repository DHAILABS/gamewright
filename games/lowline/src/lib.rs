//! The film, live game and browser tour advance the same 60 Hz simulation.
use glam::{Mat4, Quat, Vec3, vec3};
mod stride;
use stride::{PACE, Stride, angle_delta};
pub const DURATION: f32 = 40.;
const STOPS: [f32; 3] = [7., 17., 28.];
use gw_spatial::cinema::{BONES, Frame, History};
fn ease(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
#[derive(Default)]
pub struct Game {
    pub tick: u32,
    pub stage: usize,
    pub position: Vec3,
    pub yaw: f32,
    speed: f32,
    stride: Stride,
    velocity: Vec3,
    pub last_step: i32,
    prints: [[f32; 4]; 16],
    pub switches: [f32; 3],
    history: History,
    orbit: Option<Vec3>,
    pub snow: f32,
}
pub fn cab(t: f32) -> Vec3 {
    let z = 16.8 - (t - 17.) * 4.65;
    let fade = ease((t - 11.2) / 0.6) * ease((23.8 - t) / 0.5);
    vec3(
        0.38 + 0.73 * ((t - 14.) * 0.9).sin(),
        3.36 + 0.55 * ((t - 17.) * 1.15).sin() - 24. * (1. - fade),
        z,
    )
}
impl Game {
    pub fn seconds(&self) -> f32 {
        self.tick as f32 / 60.
    }
    pub fn distance(&self) -> f32 {
        if self.stage == 3 {
            0.
        } else {
            STOPS[self.stage] - self.position.z
        }
    }
    pub fn step(&mut self, x: f32, z: f32, turn: f32, activate: bool, auto: bool) {
        self.tick += 1;
        let t = self.seconds();
        let (dir, use_it) = if auto {
            let target = match self.stage {
                0 if t > 1. => 7.,
                1 if t > 9. => 17.,
                2 if t > 20. => 28.,
                3 if t > 31. => 34.,
                _ => self.position.z,
            };
            let ahead = self.position.z.min(target);
            let lateral = 0.52 * (ahead * 0.51).cos() - 0.52;
            let forward = ((target - self.position.z) * 2.6).clamp(0., 1.);
            (
                vec3(
                    (lateral - self.position.x) * 1.5 - forward * 0.265 * (ahead * 0.51).sin(),
                    0.,
                    forward,
                ),
                self.stage < 3 && self.distance().abs() < 0.09 && t > [7., 18., 29.][self.stage],
            )
        } else {
            self.yaw += turn / 60.;
            (Quat::from_rotation_y(self.yaw) * vec3(x, 0., z), activate)
        };
        let old = self.position;
        let v = dir.clamp_length_max(1.);
        // Camera yaw is independent of the courier. Turn into lateral movement,
        // braking before reversals so the legs have time to switch support.
        let mut drive = v.length();
        if drive > 0.02 {
            let delta = angle_delta(v.x.atan2(v.z), self.stride.facing);
            self.stride.facing += (delta * 0.29).clamp(-0.135, 0.135);
            drive *= delta.cos().max(0.);
        } else {
            drive = 0.;
        }
        let target = Quat::from_rotation_y(self.stride.facing) * Vec3::Z * (drive * PACE);
        self.velocity += (target - self.velocity).clamp_length_max(0.107);
        self.position += self.velocity / 60.;
        self.position.x = self.position.x.clamp(-2.45, 2.45);
        self.position.z = self.position.z.clamp(
            -1.,
            if self.stage < 3 {
                STOPS[self.stage] + 0.65
            } else {
                35.
            },
        );
        let actual = (self.position - old) * 60.;
        self.speed += (actual.length() / PACE - self.speed) * 0.19;
        if let Some((p, heading)) = self.stride.tick(self.position, actual) {
            self.last_step += 1;
            self.prints[self.last_step as usize % 16] = [p.x, p.z, heading, t];
        }
        if use_it && self.stage < 3 && self.distance().abs() < 1.45 {
            self.switches[self.stage] = t;
            self.stage += 1;
        }
    }
    /// Relative azimuth, elevation and boom length. Negative distance restores follow mode.
    pub fn inspect(&mut self, angle: f32, elevation: f32, radius: f32) {
        self.orbit = (radius > 0.)
            .then(|| vec3(angle, elevation.clamp(-0.48, 0.77), radius.clamp(0.54, 4.4)));
    }
    fn camera(&self, tour: bool) -> (u32, Vec3, Vec3, f32) {
        let t = self.seconds();
        let p = self.position;
        if let (false, Some(o)) = (tour, self.orbit) {
            let target = p + Vec3::Y * (1.61 - 0.52 * ease((o.z - 0.61) / 2.65));
            let offset = Quat::from_rotation_y(self.stride.facing + o.x)
                * Quat::from_rotation_x(o.y)
                * (-Vec3::Z * o.z);
            let mut eye = target + offset;
            eye.x = eye.x.clamp(-2.85, 2.85);
            eye.y = eye.y.max(0.18);
            return (9, eye, target, 46.);
        }
        if !tour {
            let forward = Quat::from_rotation_y(self.yaw) * Vec3::Z;
            let mut eye = p - forward * 3.22 + Vec3::Y * 1.48;
            eye.x = eye.x.clamp(-2.85, 2.85);
            return (0, eye, p + forward * 1.8 + Vec3::Y * 1.14, 59.);
        }
        let a = vec3;
        if t < 6. {
            let f = ease(t / 6.);
            (
                1,
                p + a(-0.37 + 1.25 * f, 0.38 + f * 0.85, -4.9 + f * 1.6),
                p + a(0.1, 1.83 - 0.58 * f, 2.7),
                57.,
            )
        } else if t < 10. {
            let f = ease((t - 6.) / 4.);
            (
                2,
                a(-1.86 + 0.92 * f, 1.18 + 0.7 * f, 6.03 - 0.21 * f),
                a(-3.37 + 0.44 * f, 1.31, 7.04),
                48.,
            )
        } else if t < 14. {
            let f = ease((t - 10.) / 4.);
            (
                3,
                p + a(-0.59 + f * 0.31, 1.662 - f * 0.036, 0.78 + f * 0.46),
                p + a(0.054, 1.61 - 0.11 * f, 0.06),
                34.,
            )
        } else if t < 17.31 {
            let f = ease((t - 14.) / 3.31);
            let target = cab(t);
            let eye = a(-2.12 - 0.12 * f, 2.61 + 1.13 * f, target.z - 6.8 + 5.9 * f);
            (4, eye, target + a(0., -0.19, 0.12), 55. + 10. * f)
        } else if t < 19.9 {
            let f = ease((t - 17.31) / 2.59);
            (
                8,
                p + a(2.22, 0.55 + f * 0.37, 314.0 / 100.0),
                p + a(-0.4, 2.17 - f * 0.69, -0.79),
                61.,
            )
        } else if t < 24.5 {
            let f = ease((t - 19.9) / 4.6);
            (
                5,
                p + a(1.46 - f * 0.87, 0.23 + f * 0.32, 3.46),
                p + a(0.02, 1.12, -0.6),
                56.,
            )
        } else if t < 30.9 {
            let f = ease((t - 24.5) / 6.4);
            (
                6,
                p + a(1.73 - 2.68 * f, 1.62, -3.35 + 0.74 * f),
                p + a(-1.2, 1.37, 1.55),
                54.,
            )
        } else {
            let f = ease((t - 30.9) / 9.1);
            (
                7,
                p + a(0.82 - 1.92 * f, 0.92 + f * 2.7, -3.12 - 4.7 * f),
                p + a(0.05, 1.36 + 3.8 * f, 4.45),
                55. + 6. * f,
            )
        }
    }
    // The upload contains two clips of 32 samples. Interpolate each bone before
    // applying its inverse bind translation. Rest orientations are identity.
    pub fn pose(&self, m: &[f32]) -> [Mat4; BONES] {
        let time = self.seconds();
        let n = m[0] as usize;
        assert!(n == 56 && m.len() == 3 + n * (3 + 64 * 7));
        let root =
            Mat4::from_translation(self.position) * Mat4::from_rotation_y(self.stride.facing);
        let mut joints = [Mat4::IDENTITY; BONES];
        for i in 0..n {
            let read = |key: usize| {
                let k = 3 + n * 3 + (key * n + i) * 7;
                (Vec3::from_slice(&m[k..]), Quat::from_slice(&m[k + 3..]))
            };
            let sample = |t: f32, base: usize| {
                let phase = t.fract() * 32.;
                let k = phase as usize;
                let (a, b) = read(base + k);
                let (c, d) = read(base + (k + 1) % 32);
                (a.lerp(c, phase.fract()), b.lerp(d, phase.fract()))
            };
            let (p, r) = sample(time / m[2], 32);
            let (q, s) = sample(self.stride.phase, 0);
            let rest = Vec3::from_slice(&m[3 + 3 * i..]);
            let f = self.speed.clamp(0., 1.);
            joints[i + 1] = root
                * Mat4::from_rotation_translation(r.lerp(s, f), p.lerp(q, f))
                * Mat4::from_translation(-rest);
        }
        self.stride.solve(&mut joints, &m[3..3 + n * 3]);
        // A glance towards the closest live relay. Keep the hair, eyes and jaw
        // attached to the head and ease the glance away as the switch clears.
        let mut glance = 0.;
        for (i, &station) in STOPS.iter().enumerate() {
            let near = ease(1. - (station - self.position.z).abs() / 3.5);
            let weight = if i < self.stage {
                1. - ease((time - self.switches[i]) / 0.83)
            } else {
                1.
            };
            glance += near * weight * if i == 1 { 0.42 } else { -0.42 };
        }
        let look = glance + 0.055 * (time * 1.24).sin();
        let tilt = -0.056 * glance.abs() - 0.016 * (time * 1.83).sin();
        let pivot = joints[7].transform_point3(Vec3::from_slice(&m[21..]));
        let turn = Mat4::from_translation(pivot)
            * Mat4::from_rotation_y(self.stride.facing + look)
            * Mat4::from_rotation_x(tilt)
            * Mat4::from_rotation_y(-self.stride.facing)
            * Mat4::from_translation(-pivot);
        for i in [7, 54, 55, 56] {
            joints[i] = turn * joints[i];
        }
        joints[91] = Mat4::from_translation(vec3((time * 9. + 13.).rem_euclid(86.) - 43., 0., 0.));
        joints[92] = Mat4::from_translation(vec3(
            0.,
            ease((time - self.switches[2]) * 0.42) * 8. * (self.stage == 3) as u32 as f32,
            0.,
        ));
        joints[93] = Mat4::from_translation(cab(time))
            * Mat4::from_rotation_y(std::f32::consts::PI + 0.12 * (time * 1.34).sin())
            * Mat4::from_rotation_z(0.12 * (time * 1.19).sin());
        joints
    }
    pub fn uniform(&mut self, m: &[f32], tour: bool, w: u32, h: u32) -> Vec<f32> {
        let (cut, eye, aim, fov) = self.camera(tour);
        let t = self.seconds();
        let look = Mat4::look_at_lh(eye, aim, Vec3::Y);
        let proj = Mat4::perspective_lh(fov.to_radians(), w as f32 / h as f32, 0.04, 212.);
        let focus = vec3(0., 0., (self.position.z * 4.).round() * 0.25);
        let light = Mat4::orthographic_lh(-9., 9., -9., 9., 0.1, 48.)
            * Mat4::look_at_lh(focus + vec3(4., 17., 7.), focus, Vec3::Z);
        let mut active = [0.; 3];
        for (i, v) in active.iter_mut().enumerate().take(self.stage) {
            *v = ease((t - self.switches[i]) * 1.28);
        }

        let focus_depth = match cut {
            9 => (eye - aim).length(),
            3 => (eye - self.position - vec3(0., 1.61, 0.14)).length(),
            2 => (eye - vec3(-3.34, 1.24, 7.)).length(),
            4 => (eye - cab(t)).length().max(2.9),
            _ => (eye - self.position).length(),
        };
        let lens = match cut {
            9 => 0.009,
            3 => 0.017,
            2 => 0.007,
            4 => 0.0025,
            _ => 0.00155,
        };
        let mut frame = Frame {
            view: look,
            projection: proj,
            light_view_projection: light,
            joints: self.pose(m),
            time: t,
            focus: focus_depth,
            aperture: lens,
            rain: 1. - self.snow,
            snow: self.snow,
            actor: self.position,
            speed: self.speed,
            parameters: [
                active[0],
                active[1],
                active[2],
                if self.stage == 0 {
                    -10.
                } else {
                    t - self.switches[self.stage - 1]
                },
            ],
            tracks: self.prints.map(|row| {
                if row[3] == 0. {
                    [0., 0., 0., -100.]
                } else {
                    row
                }
            }),
            ..Frame::default()
        };
        let pink = [1., 0.027, 0.205];
        let cyan = [0.015, 0.65, 1.];
        let gold = [1., 0.28, 0.049];
        frame.lamps = [
            (-3., 3., -1., cyan, 2., 1.3),
            (3., 3., 2., pink, 3., 1.6),
            (-3., 3., 5., pink, 3., 1.8),
            (3., 2., 8., gold, 2., 1.3),
            (-3., 1.9, 8., cyan, 1.9 + active[0], 1.2),
            (3., 3.5, 11., cyan, 3., 1.6),
            (-3., 2.5, 14., gold, 2.4, 1.4),
            (3., 2., 17., pink, 2. + active[1], 1.8),
            (-3., 3.4, 19., cyan, 3., 1.6),
            (3., 2.4, 22., gold, 2., 1.4),
            (-3., 2.4, 24., pink, 2.3, 1.4),
            (3., 3., 27., cyan, 2.1, 1.65),
            (-3., 1.9, 28., gold, 1.5 + active[2], 1.4),
            (3., 3.3, 32., pink, 1.9, 2.),
            (-3., 2.5, 35., cyan, 2., 1.4),
            (0., 4., 39., gold, 0.4 + active[2] * 4., 4.),
        ]
        .map(|(x, y, z, c, s, r)| [x, y, z, r, c[0], c[1], c[2], s]);
        self.history.encode(&frame, cut, [w, h])
    }
}
#[cfg(target_arch = "wasm32")]
mod browser {
    use super::*;
    use std::cell::RefCell;
    thread_local! {static STATE:RefCell<(Game,Vec<f32>,Vec<f32>)>=RefCell::default();}
    #[unsafe(no_mangle)]
    pub extern "C" fn start(size: usize) -> *mut f32 {
        STATE.with_borrow_mut(|s| {
            s.0 = Game::default();
            s.1.resize(size, 0.);
            s.1.as_mut_ptr()
        })
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn inspect(yaw: f32, pitch: f32, radius: f32) {
        STATE.with_borrow_mut(|s| s.0.inspect(yaw, pitch, radius))
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn step(x: f32, z: f32, turn: f32, use_it: bool, auto: bool) {
        STATE.with_borrow_mut(|s| s.0.step(x, z, turn, use_it, auto))
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn draw(auto: bool, w: u32, h: u32, snow: f32) -> *const f32 {
        STATE.with_borrow_mut(|s| {
            s.0.snow = snow;
            s.2 = s.0.uniform(&s.1, auto, w, h);
            s.2.as_ptr()
        })
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn info(i: u32) -> f32 {
        STATE.with_borrow(|s| match i {
            0 => s.2.len() as f32,
            1 => s.0.stage as f32,
            2 => s.0.distance(),
            4 => s.0.last_step as f32,
            5 => s.0.position.z,
            _ => s.0.seconds(),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tour() {
        let mut g = Game::default();
        for _ in 0..2400 {
            g.step(0., 0., 0., false, true);
        }
        assert_eq!(g.stage, 3);
        assert!(g.position.z > 33.);
        assert!(
            g.switches
                .iter()
                .zip([7., 18., 29.])
                .all(|(a, b)| (a - b).abs() < 0.05)
        );
    }
    #[test]
    fn orbit_and_restore() {
        let mut g = Game::default();
        let before = g.camera(false);
        g.inspect(std::f32::consts::PI, 0., 0.72);
        let (_, eye, aim, _) = g.camera(false);
        assert!(eye.z > aim.z && eye.y > 1.5);
        g.inspect(0., 0., -1.);
        assert_eq!(before, g.camera(false));
    }
    #[test]
    fn interlocks() {
        let mut g = Game::default();
        g.step(0., 0., 0., true, false);
        assert_eq!(g.stage, 0);
        for _ in 0..700 {
            g.step(0., 1., 0., false, false);
        }
        assert_eq!(g.position.z, 7.65);
        g.step(0., 0., 0., true, false);
        assert_eq!(g.stage, 1);
    }
    #[test]
    fn steer_then_stop() {
        let mut g = Game::default();
        for _ in 0..80 {
            g.step(1., 0., 0., false, false);
        }
        assert!((g.stride.facing - std::f32::consts::FRAC_PI_2).abs() < 0.001);
        assert_eq!(g.yaw, 0.);
        for _ in 0..100 {
            g.step(0., 0., 0., false, false);
        }
        let before = (g.last_step, g.position);
        for _ in 0..120 {
            g.step(0., 0., 0., false, false);
        }
        assert_eq!(before, (g.last_step, g.position));
    }

    #[test]
    #[ignore = "requires games/lowline/cook.sh"]
    fn cooked_gait() {
        let raw = std::fs::read(
            std::path::Path::new(file!())
                .parent()
                .unwrap()
                .join("../../../captures/lowline/motion.bin")
                .canonicalize()
                .unwrap(),
        )
        .unwrap();
        let bank: Vec<_> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| f32::from_le_bytes(*p))
            .collect();
        let mut g = Game::default();
        let bind = |i: usize| Vec3::from_slice(&bank[3 + i * 3..]);
        let mut head = None::<Vec3>;
        for _ in 0..2400 {
            let pose = g.pose(&bank);
            assert!(pose.iter().all(|m| m.is_finite()));
            let point = |i: usize| pose[i + 1].transform_point3(bind(i));
            let new_head = point(6);
            if let Some(last) = head {
                assert!((new_head.y - last.y).abs() < 0.006);
            }
            head = Some(new_head);
            let mut ground = f32::INFINITY;
            for i in [26, 49] {
                for j in [i, i + 1] {
                    let delta = point(j).distance(point(j + 1)) - bind(j).distance(bind(j + 1));
                    assert!(delta.abs() < 0.0001);
                }
                let foot = bind(i + 2);
                for z in [-0.063, 0.263] {
                    let y = pose[i + 3].transform_point3(vec3(foot.x, 0.0005, z)).y;
                    assert!(y > -0.003, "boot penetration {y} at {}", g.seconds());
                    ground = ground.min(y);
                }
            }
            assert!(ground < 0.003);
            g.step(0., 0., 0., false, true);
        }
        assert!((47..58).contains(&g.last_step));
    }
}
