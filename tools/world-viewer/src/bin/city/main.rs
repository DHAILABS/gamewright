#[path = "../common/mod.rs"]
mod common;
#[path = "../common/architecture.rs"]
mod kit;
use anyhow::Result;
use common::{Demo, Input, Quality};
use glam::{Affine3A, Quat, Vec2, Vec3, Vec3Swizzles, vec2, vec3};
use gw_scene::{
    Rect,
    agents::Schedule,
    navigation::{Follower, Navigator},
};
use kit::{BRASS, Mesh, Walk};
use winit::keyboard::KeyCode::*;
use world_viewer::{
    atmosphere::Sky,
    landscape::{Batch, Camera, Landscape, Sight},
    lights::Light,
    renderer::Renderer,
};
const WOOD: [f32; 3] = [0.18, 0.067, 0.039];
const SLATE: [f32; 3] = [0.041, 0.087, 0.12];
const SILK: [[f32; 3]; 4] = [
    [0.76, 0.08, 0.035],
    [0.033, 0.38, 0.38],
    [0.84, 0.4, 0.055],
    [0.24, 0.1, 0.32],
];
fn market(s: &mut Landscape, walls: &mut Vec<Rect>) -> Mesh {
    let mut m = Mesh::default();
    let mut solid = |m: &mut Mesh, p: Vec3, size: Vec3, c| {
        m.block(p, size, c);
        walls.push(Rect {
            center: p.xz(),
            axis: Vec2::X,
            half: size.xz() * 0.5,
        });
    };
    for side in [-1., 1.] {
        for i in 0..9 {
            let z = (i as f32 - 4.) * 6.;
            let pos = |x, y, d| vec3(side * x, y, z + d);
            let paint = [[0.74, 0.46, 0.25], [0.56, 0.26, 0.135], [0.72, 0.6, 0.44]][i % 3];
            let h = 6.7 + (i % 3) as f32 * 0.81;
            solid(&mut m, pos(10.9, 1.6, 0.), vec3(0.22, 3.2, 6.), paint);
            for d in [-1., 1.] {
                solid(&mut m, pos(8.45, 1.6, d * 2.88), vec3(5., 3.2, 0.19), WOOD);
                solid(&mut m, pos(6., 1.6, d * 1.94), vec3(0.21, 3.2, 2.), paint);
                solid(
                    &mut m,
                    pos(8.55, 0.54, d * 2.26),
                    vec3(3.65, 1.08, 0.76),
                    WOOD,
                );
                for j in 0..10 {
                    m.turn(
                        pos(7. + j as f32 * 0.31, 1.09, d * 2.26),
                        8,
                        &[
                            (0.12, 0.),
                            (0.15, 0.26),
                            (0.07, 0.34),
                            (0.07, 0.42),
                            (0., 0.42),
                        ],
                        SILK[(i + j) % 4],
                    );
                }
                for x in [5.8, 10.6] {
                    for b in [1., 2.86] {
                        m.block(pos(x, h * 0.5, d * b), vec3(0.26, h, 0.2), WOOD)
                    }
                }
                for y in [1.65, 4.8] {
                    m.block(pos(5.84, y, d * 1.88), vec3(0.16, 1.56, 1.16), WOOD);
                    m.block(
                        pos(5.74, y, d * 1.88),
                        vec3(0.05, 1.34, 1.),
                        [1., 0.58, 0.16],
                    );
                    m.block(pos(5.69, y, d * 1.88), vec3(0.08, 1.52, 0.085), WOOD);
                    m.block(pos(5.69, y, d * 1.88), vec3(0.08, 0.085, 1.2), WOOD);
                    m.block(pos(5.6, y - 0.81, d * 1.88), vec3(0.48, 0.18, 1.44), WOOD);
                }
                m.oriented(
                    pos(8.4, h + 0.81, d * 1.6),
                    vec3(6.2, 0.35, 3.94),
                    Quat::from_rotation_x(0.55 * d),
                    if i % 2 == 0 {
                        SLATE
                    } else {
                        [0.38, 0.085, 0.043]
                    },
                );
            }
            m.block(
                pos(8.4, (h + 3.2) * 0.5, 0.),
                vec3(5., h - 3.2, 5.96),
                paint,
            );
            for y in [2.98, 3.42, 6.13, h] {
                m.block(pos(5.85, y, 0.), vec3(0.42, 0.19, 6.), WOOD)
            }
            for j in 0..13 {
                let f = j as f32 / 13.;
                m.block(
                    pos(8.4, h + f * 1.8, 0.),
                    vec3(5., 0.16, 5.9 * (1. - f)),
                    paint,
                )
            }
            m.block(pos(8.4, h + 1.84, 0.), vec3(6.38, 0.24, 0.32), WOOD);
            m.block(pos(9.4, h + 1.6, 1.6), vec3(0.78, 3.2, 0.81), WOOD);
            for j in 0..9 {
                let c = if j % 2 == 0 {
                    SILK[i % 4]
                } else {
                    [0.93, 0.76, 0.55]
                };
                m.oriented(
                    pos(4.82, 2.93, (j as f32 - 4.) * 0.55),
                    vec3(2.2, 0.09, 0.55),
                    Quat::from_rotation_z(0.26 * side),
                    c,
                );
                m.block(
                    pos(3.76, 2.5, (j as f32 - 4.) * 0.55),
                    vec3(0.09, 0.36, 0.55),
                    c,
                );
            }
            for x in [4.9, 9.5] {
                let p = pos(x, 2.12, 0.);
                m.turn(
                    p,
                    8,
                    &[(0., -0.3), (0.23, -0.16), (0.23, 0.16), (0., 0.31)],
                    [1., 0.45, 0.07],
                );
                m.block(p + Vec3::Y * 0.51, vec3(0.04, 0.5, 0.04), WOOD);
                s.lights.push(Light::point(p, 6., vec3(7.1, 2.25, 0.61)));
            }
        }
    }
    for row in -4..5 {
        for k in -10..=10 {
            let x = k as f32 * 0.54;
            let y = 5.2 + 0.043 * x * x;
            let z = row as f32 * 6. + 2.83;
            m.oriented(
                vec3(x, y, z),
                vec3(0.62, 0.035, 0.035),
                Quat::from_rotation_z(0.086 * x),
                WOOD,
            );
            m.block(
                vec3(x, y - 0.27, z),
                vec3(0.36, 0.48, 0.032),
                SILK[(k + 10) as usize % 4],
            );
        }
    }
    for d in [-1., 1.] {
        let p = vec3(0., 0., d * 32.);
        m.turn(
            p,
            8,
            &[(4.8, 0.), (4.2, 11.), (5., 11.3), (3.5, 11.8), (3.5, 15.)],
            [0.58, 0.39, 0.24],
        );
        m.turn(p, 8, &[(4.55, 15.), (0., 22.)], SLATE);
        let face = |x, y| p + vec3(x, y, -4.69 * d);
        for j in -5..=5 {
            let x = j as f32 * 0.34;
            let h = 2.6 + (3. - x * x).sqrt();
            m.block(face(x, h * 0.5), vec3(0.31, h, 0.66), WOOD);
            m.block(face(x, h + 0.19), vec3(0.32, 0.36, 0.88), SLATE);
        }
        for y in [1., 2.2] {
            m.block(
                face(0., y) - Vec3::Z * d * 0.42,
                vec3(3.94, 0.16, 0.09),
                BRASS,
            )
        }
        for i in 0..60 {
            let q = Quat::from_rotation_z(i as f32 * std::f32::consts::TAU / 60.);
            m.oriented(
                face(0., 7.56) + q * Vec3::Y * 1.96,
                vec3(0.24, if i % 5 == 0 { 0.68 } else { 0.21 }, 1.8),
                q,
                BRASS,
            );
        }
        for a in [-0.6, 1.23] {
            let q = Quat::from_rotation_z(a);
            m.oriented(
                face(0., 7.56) + q * Vec3::Y * 0.79,
                vec3(0.19, 1.67, 1.86),
                q,
                SLATE,
            );
        }
        for y in [0.5, 5., 10.35, 14.6] {
            m.turn(p, 8, &[(4.95, y), (4.9, y + 0.31), (3.5, y + 0.36)], WOOD);
        }
        s.lights.push(Light::point(
            face(0., 5.) - Vec3::Z * d * 2.,
            10.,
            vec3(18., 7., 1.6),
        ));
        m.turn(p, 8, &[(0.2, 21.), (0., 24.)], BRASS);
    }
    for j in -54..54 {
        for k in -7..7 {
            let shade = 0.16 + 0.025 * ((j * 391 + k * 17i32).rem_euclid(6)) as f32;
            m.block(
                vec3(
                    k as f32 * 0.8 + if j % 2 == 0 { 0.2 } else { 0.6 },
                    -0.031,
                    j as f32 * 0.5,
                ),
                vec3(0.784, 0.062, 0.479),
                [shade, shade * 0.87, shade * 0.8],
            );
        }
    }
    m
}
fn citizen(c: [f32; 3]) -> Mesh {
    let mut m = Mesh::default();
    let skin = [0.72, 0.4, 0.23];
    m.turn(
        Vec3::ZERO,
        9,
        &[(0.31, 0.54), (0.21, 0.93), (0.27, 1.27), (0.1, 1.4)],
        c,
    );
    m.turn(Vec3::ZERO, 9, &[(0.25, 0.86), (0.24, 0.94)], WOOD);
    m.turn(
        Vec3::ZERO,
        9,
        &[(0.11, 1.34), (0.19, 1.44), (0.2, 1.66), (0., 1.77)],
        skin,
    );
    m.turn(
        Vec3::ZERO,
        9,
        &[
            (0.31, 1.63),
            (0.32, 1.67),
            (0.21, 1.68),
            (0.16, 1.81),
            (0., 1.85),
        ],
        c,
    );
    for d in [-1., 1.] {
        m.block(vec3(d * 0.079, 1.55, 0.17), vec3(0.035, 0.042, 0.032), WOOD);
        m.oriented(
            vec3(d * 0.28, 1.09, 0.),
            vec3(0.132, 0.45, 0.17),
            Quat::from_rotation_z(d * 0.15),
            c,
        );
        m.block(vec3(d * 0.31, 0.84, 0.), vec3(0.12, 0.16, 0.14), skin);
    }
    m.block(vec3(0., 1.28, 0.231), vec3(0.12, 0.08, 0.05), BRASS);
    m
}
struct Resident {
    path: Follower,
    angle: f32,
    phase: f32,
    home: Vec2,
    returning: bool,
}
struct City {
    land: Landscape,
    models: Vec<Batch>,
    walk: Walk,
    walls: Vec<Rect>,
    crowd: Vec<Resident>,
    schedule: Schedule<bool>,
    time: f32,
    talk: Option<usize>,
    held: bool,
}
fn planner(walls: &[Rect]) -> Navigator<'_> {
    Navigator {
        obstacles: walls,
        radius: 0.28,
        spacing: 0.5,
        range: 75.,
        max_expansions: 9000,
    }
}
fn plan(walls: &[Rect], p: Vec2, dest: Vec2) -> Result<Follower> {
    // Test a short route through the shop threshold before a full grid search.
    let nav = planner(walls);
    let door = if dest.x.abs() > 5. {
        vec2(dest.x.signum() * 4.7, dest.y)
    } else {
        vec2(p.x.signum() * 4.7, p.y)
    };
    let route = if nav.clear(p, dest, &|_| true) {
        Ok(vec![p, dest])
    } else if nav.clear(p, door, &|_| true) && nav.clear(door, dest, &|_| true) {
        Ok(vec![p, door, dest])
    } else {
        nav.route(p, dest, |_| true)
    };
    route
        .and_then(Follower::new)
        .map_err(|e| anyhow::anyhow!("route {p:?} to {dest:?} failed {e:?}"))
}
impl Demo for City {
    const NAME: &'static str = "Gamewright  /  The Living City";
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        let mut land = kit::stage(r, q)?;
        let mut walls = vec![];
        let mut models = vec![market(&mut land, &mut walls).batch(r)];
        models.extend(SILK.map(|c| citizen(c).batch(r)));
        let mut boot = Mesh::default();
        boot.block(vec3(0., -0.3, 0.), vec3(0.145, 0.6, 0.15), SLATE);
        boot.block(vec3(0., -0.59, 0.04), vec3(0.165, 0.14, 0.24), WOOD);
        models.push(boot.batch(r));
        let mut crowd = vec![];
        for i in 0..36 {
            let side = if i % 2 == 0 { 1. } else { -1. };
            let p = vec2(
                side * (0.76 + ((i / 2) % 3) as f32 * 1.23),
                -21. + (i / 6) as f32 * 7.7 + ((i * 47) % 37) as f32 * 0.149,
            );
            let home = vec2(
                side * (7.25 + 1.48 * ((i / 18) % 2) as f32),
                ((i / 2) % 9) as f32 * 6. - 24.,
            );
            crowd.push(Resident {
                path: plan(&walls, p, vec2(p.x, side * 26.))?,
                angle: 0.,
                phase: i as f32,
                home,
                returning: false,
            });
        }
        Ok(Self {
            land,
            models,
            walk: Walk {
                eye: vec3(0., 1.58, 12.),
                yaw: 0.,
                pitch: 0.,
            },
            walls,
            crowd,
            schedule: Schedule::new(vec![(420, false), (1110, true)]).unwrap(),
            time: 16.,
            talk: None,
            held: false,
        })
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        let t = input.time;
        let u = t % 4.;
        let sight = if input.scripted {
            self.time = 15.5 + t * 0.43;
            let (eye, at) = if t < 4. {
                (
                    vec3(-2.8 + u, 4.15 - u * 0.57, 18. - u * 3.),
                    vec3(0., 2., -11.),
                )
            } else if t < 8. {
                (vec3(9.9 - u * 1.62, 1.58, 0.3), vec3(-4., 1.7, -0.75 * u))
            } else {
                (
                    vec3(0.2 * u, 1.38 + 0.49 * u, 1. - 2.5 * u),
                    vec3(0., 2.5, -20.),
                )
            };
            Sight {
                eye,
                forward: (at - eye).normalize(),
            }
        } else {
            self.time =
                (self.time + input.dt * (0.015 + input.axis(KeyX, KeyZ) * 2.)).rem_euclid(24.);
            let nav = planner(&self.walls);
            let old = self.walk.eye.xz();
            self.walk.walk(input, |p| {
                p.z.abs() < 26.5 && p.x.abs() < 10.7 && nav.clear(old, p.xz(), &|_| true)
            })
        };
        let s = &mut self.land;
        Sky::at(44., 15., self.time, 14.).apply(s);

