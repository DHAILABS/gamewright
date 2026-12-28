//! The twin gates. Only the two painted discs supply coloured local light.
#[allow(dead_code)]
#[path = "../src/bin/common/mod.rs"]
mod common;
#[allow(dead_code)]
#[path = "../src/bin/common/architecture.rs"]
mod kit;
use anyhow::{Error, Result};
use clap::Parser;
use common::Quality;
use glam::{Quat, Vec3, vec3};
use image::{Rgba, RgbaImage};
use kit::{BRASS, Mesh};
use std::{f32::consts::TAU, path::PathBuf, time::Instant};
use world_viewer::{
    landscape::bake::{BakeScene, Lighting, Triangle},
    landscape::{Batch, Camera, Sight},
    lens::{Indirect, IndirectResolution, Lens, ScreenReflection},
    paint::{Look, Paint, Surface, Wrap},
    post::{Occlusion, Settings, Tonemap},
    renderer::Renderer,
};

#[derive(Parser)]
struct Args {
    #[arg(long, default_value = "gates.png")]
    output: PathBuf,
    /// Use zero to measure the same shot without bounced light.
    #[arg(long, default_value_t = 1.)]
    strength: f32,
    #[arg(long, default_value_t = 4.)]
    radius: f32,
    /// Reduce the indirect lighting cost by gathering at quarter resolution.
    #[arg(long)]
    quarter: bool,
    /// Measure this many frames after warmup.
    #[arg(long, default_value_t = 32)]
    frames: u32,
    /// Trace static geometry for world-space bounce and room reflections.
    #[arg(long)]
    baked: bool,
    /// Trace visible geometry over the polished floor without adding water.
    #[arg(long)]
    reflect: bool,
    /// Pan across the hall to move one source outside the frame.
    #[arg(long, default_value_t = 0., allow_hyphen_values = true)]
    aim: f32,
}

