use crate::{art::*, game::*};
use anyhow::{Error, Result};
use glam::{Affine3A as A, Quat, Vec3, vec2, vec3};
use gw_assets::skin::{Clip, Skin};
use gw_scene::gait::matching::{Library, Plant, Sample, bend};
use std::f32::consts::{PI, TAU};
use world_viewer::{
    desktop::architecture::Mesh,
    landscape::{Animator, Batch},
    renderer::Renderer,
};
const FOX: &[u8] = include_bytes!("../../../crates/gw/templates/forest/fox.glb");

pub struct Actors {
    start: usize,
    library: Library,
    lock: [Plant; 2],
    animator: Animator,
    clips: [Clip; 2],

    pub motion: u16,
}
fn step_pose(id: u16, mode: u8, speed: f32, frame: u32) -> Sample {
    let t = TAU * frame as f32 / 32.;
    let mut out = Sample {
        clip: id,
        frame,
        mode,
        speed: vec2(0., speed),
        future: vec2(0., speed * 0.4),
        feet: [Vec3::ZERO; 2],
        contacts: [false; 2],
    };
    for (i, d) in [-1., 1.].into_iter().enumerate() {
        let s = d * t.sin();
        let f = d * t.cos();
        let v = if speed == 0. { 0. } else { 1. };
        out.feet[i] = match mode {
            1 => vec3(d * 0.16, 0.53 + s * 0.13, 0.68),
            2 => vec3(d * 0.19, 0.21 + 0.2 * s, 0.28 * s - 0.23),
            3 => vec3(d * 0.2, 0.13, -0.24),
            _ => vec3(
                d * 0.15,
                0.11 + v * (-f).max(0.) * 0.19,
                s * v * if speed > 4. { 0.42 } else { 0.29 },
            ),
        };
        out.contacts[i] = mode == 0 && (f > 0. || speed == 0.);
    }
    out
}
fn at(p: Vec3) -> A {
    A::from_translation(p)
}
fn scale(p: Vec3, s: Vec3) -> A {
    A::from_scale_rotation_translation(s, Quat::IDENTITY, p)
}
fn segment(a: Vec3, b: Vec3, w: f32) -> A {
    A::from_scale_rotation_translation(
        vec3(w, a.distance(b).max(0.001), w),
        Quat::from_rotation_arc(Vec3::Y, (b - a).try_normalize().unwrap_or(Vec3::Y)),
        (a + b) * 0.5,
    )
}
fn cube(c: [f32; 3]) -> Mesh {
    let mut m = Mesh::default();
    m.block(Vec3::ZERO, Vec3::ONE, c);
    m
}
fn quarter(p: Vec3, a: f32) -> A {
    A::from_rotation_translation(Quat::from_rotation_z(a), p)
}
const PERSON: usize = 0;
const LIMB: usize = 1;
const BOOT: usize = 2;
const SKIN: usize = 3;
const COAT: usize = 4;
const WARDEN: usize = 5;
const COAL: usize = 6;
const CRYSTAL: usize = 7;
const ARCH: usize = 8;
const BARK: usize = 9;
const STONE: usize = 10;
const RING: usize = 11;
const HUB: usize = 12;
const WHEEL: usize = 13;
const ANIMAL: usize = 14;
const N: usize = 15;

