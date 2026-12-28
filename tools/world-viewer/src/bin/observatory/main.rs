#[path = "../common/mod.rs"]
mod common;
#[path = "../common/architecture.rs"]
mod kit;
use anyhow::Result;
use common::{Demo, Input, Quality};
use glam::{Affine3A, Quat, Vec3, Vec4, vec3};
use kit::{BRASS, Mesh, Walk};
use std::f32::consts::TAU;
use winit::keyboard::KeyCode::*;
use world_viewer::{
    atmosphere::Sky,
    effects::{Arc, Ramp, Trail},
    landscape::{Batch, Camera, Landscape, Sight},
    lens::{Lens, Mist},
    lights::Light,
    renderer::Renderer,
    vfx::{
        Effect,
        fracture::{Piece, Structure, scatter},
    },
};
const CORE: Vec3 = Vec3::new(0., 3., 0.);
const ROCK: [f32; 3] = [0.12, 0.16, 0.25];
fn seal() -> Result<Structure> {
    Structure::new((0..72usize).map(|i| {
        let a = TAU * (i % 12) as f32 / 12.;
        Piece {
            pose: Affine3A::from_rotation_translation(
                Quat::from_rotation_y(a),
                vec3(3.2 * a.sin(), 0.24 + 0.48 * (i / 12) as f32, 3.2 * a.cos()),
            ),
            strength: 1.,
            support: i.checked_sub(12),
            clearance: 0.24,
        }
    }))
}
use world_viewer::paint::{Look, Paint, Parameters, Surface, Wrap};
struct Orrery {
    gem: Surface,
    land: Landscape,
    models: Vec<Batch>,
    seal: Structure,
    masonry: Effect,
    nova: Effect,
    stardust: Effect,
    walk: Walk,
    cast: f32,
    held: bool,
    dust: f32,
}
impl Demo for Orrery {
    const NAME: &'static str = "Gamewright  /  Arcane Observatory";
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        let mut land = kit::stage(r, q)?;
        Sky::at(39., 20., 23., 14.).apply(&mut land);
        r.enable_post(world_viewer::post::Settings {
            exposure: 0.72,
            tonemap: world_viewer::post::Tonemap::Aces,
            bloom: (q == Quality::High).then(|| world_viewer::post::Bloom {
                strength: 0.16,
                ..Default::default()
            }),
            vignette: 0.43,
            ..Default::default()
        });
        let mut hall = Mesh::default();
        hall.turn(
            Vec3::ZERO,
            96,
            &[(20., 0.), (0., 0.)],
            [0.034, 0.051, 0.096],
        );
        hall.turn(Vec3::ZERO, 96, &[(14., 3.8), (14., 0.)], ROCK);
        for j in 0..80 {
            let a = j as f32 * TAU / 80.;
            let h = 4. + (j as f32 * 73.).sin() * 1.7;
            hall.turn(
                vec3(a.sin(), 0., a.cos()) * 15.,
                6,
                &[(1.3, 0.), (0.84, h), (0., h + 2.)],
                ROCK,
            );
        }

