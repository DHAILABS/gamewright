//! Load, validate, inspect, profile and compare authored world productions.
use anyhow::{Result, ensure};
use clap::Parser;
use glam::{Mat4, Vec3};
use std::{fs, path::PathBuf, time::Instant};
use world_viewer::{
    cinema::{
        Budget, History, PipelineCache, Profiler, Scene, WORLD_EFFECTS, district::Production,
    },
    materialx::Quality,
    renderer::Renderer,
};

#[derive(Parser)]
struct Args {
    file: PathBuf,
    #[arg(long)]
    check: bool,
    #[arg(long, default_value = "captures/production")]
    output: PathBuf,
    #[arg(long, default_value = "full")]
    quality: Quality,
    #[arg(long, default_value_t = 1280)]
    width: u32,
    #[arg(long, default_value_t = 720)]
    height: u32,
    #[arg(long, default_value_t = 1)]
    frames: u32,
    #[arg(long)]
    web: bool,
    #[arg(long)]
    baseline: Option<PathBuf>,
    #[arg(long, default_value_t = 2.)]
    max_mae: f64,
}
fn main() -> Result<()> {
    let a = Args::parse();
    ensure!(
        a.frames > 0 && a.width >= 8 && a.height >= 8 && a.max_mae >= 0.,
        "invalid options"
    );
    let mut run = Production::load(&a.file)?;
    let (plan, report) = run.recipe.compile_with_effects(a.quality, WORLD_EFFECTS)?;
    let size = [a.width, a.height];
    let mut info = serde_json::json!({"size":size,"materials":report,"nodes":run.graph.iter().map(|(_,n)|n.path()).collect::<Vec<_>>(),"meshes":run.atlas.meshes.len(),"characters":run.actors.len()});
    let mut history = History::default();
    let mut gpu = if a.check {
        None
    } else {
        fs::create_dir_all(&a.output)?;
        let mut r = Renderer::headless()?;
        r.resize_frame(size[0], size[1]);
        let s = Scene::new(&r, &mut PipelineCache::default(), &plan, &run.root)?;
        let p = Profiler::new(r.device(), r.queue());
        Some((r, s, p))
    };
    if a.web {
        fs::create_dir_all(&a.output)?;
        fs::write(
            a.output.join("scene.bin"),
            run.recipe
                .web_bundle_with_effects(&run.root, WORLD_EFFECTS)?,
        )?;
        fs::write(
            a.output.join("cinema.js"),
            include_str!("../src/cinema/web.js"),
        )?;
    }
    let mut times = vec![];
    let mut partial = vec![];
    let mut previous = String::new();
    let mut cut = 0;
    for i in 0..a.frames {
        let start = Instant::now();
        let events = run.advance(u32::from(i != 0), None, size)?;
        let name = run.cursor.current().0;
        if name != previous {
            previous = name.into();
            cut += 1;
        }
        let f = &mut run.frame;
        let sun = f.environment.toward_sun;
        f.light_view_projection = Mat4::orthographic_lh(-10., 10., -10., 10., 0.01, 80.)
            * Mat4::look_at_lh(sun * 24., Vec3::ZERO, Vec3::Y);
        let packet = run.packet(a.height, None, if i == 0 { 8 } else { 1 })?;
        let data = history.encode(&run.frame, cut, size);
        if i == 0 {
            info["counts"] = serde_json::json!(packet.counts());
            info["initial_cues"] = serde_json::to_value(events)?;
            if a.web {
                fs::write(a.output.join("packet.json"), serde_json::to_vec(&packet)?)?;
                fs::write(a.output.join("frame.bin"), bytemuck::cast_slice(&data))?;
            }
        }
        if let Some((r, scene, profiler)) = &mut gpu {
            scene.place_world(&packet)?;
            let mut enc = r.device().create_command_encoder(&Default::default());
            scene.encode(
                r.queue(),
                &mut enc,
                r.color_target(),
                &data,
                profiler.as_ref().map(Profiler::query),
            );
            if let Some(p) = &profiler {
                p.resolve(&mut enc)
            }
            r.queue().submit([enc.finish()]);
            if let Some(p) = profiler {
                let sample = p.finish(r.device())?;
                if i >= 3 {
                    times.push(sample);
                    partial.push(start.elapsed().as_secs_f64() * 1000.)
                }
            }
            if i == 0 || i + 1 == a.frames {
                let img = r.readback()?;
                let file = format!("frame-{i:04}.png");
                img.save(a.output.join(&file))?;
                if let Some(base) = &a.baseline {
                    let reference = image::open(base.join(&file))?.to_rgba8();
                    ensure!(
                        reference.dimensions() == img.dimensions(),
                        "baseline size mismatch"
                    );
                    let mae = reference
                        .as_raw()
                        .chunks_exact(4)
                        .zip(img.as_raw().chunks_exact(4))
                        .flat_map(|(a, b)| (0..3).map(move |i| a[i].abs_diff(b[i]) as f64))
                        .sum::<f64>()
                        / (f64::from(a.width) * f64::from(a.height) * 3.);
                    ensure!(
                        mae <= a.max_mae,
                        "{file} mean RGB error {mae} exceeds {}",
                        a.max_mae
                    );
                    info["difference"][file] = mae.into();
                }
            }
        }
    }
    if !times.is_empty() {
        partial.sort_by(f64::total_cmp);
        info["passes"] = serde_json::to_value(Budget::measure(&times, 60.)?)?;
        info["blocking_median_ms"] = partial[partial.len() / 2].into();
        info["samples"] = partial.len().into();
    }
    if !a.check {
        fs::write(
            a.output.join("report.json"),
            serde_json::to_vec_pretty(&info)?,
        )?;
    }
    println!("{}", serde_json::to_string_pretty(&info)?);
    Ok(())
}