fn gate(
    r: &Renderer,
    hall: &mut Mesh,
    x: f32,
    rgb: [f32; 3],
    faces: &mut Vec<Triangle>,
) -> Result<Batch> {
    let centre = vec3(x, 1.72, 0.);
    let mut disc = Vec::new();
    let mut uv = Vec::new();
    for j in 0..96 {
        let angle = j as f32 * TAU / 96.;
        let rot = Quat::from_rotation_z(angle);
        let strip = |hall: &mut Mesh, radius, z, width, height, color| {
            hall.oriented(
                centre + rot * vec3(0., radius, z),
                vec3(width, height, 0.09),
                rot,
                color,
            );
        };
        strip(hall, 1.39, 0.12, 0.092, 0.055, BRASS);
        strip(hall, 1.55, 0.03, 0.098, 0.26, [0.20, 0.22, 0.27]);
        strip(hall, 1.69, 0.10, 0.111, 0.026, BRASS);
        strip(
            hall,
            1.52,
            0.10,
            0.018,
            if j % 4 == 0 { 0.17 } else { 0.065 },
            BRASS,
        );
        let point = |i: f32| Quat::from_rotation_z(angle + i * TAU / 96.) * Vec3::Y;
        for d in [Vec3::ZERO, point(0.), point(1.)] {
            let p = centre + d * 1.4;
            disc.push([p.x, p.y, p.z, 0., 0., 0.]);
            uv.push([0.5 + d.x * 0.5, 0.5 + d.y * 0.5]);
        }
    }
    for v in disc.as_chunks::<3>().0 {
        faces.push(Triangle {
            vertices: v.map(|p| Vec3::from_slice(&p)),
            albedo: Vec3::ZERO,
            emission: Vec3::from(rgb),
        });
    }
    let map = RgbaImage::from_fn(512, 512, |u, v| {
        let x = (u as f32 - 255.5) / 256.;
        let y = (v as f32 - 255.5) / 256.;
        let t = y.atan2(x);
        let d = x.hypot(y);
        let spiral = (d * 28. + t * 4. + (t * 7. - d * 12.).sin()).cos();
        let rim = ((d - 0.72) * 3.6).max(0.).powi(2);
        let ring = |radius: f32| (1. - (d - radius).abs() * 120.).max(0.);
        let rune = ring(0.56 + 0.15 * (6. * t).cos()) + ring(0.15) + ring(0.74);
        let a = (255. * (0.04 + 0.08 * (1. + spiral) + 0.72 * rim + rune)).min(255.) as u8;
        Rgba([a, a, a, 255])
    });
    let glow = Paint::linear(r, &map, [Wrap::Clamp; 2]);
    let material = Surface::new(
        r,
        &Look {
            glow: Some(&glow),
            glow_color: rgb,
            ..Default::default()
        },
    );
    let mut batch = Batch::new(r, &disc)
        .paint(r, &uv, &[(0..disc.len() as u32, Some(material))])
        .map_err(Error::msg)?;
    batch.place(r, &[[0., 0., 0., 1., 0.]]);
    Ok(batch)
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut r = Renderer::headless()?;
    r.resize_frame(1280, 800);
    let mut stage = kit::stage(&mut r, Quality::Low)?;
    r.enable_post(Settings {
        tonemap: Tonemap::Aces,
        vignette: 0.42,
        ..Default::default()
    });
    r.set_occlusion(Some(Occlusion {
        strength: 0.9,
        ..Default::default()
    }));
    stage.palette = stage
        .palette
        .with_fill(Vec3::splat(0.11), Vec3::splat(0.038))
        .with_sun(vec3(0.15, 0.15, 0.18));
    stage.key_direction = vec3(-1., 1., 0.23).normalize();
    stage.lens = Some(Lens {
        reflection: args.reflect.then_some(ScreenReflection {
            center: vec3(0., 0.07, 2.8),
            half_size: vec3(6., 0.2, 3.25),
            reach: 14.,
            strength: 0.9,
            roughness: 0.13,
            normal: Some(Vec3::Y),
        }),
        indirect: Some(Indirect {
            resolution: if args.quarter {
                IndirectResolution::Quarter
            } else {
                IndirectResolution::Half
            },
            radius: args.radius,
            strength: args.strength,
            ..Default::default()
        }),
        ..Default::default()
    });
    let stone = [0.32, 0.35, 0.4];
    let mut hall = Mesh::default();
    hall.block(vec3(0., 3., -0.87), vec3(30., 7., 0.2), [0.05; 3]);
    for i in -10..=10 {
        for j in 0..10 {
            let tone = 0.34 + 0.03 * ((i * 13 + j * 47 + 303) % 5) as f32;
            hall.block(
                vec3(i as f32, 0., j as f32),
                vec3(0.985, 0.14, 0.985),
                [tone; 3],
            );
            hall.block(
                vec3(
                    i as f32 * 1.28 + 0.64 * (j % 2) as f32,
                    j as f32 * 0.65 + 0.325,
                    -0.4,
                ),
                vec3(1.268, 0.638, 0.56),
                [tone * 0.42, tone * 0.46, tone * 0.54],
            );
        }
    }
    for x in [-4., 0., 4.] {
        let p = vec3(x, 0., 0.37);
        hall.turn(
            p,
            16,
            &[
                (0.54, 0.),
                (0.54, 0.25),
                (0.42, 0.38),
                (0.34, 0.59),
                (0.29, 3.63),
                (0.46, 3.85),
                (0.46, 4.13),
            ],
            stone,
        );
        for y in [0.31, 0.59, 0.69, 3.55, 3.74, 3.92] {
            let radius = if y < 0.45 || y > 3.65 { 0.49 } else { 0.355 };
            hall.turn(
                p,
                16,
                &[
                    (radius - 0.1, y),
                    (radius, y + 0.015),
                    (radius, y + 0.06),
                    (radius - 0.1, y + 0.075),
                ],
                BRASS,
            );
        }
        for j in 0..12 {
            let a = j as f32 * TAU / 12.;
            hall.turn(
                p + vec3(a.cos() * 0.31, 0., a.sin() * 0.31),
                8,
                &[(0.036, 0.71), (0.036, 3.56)],
                stone,
            );
        }
    }
    for (y, depth, h) in [(4.04, 1.8, 0.18), (4.21, 1.95, 0.09), (4.5, 2.2, 0.48)] {
        hall.block(vec3(0., y, 0.), vec3(20., h, depth), stone);
    }
    let mut faces = Vec::new();
    let left = gate(&r, &mut hall, -2., [0.025, 3.2, 5.6], &mut faces)?;
    let right = gate(&r, &mut hall, 2., [6., 1.26, 0.04], &mut faces)?;
    let mut bake_ms = None;
    if args.baked {
        let start = Instant::now();
        for v in hall.0.as_chunks::<3>().0 {
            let [a, b, c] = v.map(|p| Vec3::from_slice(&p));
            // The rotational meshes include collapsed caps.
            if (b - a).cross(c - a).length_squared() < 1e-14 {
                continue;
            }
            faces.push(Triangle {
                vertices: [a, b, c],
                albedo: Vec3::from_slice(&v[0][3..]).clamp(Vec3::ZERO, Vec3::ONE),
                emission: Vec3::ZERO,
            });
        }
        let world = BakeScene::new(faces).map_err(Error::msg)?;
        let lighting = Lighting {
            toward_sun: stage.key_direction,
            sunlight: Vec3::splat(0.15),
            sky: Vec3::splat(0.018),
            bounces: 2,
        };
        for (i, x) in [-2., 2.].into_iter().enumerate() {
            let capture = world
                .bake(vec3(x, 1.76, 1.45), vec3(2.46, 2.64, 2.02), lighting)
                .map_err(Error::msg)?;
            stage
                .set_baked_probe(i, Some(capture))
                .map_err(Error::msg)?;
        }
        stage.surface.indirect = 0.75;
        stage.surface.reflection = 0.76;
        bake_ms = Some(start.elapsed().as_secs_f64() * 1000.);
    }
    let models = [hall.batch(&r), left, right];
    let eye = vec3(0.7, 2.15, 5.65);
    let sight = Sight {
        eye,
        forward: (vec3(args.aim, 1.54, 0.) - eye).normalize(),
    };
    let camera = Camera::Walk {
        sight,
        models: &models,
    };
    let timed = r.enable_capture_timing();
    let (mut wall, mut post) = (Vec::new(), Vec::new());
    for i in 0..=args.frames {
        let start = Instant::now();
        stage.draw(&r, None, Vec3::ZERO, camera, |_| {});
        let gpu = r.finish_capture();
        if i != 0 {
            wall.push(start.elapsed().as_secs_f64() * 1000.);
            if let Some(t) = gpu.and_then(|g| g.post_ms) {
                post.push(t);
            }
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied()
    };
    r.readback()?.save(args.output)?;
    println!(
        "{}",
        serde_json::json!({"adapter":r.info.name,"backend":format!("{:?}",r.info.backend),
              "quarter":args.quarter,"strength":args.strength,"radius":args.radius,"frames":args.frames,"gpu_timing":timed,
              "median_ms":median(&mut wall),"post_ms":median(&mut post),"bake_ms":bake_ms,"reflect":args.reflect})
    );
    Ok(())
}
