//! The Second Moon. Ordinary world playback plus a skinned performance track.
use anyhow::{Result, ensure};
use clap::Parser;
use glam::{Mat4, Vec3, vec3};
use std::{fs, io::Write, path::PathBuf};
use world_viewer::{
    cinema::{History, PipelineCache, Scene, district::Production, world_effects},
    materialx::Quality,
    renderer::Renderer,
};

#[derive(Parser)]
struct Options {
    #[arg(long, default_value = "captures/tower")]
    root: PathBuf,
    #[arg(long, default_value_t = 960)]
    width: u32,
    #[arg(long, default_value_t = 540)]
    height: u32,
    #[arg(long, value_delimiter = ',')]
    shots: Vec<f32>,
    #[arg(long)]
    film: bool,
    #[arg(long, default_value = "full")]
    quality: Quality,
}
const ROW: usize = 96 * 16 + 8;
fn ease(t: f32, a: f32, b: f32) -> f32 {
    let x = ((t - a) / (b - a)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}
fn main() -> Result<()> {
    let a = Options::parse();
    let mut game = Production::load(&a.root.join("production.json"))?;
    let fx = world_effects(include_str!("../../../games/tower/tower.wgsl"));
    let (plan, report) = game.recipe.compile_with_effects(a.quality, &fx)?;
    ensure!(
        report.maps[1].0 == "grain.png",
        "unexpected texture order {:?}",
        report.maps
    );
    let stream = fs::read(a.root.join("motion.bin"))?;
    let frames = stream
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect::<Vec<_>>();
    ensure!(
        frames.len() == 841 * ROW && frames.iter().all(|x| x.is_finite()),
        "invalid pose stream"
    );
    let mut r = Renderer::headless()?;
    r.resize_frame(a.width, a.height);
    let mut scene = Scene::new(&r, &mut PipelineCache::default(), &plan, &game.root)?;
    let mut history = History::default();
    let mut stdout = std::io::stdout().lock();
    let mut mix = gw_audio::Mixer::default();
    mix.play(gw_audio::Bus::Music, &game.sounds["room"], 1.);
    let chamber = gw_audio::acoustics::Room {
        size: [5.8, 4.35, 5.8],
        walls: gw_audio::acoustics::STONE,
        floor: gw_audio::acoustics::WOOD,
        ceiling: gw_audio::acoustics::DRAPE,
    };
    let mut audio = if a.film {
        Some(fs::File::create(a.root.join("mix.pcm"))?)
    } else {
        None
    };
    let mut cut = 0;
    let mut previous = String::new();
    let mut last = 0;
    let start = std::time::Instant::now();
    for (idx, row) in frames.chunks_exact(ROW).take(840).enumerate() {
        let snap = a.shots.iter().any(|s| (*s * 30.).round() as usize == idx);
        if !a.film && !snap {
            continue;
        }
        let cues = game.advance((idx - last) as u32 * 2, None, [a.width, a.height])?;
        if let Some(track) = &mut audio {
            let inv = game.frame.view.inverse();
            let listener = inv.w_axis.truncate().to_array();
            mix.listen(
                gw_audio::Listener {
                    position: listener,
                    right: inv.x_axis.truncate().to_array(),
                },
                std::time::Duration::from_millis(37),
            );
            for (_, cue) in cues {
                let p = game
                    .graph
                    .find(cue.target())
                    .unwrap()
                    .world()
                    .position
                    .to_array();
                let path =
                    gw_audio::acoustics::propagate(&[chamber], &[], (0, p), (0, listener), &[]);
                game.play_cue(&mut mix, &cue, path)?;
            }
            let mut pcm = [[0i16; 2]; 1600];
            mix.render(&mut pcm);
            track.write_all(bytemuck::cast_slice(&pcm))?;
        }
        last = idx;
        let name = game.cursor.current().0;
        if previous != name {
            previous = name.into();
            cut += 1;
        }
        let f = &mut game.frame;
        let t = f.time;
        for (i, m) in f.joints.iter_mut().enumerate() {
            *m = Mat4::from_cols_slice(&row[16 * i..]);
        }
        let aux = &row[1536..];
        let point = Vec3::from_slice(aux);
        let moth = Vec3::from_slice(&aux[4..]);
        let burst = aux[7];
        f.actor = if t < 21. { point } else { moth };
        f.parameters = [aux[3], burst, 0., 0.];
        f.aperture = match name {
            "reading" => 0.006,
            "ink" | "seal" | "page" => 0.004,
            "vigil" => 0.008,
            _ => 0.007,
        };
        let e = &mut f.environment;
        e.toward_sun = vec3(-0.48, 0.61, -1.).normalize();
        e.sky = vec3(0.067, 0.094, 0.134);
        e.sunlight = vec3(0.46, 0.751, 1.23);
        e.exposure_ev = if name == "spire" { -0.16 } else { -0.82 };
        e.bloom = 0.31;
        e.vignette = 0.62;
        e.shutter_seconds = 0.008;
        e.fog_density = 0.038;
        e.fog_falloff = 0.18;
        e.contact_length = 0.093;
        let center = vec3(0., 1.45, 0.58);
        f.light_view_projection = Mat4::orthographic_lh(-2.2, 2.2, -2.2, 2.2, 0.015, 10.)
            * Mat4::look_at_lh(center + e.toward_sun * 3., center, Vec3::Y);
        let packet = game.packet(a.height, None, usize::from(idx % 10 == 0 || snap))?;
        let f = &mut game.frame;
        for lamp in &mut f.lamps {
            if lamp[7] <= 0. {
                continue;
            }
            if lamp[0] > 0.5 {
                lamp[7] = 0.45;
            }
            if (lamp[0] + 0.164).abs() < 0.001 {
                let light = if t < 21. {
                    point.lerp(vec3(-0.164, 1.441, 0.801), burst) + Vec3::Y * 0.058
                } else {
                    moth
                };
                lamp[..3].copy_from_slice(&light.to_array());
                lamp[3] = 0.061;
                let pulse = ease(t, 3.94, 4.3) * (1. - ease(t, 13.45, 15.)) * (0.32 + 0.72 * burst)
                    + ease(t, 24.55, 25.48) * 0.51;
                lamp[4..7].copy_from_slice(&(pulse * vec3(0.11, 2.81, 4.08)).to_array());
            } else if lamp[4] > 3. {
                lamp[7] = 0.91 + 0.08 * (t * 12.43 + lamp[0] * 3.).sin() + 0.041 * (t * 5.5).cos();
            }
        }
        let data = history.encode(f, cut, [a.width, a.height]);
        scene.place_world(&packet)?;
        let mut enc = r.device().create_command_encoder(&Default::default());
        scene.encode(r.queue(), &mut enc, r.color_target(), &data, None);
        r.queue().submit([enc.finish()]);
        let image = r.readback()?;
        if snap {
            image.save(a.root.join(format!("take-{idx:04}.png")))?;
        }
        if a.film {
            stdout.write_all(image.as_raw())?;
        }
        if idx % 120 == 0 {
            eprintln!("frame {idx} in {:?}", start.elapsed())
        }
    }
    Ok(())
}