        for j in 0..20 {
            let a = j as f32 * TAU / 20.;
            let d = vec3(a.sin(), 0., a.cos());
            let p = d * 10.;
            let h = if j % 2 == 0 { 9. } else { 6. };
            hall.turn(
                p,
                12,
                &[
                    (0.9, 0.),
                    (0.9, 0.34),
                    (0.6, 0.6),
                    (0.45, h),
                    (0.74, h + 0.38),
                    (0., h + 0.38),
                ],
                ROCK,
            );
            for y in [0.6, 0.9, h - 0.3, h] {
                hall.turn(
                    p,
                    12,
                    &[(0.63, y), (0.64, y + 0.08), (0.45, y + 0.1)],
                    BRASS,
                )
            }
            hall.turn(p, 8, &[(0.61, h + 0.38), (0., h + 2.5)], BRASS);
            land.lights.push(Light::point(
                d * 8.8 + Vec3::Y * 1.65,
                6.,
                vec3(5., 1.35, 0.29),
            ));
        }
        for j in 0..120 {
            let a = j as f32 * TAU / 120.;
            let q = Quat::from_rotation_y(a);
            hall.oriented(
                q * Vec3::Z * 6.,
                vec3(0.035, 0.035, if j % 5 == 0 { 1.2 } else { 0.38 }),
                q,
                BRASS,
            );
        }
        for radius in [4.1, 5.7, 6.3, 8.] {
            hall.turn(
                Vec3::ZERO,
                160,
                &[(radius, 0.012), (radius - 0.065, 0.012)],
                BRASS,
            );
        }
        hall.turn(
            Vec3::ZERO,
            16,
            &[(1.4, 0.), (1.4, 0.28), (0.63, 0.74), (0.98, 1.1), (0., 1.1)],
            ROCK,
        );
        let mut ring = Mesh::default();
        ring.turn(
            Vec3::ZERO,
            96,
            &[
                (1.94, -0.045),
                (2.02, -0.045),
                (2.02, 0.045),
                (1.94, 0.045),
                (1.94, -0.045),
            ],
            BRASS,
        );
        for i in 0..24 {
            let q = Quat::from_rotation_y(i as f32 * TAU / 24.);
            ring.oriented(
                q * Vec3::Z * 2.,
                vec3(0.05, 0.15, 0.26),
                q,
                [0.55, 0.96, 1.],
            );
        }
        let mut gem = Mesh::default();
        gem.turn(
            Vec3::ZERO,
            7,
            &[(0., -1.2), (0.67, 0.), (0.49, 0.74), (0., 1.3)],
            [0.25, 0.82, 1.],
        );
        let mut stone = Mesh::default();
        stone.block(Vec3::ZERO, vec3(1.52, 0.46, 0.51), ROCK);
        stone.block(Vec3::Z * 0.26, vec3(1.54, 0.055, 0.025), BRASS);
        stone.oriented(
            Vec3::Z * 0.29,
            vec3(0.22, 0.22, 0.035),
            Quat::from_rotation_z(0.785),
            BRASS,
        );
        for i in 0..6 {
            let a = i as f32 * TAU / 6.;
            let p = vec3(a.sin(), 0., a.cos()) * 4.85;
            land.vfx.play(&Effect::preset("runes")?, p, p, i);
        }
        if q == Quality::High {
            let mut lens = Lens {
                temporal: 0.32,
                shutter: 0.2,
                ..Default::default()
            };
            lens.mist[0] = Mist {
                centre: CORE,
                radius: 8.,
                density: 0.024,
                radiance: vec3(0.1, 0.66, 1.4),
                axis: Vec3::Y,
                beam_radius: 1.1,
            };
            land.lens = Some(lens);
        }
        let orm = Paint::linear(
            r,
            &image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 78, 160, 255])),
            [Wrap::Repeat; 2],
        );
        let surface = Surface::new(
            r,
            &Look {
                rough: Some(&orm),
                metallic: 0.67,
                roughness: 0.95,
                ..Default::default()
            },
        );
        let n = gem.0.len();
        let crystal = gem
            .batch(r)
            .paint(
                r,
                &vec![[0., 0.]; n],
                &[(0..n as u32, Some(surface.clone()))],
            )
            .map_err(anyhow::Error::msg)?;
        let masonry = Effect::preset("masonry")?;
        let nova = Effect::preset("nova")?;
        let stardust = Effect::preset("stardust")?.tuned(|recipe, _| {
            recipe.fields[0].blocks = 4;
            recipe.fields[0].radius = 0.018;
        })?;
        for effect in [&masonry, &nova, &stardust] {
            land.prepare_effect(r, effect);
        }
        Ok(Self {
            masonry,
            nova,
            stardust,
            gem: surface,
            land,
            models: vec![hall.batch(r), ring.batch(r), crystal, stone.batch(r)],
            seal: seal()?,
            walk: Walk {
                eye: vec3(0., 1.65, 7.),
                yaw: 0.,
                pitch: 0.21,
            },
            cast: 99.,
            held: false,
            dust: 0.,
        })
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        let t = input.time;
        let dt = input.dt;
        let s = &mut self.land;
        let p = CORE + Vec3::Y * (0.4 + 0.22 * (t * 2.).sin());
        let press = if input.scripted {
            t >= 4.7
        } else {
            input.down(Space)
        };
        if input.down(KeyR) {
            self.seal = seal()?;
            self.cast = 99.;
        }
        if press && !self.held && self.cast > 1. {
            self.cast = 0.;
            for j in 0..12 {
                let a = j as f32 * TAU / 12.;
                s.effects.arc(Arc {
                    from: p,
                    to: vec3(3.2 * a.sin(), 0.28, 3.2 * a.cos()),
                    rise: 1.75,
                    travel: 1.,
                    trail: Trail {
                        width: [0.14, 0.025],
                        point_life: 0.7,
                        along: Ramp {
                            from: Vec4::new(1., 5., 9., 1.),
                            to: Vec4::new(0.4, 0.1, 3., 0.3),
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }
        }
        self.held = press;
        if self.cast < 1. && self.cast + dt >= 1. {
            let hits = self.seal.damage(Vec3::Y * 0.2, 5., 5., 5.);
            scatter(&hits, &mut s.vfx, &self.masonry, 4);
            s.vfx.play(&self.nova, Vec3::ZERO, p, 73);
        }
        self.gem.set(
            r,
            Parameters {
                emission: 0.14 + 0.12 * (3. * t).cos() + 1.5 * (-4. * (self.cast - 1.).abs()).exp(),
                ..Default::default()
            },
        )?;
        self.cast += dt;
        self.dust -= dt;
        if self.dust <= 0. {
            self.dust = 3.2;
            s.vfx.play(&self.stardust, p, p, (t * 100.) as u32);
        }
        self.seal.advance(dt, |_, _| 0.);
        self.models[3].place_affine(r, &self.seal.poses().collect::<Vec<_>>());
        self.models[1].place_affine(
            r,
            &(0..3)
                .map(|i| {
                    let f = i as f32;
                    Affine3A::from_scale_rotation_translation(
                        Vec3::splat(0.75 + f * 0.17),
                        Quat::from_rotation_y(t * 0.58 + f * 2.)
                            * Quat::from_rotation_x(0.5 + f * 0.57 + t * 0.4),
                        p,
                    )
                })
                .collect::<Vec<_>>(),
        );
        self.models[2].place_affine(
            r,
            &[Affine3A::from_rotation_translation(
                Quat::from_rotation_y(1.6 * t),
                p,
            )],
        );
        s.lights.truncate(20);
        s.lights.push(Light::point(
            p + vec3(0.5, 0.3, 1.3),
            12.,
            vec3(0.7, 3., 6.) * (1. + 3. * (-(self.cast - 1.).abs() * 4.).exp()),
        ));
        let sight = if input.scripted {
            let u = t % 4.;
            let (eye, at) = if t < 4. {
                (vec3(-3. + u, 4.9 - u * 0.41, 7.9 - u * 0.74), p)
            } else if t < 8. {
                (vec3(1. + u * 1.15, 2.5 + u * 0.76, 8.), CORE - Vec3::Y)
            } else {
                (vec3(-5. + u, 8. + u, 6. - u), CORE - Vec3::Y)
            };
            if u < dt {
                r.reset_history()
            }
            Sight {
                eye,
                forward: (at - eye).normalize(),
            }
        } else {
            self.walk.walk(input, |p| {
                let d = p.with_y(0.).length();
                d < 8.9
                    && d > if self.cast < 1. || self.seal.health(0) == Some(1.) {
                        3.7
                    } else {
                        1.65
                    }
            })
        };
        s.advance(dt);
        s.draw(
            r,
            target,
            sight.eye,
            Camera::Walk {
                sight,
                models: &self.models,
            },
            |o| {
                if !input.scripted {
                    o.text(
                        glam::vec2(18., 22.),
                        "SPACE   Break the seal     R   Restore",
                        [1., 0.84, 0.51],
                    );
                }
            },
        );
        Ok(())
    }
}
fn main() -> Result<()> {
    common::run::<Orrery>()
}