        let nearest = self
            .crowd
            .iter()
            .enumerate()
            .map(|(i, a)| (i, a.path.position().distance(sight.eye.xz())))
            .filter(|(_, d)| *d < 2.6)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        let press = input.down(KeyE);
        if press && !self.held {
            self.talk = if self.talk.is_some() { None } else { nearest };
        }
        self.held = press;
        let mut poses: [Vec<Affine3A>; 5] = Default::default();
        for (i, a) in self.crowd.iter_mut().enumerate() {
            let returning = *self
                .schedule
                .at(((self.time * 60. + 1440. - (i % 12) as f32 * 1.5) as u64) % 1440);
            let p = a.path.position();
            let chatting = self.talk == Some(i);
            if chatting && p.distance(sight.eye.xz()) > 3.2 {
                self.talk = None;
            }
            if !chatting
                && (a.returning != returning || (!returning && p.distance(a.path.goal()) < 0.01))
            {
                let lane = a.home.x.signum() * (0.76 + ((i / 2) % 3) as f32 * 1.23);
                let dest = if returning {
                    a.home
                } else {
                    vec2(lane, if p.y > 0. { -26. } else { 26. })
                };
                a.path = plan(&self.walls, p, dest)?;
                a.returning = returning;
            }
            if !chatting {
                a.path
                    .advance(input.dt * (1.1 + (i % 4) as f32 * 0.13), |_, _| true);
            }
            let next = a.path.position();
            let d = if chatting {
                sight.eye.xz() - p
            } else {
                next - p
            };
            if d.length_squared() > 1e-8 {
                a.angle = d.x.atan2(d.y);
            }
            a.phase += next.distance(p) * 6.4;
            let stride = if next == p { 0. } else { a.phase.sin() * 0.49 };
            let root = Affine3A::from_rotation_translation(
                Quat::from_rotation_y(a.angle),
                vec3(next.x, 0.05 * stride.abs(), next.y),
            );
            poses[i % 4].push(root);
            for sign in [-1., 1.] {
                poses[4].push(
                    root * Affine3A::from_rotation_translation(
                        Quat::from_rotation_x(sign * stride),
                        vec3(sign * 0.113, 0.67, 0.),
                    ),
                );
            }
        }
        for (batch, people) in self.models[1..].iter_mut().zip(poses) {
            batch.place_affine(r, &people);
        }
        s.advance(input.dt);
        s.draw(
            r,
            target,
            sight.eye,
            Camera::Walk {
                sight,
                models: &self.models,
            },
            |o| {
                if input.scripted {
                    return;
                }
                let line = if let Some(i) = self.talk {
                    [
                        "Mira    The blue awning sells salt.    E   Leave",
                        "Tomas    We close at half past six.    E   Leave",
                        "Yara    I light the market lamps.    E   Leave",
                        "Finn    The tower marks the south gate.    E   Leave",
                    ][i % 4]
                } else if nearest.is_some() {
                    "E   Talk to a neighbour"
                } else {
                    "Z / X   Change hour     Approach a neighbour to talk"
                };
                o.rect(vec2(8., 8.), vec2(594., 42.), [0.02, 0.01, 0.01], 0.82);
                o.text(vec2(18., 19.), line, [1., 0.88, 0.63]);
            },
        );
        Ok(())
    }
}
fn main() -> Result<()> {
    common::run::<City>()
}
