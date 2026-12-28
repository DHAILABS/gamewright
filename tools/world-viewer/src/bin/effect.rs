//! Inspect an authored particle cue without loading a game or connecting to a server.
use anyhow::{Result, ensure};
use clap::Parser;
use glam::{Vec3, vec3};
use std::path::PathBuf;
use world_viewer::{
    landscape::{Camera, Landscape, Sight},
    particles::{Particles, cue::Cue},
    renderer::Renderer,
};
#[derive(Parser)]
struct Args {
    source: PathBuf,
    /// Render to a PNG. Omit to run on the CPU only.
    #[arg(long)]
    png: Option<PathBuf>,
    #[arg(long, default_value_t = 60)]
    ticks: u32,
    #[arg(long, default_value_t = 60)]
    hz: u32,
    #[arg(long, default_value_t = 2048)]
    budget: usize,
    #[arg(long, default_value_t = 1)]
    seed: u32,
    /// Move the source along X at this many metres per second.
    #[arg(long, default_value_t = 0.)]
    speed: f32,
}
fn main() -> Result<()> {
    let a = Args::parse();
    ensure!(
        (1..=1000).contains(&a.hz) && (1..=36000).contains(&a.ticks) && a.speed.is_finite(),
        "invalid preview clock or speed"
    );
    ensure!(
        a.budget <= 100000 && a.budget * (a.ticks as usize) <= 100000000,
        "reduce ticks or budget"
    );
    let cue = Cue::parse(&std::fs::read_to_string(a.source)?)?;
    let mut pool = Particles::new(a.budget, a.seed);
    let mut playback = cue.play(Vec3::ZERO, a.seed);
    let mut peak = 0;
    let dt = 1. / a.hz as f32;
    for i in 1..=a.ticks {
        pool.advance(dt);
        playback.tick(&mut pool, Vec3::X * (a.speed * i as f32 * dt), dt);
        peak = peak.max(pool.alive());
    }
    let report = serde_json::json!({"capacity":cue.capacity(),"peak":peak,"alive":pool.alive(),"dropped":pool.dropped(),"emitting":playback.emitting(),"ticks":a.ticks,"hz":a.hz});
    if let Some(path) = a.png {
        let mut r = Renderer::headless()?;
        r.resize_frame(1440, 900);
        let vertices = [[-12., -12.], [-12., 12.], [12., 12.], [12., -12.]]
            .map(|[x, z]| [x, -0.02, z, 0.35, 0.46, 0.55, 0., x, z]);
        let surface: world_viewer::materials::Maps = [
            include_bytes!("../../../../examples/ground/rough_cobble_albedo.jpg"),
            include_bytes!("../../../../examples/ground/rough_cobble_normal.jpg"),
            include_bytes!("../../../../examples/ground/rough_cobble_arm.jpg"),
        ];
        let mut stage = Landscape::new(&r, &vertices, &[0, 1, 2, 0, 2, 3], &[surface; 6]);
        stage.particles = pool;
        stage.night = true;
        stage.lamp = Some((vec3(0., 2., 0.), 4., vec3(0.42, 0.56, 0.72)));
        let eye = vec3(0., 1.7, 3.);
        let sight = Sight {
            eye,
            forward: (Vec3::Y * 0.8 - eye).normalize(),
        };
        stage.draw(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk { sight, models: &[] },
            |_| {},
        );
        r.readback()?
            .save_with_format(path, image::ImageFormat::Png)?;
    }
    println!("{report}");
    Ok(())
}
