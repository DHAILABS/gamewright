//! Replay the Vesper Optics sequence on the native Cinema renderer or cook WebGPU.
#[path = "../../../games/lowline2/director.rs"]
mod director;
#[allow(dead_code)]
#[path = "../../../games/lowline/src/lib.rs"]
mod runner;
use anyhow::{Result, ensure};
use clap::Parser;
use std::{fs, io::Write, path::PathBuf};
use world_viewer::{
    cinema::{History, PipelineCache, Recipe, Scene},
    materialx::Quality,
    renderer::Renderer,
};
#[derive(Parser)]
struct Options {
    #[arg(long, default_value = "captures/lowline2")]
    assets: PathBuf,
    #[arg(long, default_value_t = 960)]
    width: u32,
    #[arg(long, default_value_t = 540)]
    height: u32,
    #[arg(long, default_value_t = 30)]
    fps: u32,
    #[arg(long, default_value = "full")]
    quality: Quality,
    #[arg(long, value_delimiter = ',')]
    shots: Vec<f32>,
    #[arg(long)]
    film: bool,
    #[arg(long)]
    web: bool,
}
fn main() -> Result<()> {
    let o = Options::parse();
    ensure!(
        o.fps > 0 && 60 % o.fps == 0 && o.width >= 64 && o.height >= 64,
        "invalid format"
    );
    let recipe = Recipe::load(&o.assets.join("surfaces.json"))?;
    let (plan, report) = recipe.compile_with_effects(o.quality, director::FX)?;
    ensure!(
        report.maps.first().is_some_and(|pair| pair.0 == "wear.png"),
        "wear binding changed"
    );
    let dir = &o.assets;
    if o.web {
        fs::write(
            dir.join("scene.bin"),
            recipe.web_bundle_with_effects(dir, director::FX)?,
        )?;
    }
    let motion = fs::read(dir.join("motion.bin"))?;
    let m: Vec<_> = motion
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f32::from_le_bytes(*p))
        .collect();
    let mut game = runner::Game::default();
    let mut bank = director::LightBank::new();
    let mut history = History::default();
    let mut r = Renderer::headless()?;
    r.resize_frame(o.width, o.height);
    let mut scene = Scene::new(&r, &mut PipelineCache::default(), &plan, dir)?;
    let shots: Vec<_> = o.shots.iter().map(|x| (x * 60.).round() as usize).collect();
    let mut stdout = std::io::stdout().lock();
    let mut track = if o.web {
        Some(fs::File::create(dir.join("poses.bin"))?)
    } else {
        None
    };
    let mut steps = vec![];
    let start = std::time::Instant::now();
    let mut frames = 0;
    for tick in 0..(director::SECONDS * 60.) as usize {
        let shot = shots.contains(&tick);
        let record = tick % (60 / o.fps) as usize == 0;
        if shot || record && (o.film || o.web) {
            let (frame, id) = bank.frame(&game, &m, o.width as f32 / o.height as f32);
            let data = history.encode(&frame, id, [o.width, o.height]);
            if record && let Some(track) = &mut track {
                track.write_all(bytemuck::cast_slice(&data))?;
            }
            if shot || record && o.film {
                let mut enc = r.device().create_command_encoder(&Default::default());
                scene.encode(r.queue(), &mut enc, r.color_target(), &data, None);
                r.queue().submit([enc.finish()]);
                let image = r.readback()?;
                if shot {
                    image.save(dir.join(format!("view-{tick:04}.png")))?;
                }
                if record && o.film {
                    stdout.write_all(image.as_raw())?;
                }
                frames += 1;
                if frames % 120 == 0 {
                    eprintln!("{frames} frames in {:.1}s", start.elapsed().as_secs_f32());
                }
            }
        }
        game.step(0., director::walk(game.seconds()), 0., false, false);
        if game.last_step as usize > steps.len() {
            steps.push(game.seconds());
        }
    }
    fs::write(dir.join("steps.json"), serde_json::to_vec(&steps)?)?;
    eprintln!(
        "Finished {frames} frames in {:.1}s. Courier at {:?}",
        start.elapsed().as_secs_f32(),
        game.position
    );
    Ok(())
}
