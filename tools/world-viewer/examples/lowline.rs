//! Cook the pass plan, replay the game, profile and stream frames to a film encoder.
#[path = "../../../games/lowline/src/lib.rs"]
mod game;
use anyhow::{Result, ensure};
use clap::Parser;
use std::{io::Write, path::PathBuf, time::Instant};
use wgpu as w;
use world_viewer::{
    cinema::{self, PASSES, PipelineCache, Scene},
    materialx::{Domain, Library, Quality},
    renderer::Renderer,
};
#[derive(Parser)]
struct Options {
    #[arg(long, default_value = "captures/lowline")]
    assets: PathBuf,
    #[arg(long, default_value = "captures/lowline/render")]
    dest: PathBuf,
    #[arg(long, default_value_t = 1280)]
    width: u32,
    #[arg(long, default_value_t = 720)]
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
    benchmark: bool,
    #[arg(long)]
    snow: bool,
    #[arg(long)]
    manual: bool,
    #[arg(long, requires = "manual")]
    portrait: bool,
}
fn plan(quality: Quality) -> Result<cinema::Plan> {
    let docs: serde_json::Value =
        serde_json::from_str(include_str!("../../../games/lowline/graphs.json"))?;
    let mut items = vec![];
    for key in [
        "gust",
        "billboard",
        "oxidation",
        "plume",
        "droplet",
        "stock",
    ] {
        let g = &docs[key];
        let stage = match g[0].as_str() {
            Some("vertex") => Domain::Vertex,
            Some("volume") => Domain::Volume,
            Some("particle") => Domain::Particle,
            Some("post") => Domain::Post,
            _ => Domain::Surface,
        };
        items.push((key, stage, g[1].to_string()));
    }
    let graphs = items
        .iter()
        .map(|(key, stage, s)| (*key, *stage, s.as_str()))
        .collect::<Vec<_>>();
    cinema::compile(
        &mut Library::default(),
        &graphs,
        quality,
        include_str!("../../../games/lowline/district.wgsl"),
        if quality == Quality::Full {
            12800
        } else {
            5400
        },
    )
}
fn main() -> Result<()> {
    let opt = Options::parse();
    ensure!(opt.fps > 0 && 60 % opt.fps == 0, "fps should divide 60");
    let start = Instant::now();
    let plan = plan(opt.quality)?;
    std::fs::create_dir_all(&opt.dest)?;
    std::fs::write(opt.dest.join("plan.json"), serde_json::to_vec(&plan)?)?;
    if !opt.film && opt.shots.is_empty() && !opt.benchmark {
        return Ok(());
    }
    let raw = std::fs::read(opt.assets.join("motion.bin"))?;
    let motion: Vec<_> = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|x| f32::from_le_bytes(*x))
        .collect();
    ensure!(
        raw.len() % 4 == 0
            && motion.len() >= 3
            && motion.iter().all(|x| x.is_finite())
            && motion[0] == 56.
            && motion.len() == 3 + motion[0] as usize * (3 + 64 * 7)
            && motion[1] > 0.
            && motion[2] > 0.,
        "bad motion bank"
    );
    let mut r = Renderer::headless()?;
    r.resize_frame(opt.width, opt.height);
    let d = r.device();
    let mut game = game::Game::default();
    if opt.portrait {
        game.inspect(2.51, 0.02, 0.96);
    }
    game.snow = if opt.snow { 1. } else { 0. };
    let mut scene = Scene::new(&r, &mut PipelineCache::default(), &plan, &opt.assets)?;
    let queries = d
        .features()
        .contains(w::Features::TIMESTAMP_QUERY)
        .then(|| {
            d.create_query_set(&w::QuerySetDescriptor {
                label: None,
                ty: w::QueryType::Timestamp,
                count: 14,
            })
        });
    let buf = |usage| {
        d.create_buffer(&w::BufferDescriptor {
            label: None,
            size: 112,
            usage,
            mapped_at_creation: false,
        })
    };
    let result = buf(w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC);
    let staging = buf(w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ);
    let ready = start.elapsed().as_secs_f32();
    let mut stats = vec![];
    let mut footsteps = vec![];
    let mut stdout = std::io::stdout().lock();
    let mut frames = 0;
    let shots = opt
        .shots
        .iter()
        .map(|t| (t * 60.).round() as u32)
        .collect::<Vec<_>>();
    for tick in 0..(game::DURATION * 60.) as u32 {
        let shot = shots.contains(&tick);
        let record = tick % (60 / opt.fps) == 0;
        if shot || record && (opt.film || opt.benchmark) {
            let data = game.uniform(&motion, !opt.manual, opt.width, opt.height);
            let mut enc = d.create_command_encoder(&Default::default());
            scene.encode(
                r.queue(),
                &mut enc,
                r.color_target(),
                &data,
                queries.as_ref(),
            );
            if let Some(q) = &queries {
                enc.resolve_query_set(q, 0..14, &result, 0);
                enc.copy_buffer_to_buffer(&result, 0, &staging, 0, 112);
            }
            r.queue().submit([enc.finish()]);
            if shot || opt.film {
                let frame = r.readback()?;
                if shot {
                    frame.save(opt.dest.join(format!("frame-{tick:04}.png")))?;
                }
                if record && opt.film {
                    stdout.write_all(frame.as_raw())?;
                }
            }
            if queries.is_some() {
                let (tx, rx) = std::sync::mpsc::channel();
                staging.slice(..).map_async(w::MapMode::Read, move |res| {
                    let _ = tx.send(res);
                });
                d.poll(w::Maintain::Wait);
                rx.recv()??;
                stats.push(
                    bytemuck::cast_slice::<u8, u64>(&staging.slice(..).get_mapped_range())
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|pair| {
                            pair[1].saturating_sub(pair[0]) as f64
                                * r.queue().get_timestamp_period() as f64
                                * 1e-6
                        })
                        .collect::<Vec<_>>(),
                );
                staging.unmap();
            }
            frames += 1;
            if frames % 120 == 0 {
                eprintln!("{frames} frames in {:.2}s", start.elapsed().as_secs_f32());
            }
        }
        game.step(0., 0., 0., false, true);
        if game.last_step as usize > footsteps.len() {
            footsteps.push(game.seconds());
        }
    }
    ensure!(game.stage == 3, "incomplete route");
    let log = serde_json::json!({"frames":frames,"events":game.switches,"footsteps":footsteps,"passes":PASSES,"gpu_ms":stats,"setup_seconds":ready,"total_seconds":start.elapsed().as_secs_f32(),"quality":format!("{:?}",opt.quality),"resolution":[opt.width,opt.height]});
    std::fs::write(opt.dest.join("timings.json"), serde_json::to_vec(&log)?)?;
    eprintln!(
        "Rendered {frames} frames in {:.2}s",
        start.elapsed().as_secs_f32()
    );
    Ok(())
}
#[test]
fn link_all_passes() {
    for quality in [Quality::Economy, Quality::Full] {
        let p = plan(quality).unwrap();
        assert_eq!(p.draws.len(), 9);
        assert_eq!(p.maps.len(), 2);
    }
}