impl Actors {
    pub fn reset(&mut self) {
        self.lock = Default::default();
        self.motion = 0;
    }
    pub fn build(r: &Renderer, models: &mut Vec<Batch>) -> Result<Self> {
        let mut wheel = Mesh::default();
        ring(&mut wheel, Vec3::ZERO, 0.32, 0.1, WOOD);
        for i in 0..4 {
            let a = i as f32 * PI / 4.;
            let q = vec3(a.cos(), a.sin(), 0.) * 0.32;
            beam(&mut wheel, -q, q, 0.05, BRASS);
        }
        let mut halo = Mesh::default();
        ring(&mut halo, Vec3::ZERO, 1., 0.084, BRASS);
        let mut npc = traveler(TEAL);
        for d in [-1., 1.] {
            npc.block(vec3(d * 0.14, 0.36, 0.), vec3(0.16, 0.77, 0.18), DARK);
            npc.block(vec3(0.31 * d, 1.07, 0.), vec3(0.16, 0.59, 0.19), TEAL)
        }
        let start = models.len();
        for m in [
            traveler(RED),
            cube(DARK),
            cube(WOOD),
            cube([0.76, 0.39, 0.21]),
            cube(RED),
            npc,
            cube(SUN),
            cube(CYAN),
            gate(),
            cube(WOOD),
            cube(ROCK),
            halo,
            cube([0.53, 0.23, 0.053]),
            wheel,
        ] {
            models.push(Batch::new(r, &m.0));
        }
        let mut skin = Skin::default();
        skin.append(FOX, |_, c| c).map_err(Error::msg)?;
        let (animator, body) = Animator::smooth(r, &skin);
        models.push(body.paint_skin(r, &skin)?);
        let clips = [
            Clip::load(FOX, "idle", &skin).map_err(Error::msg)?,
            Clip::load(FOX, "trot", &skin).map_err(Error::msg)?,
        ];
        let library = Library::new(
            [(0, 0.), (0, 3.), (0, 4.74), (1, 1.62), (2, 1.5), (3, 0.)]
                .into_iter()
                .enumerate()
                .flat_map(|(i, (mode, speed))| {
                    (0..32).map(move |k| step_pose(i as u16, mode, speed, k))
                })
                .collect(),
        )
        .map_err(Error::msg)?;
        Ok(Self {
            library,
            animator,
            clips,
            lock: Default::default(),
            start,
            motion: 0,
        })
    }
    pub fn place(
        &mut self,
        r: &Renderer,
        run: &Run,
        models: &mut [Batch],
        speed: f32,
        peers: &[(f32, f32)],
    ) -> Vec3 {
        let j = &run.j;
        let m = j.m();
        let t = j.tick as f32 / 60.;
        let mut parts: [Vec<A>; N] = Default::default();
        let mut p = point(m, j.x());
        let mode = if j.swimming() {
            1
        } else if j.climbing() {
            2
        } else if j.riding() {
            3
        } else {
            0
        };
        let frame = ((j.stride * 32 / 2120) % 32) as u32;
        let mut q = step_pose(self.motion, mode, speed, frame);
        if speed == 0. || mode != 0 {
            q.contacts = [mode == 0; 2]
        }
        let pose = self.library.nearest(&q).unwrap();
        self.motion = pose.clip;
        let phase = pose.frame as f32 * TAU / 32.;
        let mut body = p;
        if j.swimming() {
            body.y += -1.21 + 0.04 * (t * 4.).sin()
        }
        if j.riding() {
            body.y += run.height + 0.24
        }
        if mode == 0 && speed > 0. {
            body.y += 0.048 * phase.sin().abs()
        }
        parts[PERSON].push(at(body));
        for (i, d) in [-1., 1.].into_iter().enumerate() {
            let mut foot = body + pose.feet[i];
            if mode == 0 {
                foot.y = hill(-foot.z) + pose.feet[i].y;
            }
            foot = self.lock[i].place(foot, Vec3::ZERO, pose.contacts[i], 0.49);
            let hip = body + vec3(d * 0.136, 0.79, 0.);
            let [knee, toe] = bend(hip, foot, -Vec3::Z, [0.392, 0.38]).unwrap();
            parts[LIMB].extend([segment(hip, knee, 0.146), segment(knee, toe, 0.125)]);
            parts[BOOT].push(scale(toe - Vec3::Z * 0.05, vec3(0.17, 0.18, 0.31)));
            let shoulder = body + vec3(d * 0.27, 1.28, 0.);
            let a = phase.sin() * d;
            let goal = if j.since < 48 && j.stage > 0 {
                shoulder + vec3(0.18 * d, 0.17, -0.54)
            } else if j.swimming() {
                shoulder + vec3(0.31 * d, 0.43 * phase.cos() * d, -0.43 * a)
            } else if j.climbing() {
                shoulder + vec3(0.28 * d, 0.35 + 0.22 * a, -0.39)
            } else {
                shoulder
                    + vec3(
                        0.095 * d,
                        -0.48,
                        -0.096 - if speed > 0. { 0.23 * a } else { 0. },
                    )
            };
            let [elbow, hand] = bend(shoulder, goal, Vec3::Z, [0.31, 0.32]).unwrap();
            parts[COAT].push(segment(shoulder, elbow, 0.174));
            parts[LIMB].push(segment(elbow, hand, 0.138));
            parts[SKIN].push(scale(hand, Vec3::splat(0.14)));
            if d > 0. {
                parts[COAL].push(
                    quarter(hand + vec3(0.08, 0.045, -0.05), t) * A::from_scale(Vec3::splat(0.113)),
                )
            }
        }
        let moving = usize::from(speed > 0.);
        self.animator.update(
            r,
            &self.clips[moving].sample(t % self.clips[moving].duration()),
        );
        if !j.riding() && !j.swimming() && !j.climbing() {
            let fox = point(m + 3.8, (t * 0.65).sin() * 0.3 - 1.72);
            parts[ANIMAL].push(A::from_rotation_translation(
                Quat::from_rotation_y(if moving == 1 { PI } else { 0.1 }),
                fox,
            ));
        }
        if (-34.0..172.).contains(&m) || j.riding() {
            let a = if j.riding() {
                p + Vec3::Y * run.height
            } else {
                point(170., 0.) + Vec3::Y * 0.74
            };
            parts[HUB].push(scale(a, vec3(1.6, 0.4, 2.6)));
            for d in [-1., 1.] {
                parts[BARK].push(scale(a + vec3(d * 0.77, 0.39, 0.), vec3(0.1, 0.56, 2.65)));
                for z in [-0.975, 0.975] {
                    parts[WHEEL].push(A::from_rotation_translation(
                        Quat::from_rotation_y(PI / 2.) * Quat::from_rotation_z(-m / 0.35),
                        a + vec3(d * 0.86, 0.35 - (a.y - p.y), z),
                    ));
                }
            }
        }
        for (i, stop) in STOPS.iter().enumerate() {
            let d = stop.0 as f32;
            if (m - d).abs() > 86. {
                continue;
            }
            let at_gate = point(d + 1.8, 0.);
            let open = i < j.stage;
            match stop.1 {
                Task::Talk => {
                    parts[WARDEN].push(A::from_rotation_translation(
                        Quat::from_rotation_y(2.66),
                        point(d, 1.24),
                    ));
                    if !open {
                        parts[COAL].push(
                            quarter(point(d, 1.24) + Vec3::Y * (2.56 + 0.1 * t.sin()), 0.79)
                                * A::from_scale(Vec3::splat(0.27)),
                        )
                    }
                }
                Task::Ride => (),
                Task::Final => {
                    for k in 0..4 {
                        let angle = t * 0.42 + k as f32 * 0.56;
                        parts[RING].push(A::from_scale_rotation_translation(
                            Vec3::splat(1.1 + 0.59 * k as f32),
                            Quat::from_rotation_y(angle.sin() * 0.77),
                            at_gate + vec3(0., 3.68, -3.),
                        ));
                    }
                    parts[COAL].push(
                        quarter(at_gate + vec3(0., 3.62, -3.), t)
                            * A::from_scale(Vec3::splat(if open { 1.8 } else { 0.77 })),
                    );
                }
                Task::Climb | Task::Light => {
                    for d in [-1., 1.] {
                        let a = at_gate + Vec3::X * 2.35 * d;
                        parts[STONE].push(scale(a + Vec3::Y, vec3(0.7, 2., 0.7)));
                        parts[RING].push(at(a + Vec3::Y * 2.62) * A::from_scale(Vec3::splat(0.59)));
                        parts[if open { COAL } else { CRYSTAL }].push(
                            quarter(a + Vec3::Y * 2.62, t) * A::from_scale(Vec3::splat(0.45)),
                        );
                    }
                }
                task => {
                    parts[ARCH].push(at(at_gate));
                    let kind = if task == Task::Burn {
                        BARK
                    } else if task == Task::Frost {
                        CRYSTAL
                    } else {
                        STONE
                    };
                    for k in 0..17 {
                        let x = k as f32 * 0.34 - 2.72;
                        let h = 3.45 + 0.89 * (k as f32 * 3.).sin();
                        let mut shard = quarter(at_gate + vec3(x, h / 2., 0.), x.sin() * 0.32)
                            * A::from_scale(vec3(0.29, h, 0.58));
                        if open {
                            let u = if i + 1 == j.stage {
                                (j.since as f32 / 49.).min(1.)
                            } else {
                                1.
                            };
                            let q = at_gate
                                + vec3(
                                    x.signum() * u * 2.76 + x * (1. - 0.6 * u),
                                    0.15 + h * 0.5 * (1. - u) + 6. * u * (1. - u),
                                    x.sin() * 2. * u,
                                );
                            shard = quarter(q, x.sin() + u * 5.)
                                * A::from_scale(vec3(0.3, h * (1. - 0.92 * u), 0.42));
                        }
                        parts[if open { STONE } else { kind }].push(shard);
                    }
                }
            }
        }
        for n in 1..=46 {
            if collectible(n) && j.flecks & (1 << n) == 0 && (n as f32 * 40. - m).abs() < 65. {
                let q = point(n as f32 * 40., lane_for(n) as f32 / 1000.)
                    + Vec3::Y * (1.12 + (t * 2.).sin() * 0.18);
                parts[COAL].push(quarter(q, PI / 4.) * A::from_scale(Vec3::splat(0.26)));
                parts[RING].push(at(q) * A::from_scale(Vec3::splat(0.42)));
            }
        }
        for &(d, x) in peers {
            parts[WARDEN].push(at(point(d, x)))
        }
        for (batch, placements) in models[self.start..].iter_mut().zip(&parts) {
            batch.place_affine(r, placements);
        }

        p.y = body.y;
        p
    }
}
