//! A self-contained lighting study. Run with --help for capture and timing options.
use anyhow::{Error, Result};
use clap::Parser;
use glam::{Vec3, vec3};
use gw_audio::Mixer;
use image::{Rgba, RgbaImage};
use std::{
    f32::consts::{PI, TAU},
    path::PathBuf,
};
use world_viewer::{
    landscape::{Batch, Camera, Landscape, Sight},
    paint::{Look, Paint, Surface, Wrap},
    post::{Occlusion, Settings, Tonemap},
    renderer::Renderer,
    world::{Assets, Transform, World},
};

#[derive(Parser)]
struct Args {
    #[arg(long, default_value = "area-lights.png")]
    output: PathBuf,
    /// World file containing lighting prefabs.
    #[arg(long, default_value = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/world/lighting.world.json"))]
    library: PathBuf,
    /// Prefab to spawn. Try studio, moonlit_window, hearth or portal.
    #[arg(long, default_value = "studio")]
    rig: String,
    /// Keep only the first N panels in the prefab. Zero isolates ambient light.
    #[arg(long)]
    panels: Option<usize>,
    /// Measure this many frames after warmup, excluding PNG readback.
    #[arg(long, default_value_t = 0)]
    frames: u32,
}

fn material(r: &Renderer, roughness: u8, metal: u8) -> Surface {
    let map = Paint::linear(
        r,
        &RgbaImage::from_pixel(1, 1, Rgba([255, roughness, metal, 255])),
        [Wrap::Clamp; 2],
    );
    Surface::new(
        r,
        &Look {
            rough: Some(&map),
            ..Default::default()
        },
    )
}

// Revolve a profile of (radius, height, outward slope angle) around Y.
fn turn(
    r: &Renderer,
    rings: &[(f32, f32, f32)],
    color: Vec3,
    finish: Surface,
    x: f32,
) -> Result<Batch> {
    let mut vertices = vec![];
    let mut normals = vec![];
    for pair in rings.windows(2) {
        for i in 0..96 {
            for (j, k) in [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)] {
                let (rad, y, slope) = pair[k];
                let (s, c) = ((i + j) as f32 * TAU / 96.).sin_cos();
                vertices.push([rad * s, y, rad * c, color.x, color.y, color.z]);
                normals.push([s * slope.cos(), slope.sin(), c * slope.cos()]);
            }
        }
    }
    let count = vertices.len();
    let mut b = Batch::new(r, &vertices)
        .paint(r, &vec![[0.; 2]; count], &[(0..count as u32, Some(finish))])
        .and_then(|b| b.smooth(r, &normals))
        .map_err(Error::msg)?;
    b.place(r, &[[x, 0., 0., 1., 0.]]);
    Ok(b)
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut world = World::parse(&std::fs::read_to_string(&args.library)?, Assets::default())?;
    let rig = world.spawn_at("rig", &args.rig, Transform::default())?;
    if let Some(count) = args.panels {
        let hidden: Vec<_> = world
            .inspect("rig")
            .filter(|node| node.components.contains(&"rect_light"))
            .filter_map(|node| node.path.strip_prefix("rig/").map(str::to_owned))
            .skip(count)
            .collect();
        for path in hidden {
            world.set_enabled(rig, &path, false)?;
        }
    }
    let mut r = Renderer::headless()?;
    r.resize_frame(1280, 800);
    r.enable_post(Settings {
        tonemap: Tonemap::Aces,
        vignette: 0.36,
        ..Default::default()
    });
    r.set_occlusion(Some(Occlusion {
        strength: 0.9,
        ..Default::default()
    }));
    let mut png = std::io::Cursor::new(Vec::new());
    RgbaImage::new(512, 512).write_to(&mut png, image::ImageFormat::Png)?;
    let maps = [[png.get_ref().as_slice(); 3]; 6];
    let mut stage = Landscape::try_configured(&r, &[[0.; 9]; 3], &[0, 1, 2], &maps, false, true)
        .map_err(Error::msg)?;
    stage.palette = stage
        .palette
        .with_sun(Vec3::ZERO)
        .with_fill(Vec3::splat(0.05), Vec3::splat(0.009));
    stage.palette.haze.near = 40.;
    stage.palette.haze.far = 100.;
    let stats = world.sync(
        &r,
        &mut stage,
        &mut Mixer::default(),
        std::time::Duration::ZERO,
    );
    let mut models = vec![];
    // A continuous dark backdrop curves up behind the three plinths.
    let black = vec3(0.026, 0.034, 0.052);
    let brass = vec3(0.88, 0.46, 0.14);
    let up = PI / 2.;
    models.push(turn(
        &r,
        &[
            (0., 0., up),
            (5., 0., up),
            (6., 0.35, 2.2),
            (6.5, 1., PI),
            (6.5, 10., PI),
        ],
        black,
        material(&r, 150, 20),
        0.,
    )?);
    let sphere: Vec<_> = (0..=64)
        .map(|k| {
            let a = k as f32 * PI / 64. - up;
            (0.72 * a.cos(), 1.01 + 0.72 * a.sin(), a)
        })
        .collect();
    for (x, color, rough, metal) in [
        (-1.86, Vec3::splat(0.78), 24, 255),
        (0., vec3(0.92, 0.34, 0.16), 84, 255),
        (1.86, vec3(0.04, 0.29, 0.34), 165, 12),
    ] {
        models.push(turn(&r, &sphere, color, material(&r, rough, metal), x)?);
        let base = [
            (0.83, 0., 0.),
            (0.83, 0.21, 0.),
            (0.8, 0.25, up),
            (0.29, 0.25, up),
            (0.26, 0.32, 0.),
        ];
        models.push(turn(&r, &base, black, material(&r, 100, 50), x)?);
        for (rad, y) in [(0.835, 0.14), (0.27, 0.305)] {
            models.push(turn(
                &r,
                &[(rad, y, 0.), (rad, y + 0.024, 0.)],
                brass,
                material(&r, 86, 220),
                x,
            )?);
        }
    }
    let eye = vec3(0., 1.92, 3.36);
    let sight = Sight {
        eye,
        forward: (Vec3::Y * 0.90 - eye).normalize(),
    };
    let camera = Camera::Walk {
        sight,
        models: &models,
    };
    let timed = args.frames > 0 && r.enable_capture_timing();
    let mut wall = vec![];
    let mut scene = vec![];
    for i in 0..=args.frames {
        let start = std::time::Instant::now();
        stage.draw(&r, None, Vec3::ZERO, camera, |_| {});
        let gpu = r.finish_capture();
        if i > 0 {
            wall.push(start.elapsed().as_secs_f64() * 1000.);
            if let Some(ms) = gpu.and_then(|s| s.scene_ms) {
                scene.push(ms);
            }
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied()
    };
    println!(
        "{}",
        serde_json::json!({
            "adapter": r.info.name, "driver": r.info.driver_info, "backend": format!("{:?}", r.info.backend),
            "rig": args.rig, "panels": stats.lights, "gpu_timing": timed,
            "frames": args.frames, "median_ms": median(&mut wall), "scene_ms": median(&mut scene)
        })
    );
    r.readback()?.save(args.output)?;
    Ok(())
}
