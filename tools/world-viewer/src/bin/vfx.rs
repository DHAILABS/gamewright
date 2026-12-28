//! Offline spell showcase and deterministic capture.
use anyhow::{Result, ensure};
use clap::Parser;
use glam::{Vec3, vec3};
use std::path::PathBuf;
use world_viewer::{
    landscape::{Camera, Landscape, Sight},
    post::{Bloom, Settings, Tonemap},
    renderer::Renderer,
    vfx::{Effect, PRESETS, Preset},
};
#[derive(Parser)]
struct Args {
    /// Preset name or recipe JSON path
    effect: Option<String>,
    out: Option<PathBuf>,
    /// Print machine-readable preset metadata without a GPU
    #[arg(long,conflicts_with_all=["effect","out","export","catalogue"])]
    list: bool,
    /// Emit editable preset JSON to stdout without a GPU
    #[arg(long,conflicts_with_all=["out","catalogue"])]
    export: bool,
    /// Validate a built-in or custom recipe without opening a GPU
    #[arg(long, conflicts_with_all=["out","list","export","catalogue"])]
    check: bool,
    /// Load a painted decal by name (repeat for multiple images)
    #[arg(long, value_name="ID=IMAGE", conflicts_with_all=["list","export","catalogue"])]
    image: Vec<String>,
    /// Load a linear tangent normal or packed ORM map (repeat for multiple maps)
    #[arg(long, value_name="ID=IMAGE", conflicts_with_all=["list","export","catalogue"])]
    data_map: Vec<String>,
    /// Render the entire preset library and write a local HTML catalogue
    #[arg(long,conflicts_with_all=["effect","out"])]
    catalogue: Option<PathBuf>,
    /// Include short MP4 clips for moving effects (requires ffmpeg)
    #[arg(long, requires = "catalogue")]
    movies: bool,
    #[arg(long, default_value_t = 0.65)]
    time: f32,
    #[arg(long, default_value_t = 1)]
    frames: u32,
    #[arg(long, default_value_t = 30)]
    fps: u32,
    #[arg(long, default_value_t = 960)]
    width: u32,
    #[arg(long, default_value_t = 726)]
    seed: u32,
    #[arg(long)]
    low: bool,
    /// Keep physical terrain lighting on for comparisons with colour-only marks.
    #[arg(long)]
    physical_ground: bool,
}
fn load_images(specs: &[String], colour: bool) -> Result<Vec<(&str, image::RgbaImage)>> {
    specs
        .iter()
        .map(|spec| {
            let (id, path) = spec
                .split_once('=')
                .ok_or_else(|| anyhow::anyhow!("expected ID=IMAGE"))?;
            let image = if std::path::Path::new(path)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("dds"))
            {
                let bytes = std::fs::read(path)?;
                let file = world_viewer::paint::dds::Dds::parse(&bytes)?;
                ensure!(file.srgb() == colour, "wrong DDS colour space for {id}");
                // Projected decals use a shared, premultiplied array per map type.
                file.decode(0)?
            } else {
                image::open(path)?.into_rgba8()
            };
            Ok((id, image))
        })
        .collect()
}
fn main() -> Result<()> {
    let a = Args::parse();
    ensure!(
        (1..=3600).contains(&a.frames)
            && (1..=120).contains(&a.fps)
            && (128..=3840).contains(&a.width)
            && (0.0..=120.).contains(&a.time)
    );
    if a.list {
        println!("{}", serde_json::to_string_pretty(PRESETS)?);
        return Ok(());
    }
    if a.movies {
        ensure!(
            a.width % 2 == 0 && (a.width * 9 / 16) % 2 == 0,
            "movies require even dimensions"
        );
    }
    let art = load_images(&a.image, true)?;
    let data = load_images(&a.data_map, false)?;
    let [pictures, maps] = [&art, &data].map(|textures| {
        textures
            .iter()
            .map(|(id, img)| (*id, img.as_raw().as_slice(), img.width(), img.height()))
            .collect::<Vec<_>>()
    });
    let has_textures = !pictures.is_empty() || !maps.is_empty();
    let mut jobs = Vec::new();
    if let Some(dir) = &a.catalogue {
        ensure!(a.frames == 1, "catalogue expects single frames");
        std::fs::create_dir_all(dir)?;
        for p in PRESETS {
            jobs.push((
                p.name,
                Effect::preset(p.name)?,
                p.preview_time,
                dir.join(format!("{}.png", p.name)),
            ));
        }
    } else {
        let name = a
            .effect
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("expected a preset name or JSON path, see --list"))?;
        if a.export {
            print!(
                "{}",
                Preset::find(name)
                    .ok_or_else(|| anyhow::anyhow!("unknown preset {name:?}"))?
                    .json
            );
            return Ok(());
        }
        let fx = if Preset::find(name).is_some() {
            ensure!(!has_textures, "decal textures expect a custom recipe path");
            Effect::preset(name)?
        } else {
            Effect::parse_with_textures(&std::fs::read_to_string(name)?, &pictures, &maps)?
        };
        if a.check {
            println!("valid");
            return Ok(());
        }
        let out = a
            .out
            .clone()
            .ok_or_else(|| anyhow::anyhow!("expected an output file or frames directory"))?;
        if a.frames > 1 {
            std::fs::create_dir_all(&out)?;
        }
        jobs.push((name, fx, a.time, out));
    }
    let mut r = Renderer::headless()?;
    eprintln!("{} {:?}", r.info.name, r.info.backend);
    r.resize_frame(a.width, a.width * 9 / 16);
    r.enable_post(Settings {
        tonemap: Tonemap::Aces,
        bloom: Some(Bloom {
            strength: 0.21,
            ..Default::default()
        }),
        exposure: 0.64,
        vignette: 0.76,
        ..Default::default()
    });
    let vertices = [[-65., -65.], [-65., 65.], [65., 65.], [65., -65.]]
        .map(|[x, z]| [x, -0.02, z, 0.22, 0.3, 0.42, 0., x, z]);
    let surface: world_viewer::materials::Maps = [
        include_bytes!("../../../../examples/ground/rough_cobble_albedo.jpg"),
        include_bytes!("../../../../examples/ground/rough_cobble_normal.jpg"),
        include_bytes!("../../../../examples/ground/rough_cobble_arm.jpg"),
    ];
    let mut stage = Landscape::new(&r, &vertices, &[0, 1, 2, 0, 2, 3], &[surface; 6]);
    if has_textures {
        stage.decal_textures(&r, &pictures, &maps)?;
    }
    stage.night = true;
    for (name, fx, time, out) in jobs {
        stage.vfx = Default::default();
        let (recipe, extra) = fx.parts();
        let mark = recipe.layers.is_empty() && recipe.fields.is_empty() && !extra.decals.is_empty();
        stage.physical_ground = a.physical_ground
            || extra
                .decals
                .iter()
                .any(|d| d.material.orm.is_some() || d.material.orm_map.is_some());
        stage.lamp = Some((vec3(-1., 3., -2.), 6., vec3(0.21, 0.35, 0.64)));
        stage.vfx.detail = !a.low;
        let source = if recipe.layers.iter().any(|l| {
            matches!(
                l.shape,
                world_viewer::vfx::Shape::Bolt | world_viewer::vfx::Shape::Beam
            )
        }) {
            vec3(-1.4, 5., -0.7)
        } else {
            vec3(-3., 1., 0.)
        };
        stage.vfx.play(&fx, source, Vec3::ZERO, a.seed);
        let (eye, focus) = if mark {
            let radius = extra.decals[0].radius;
            stage.lamp = Some((vec3(-1., 3., -2.), 7., vec3(1.85, 1.71, 1.55)));
            (vec3(0., 2.1, 1.24) * radius, Vec3::ZERO)
        } else {
            (vec3(0., 3.46, 3.35), Vec3::Y * 0.74)
        };
        let sight = Sight {
            eye,
            forward: (focus - eye).normalize(),
        };
        let mut tick = 0;
        let mut peak = 0;
        let clip = a.movies && !mark;
        let mut movie = if clip {
            let file = out.with_extension("mp4");
            Some(
                std::process::Command::new("ffmpeg")
                    .args([
                        "-loglevel",
                        "error",
                        "-y",
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "rgba",
                        "-s",
                        &format!("{}x{}", a.width, a.width * 9 / 16),
                        "-r",
                        &a.fps.to_string(),
                        "-i",
                        "-",
                        "-an",
                        "-c:v",
                        "libx264",
                        "-crf",
                        "16",
                        "-pix_fmt",
                        "yuv420p",
                        "-movflags",
                        "+faststart",
                    ])
                    .arg(file)
                    .stdin(std::process::Stdio::piped())
                    .spawn()?,
            )
        } else {
            None
        };
        let frames = if clip { 3 * a.fps } else { a.frames };
        let poster = (time * a.fps as f32).round() as u32;
        let start = if clip { 0. } else { time };
        for i in 0..frames {
            let goal = ((start + i as f32 / a.fps as f32) * 120.).round() as u32;
            while tick < goal {
                stage.advance(1. / 120.);
                tick += 1;
                peak = peak.max(stage.vfx.stats().alive);
            }
            stage.draw(
                &r,
                None,
                Vec3::ZERO,
                Camera::Walk { sight, models: &[] },
                |_| {},
            );
            let image = r.readback()?;
            if let Some(child) = &mut movie {
                use std::io::Write;
                child.stdin.as_mut().unwrap().write_all(image.as_raw())?;
                if i != poster {
                    continue;
                }
            }
            let path = if a.frames == 1 {
                out.clone()
            } else {
                out.join(format!("{i:04}.png"))
            };
            image.save(path)?;
        }
        if let Some(mut child) = movie {
            ensure!(child.wait()?.success(), "encoding {name} failed");
        }
        println!("{name} peak={peak} {:?}", stage.vfx.stats());
    }
    if let Some(dir) = a.catalogue {
        let data = PRESETS
            .iter()
            .map(|p| serde_json::json!({"meta":p,"source":p.json,"movie":a.movies && p.group!="Decal"}))
            .collect::<Vec<_>>();
        std::fs::write(
            dir.join("catalogue.html"),
            include_str!("../vfx/catalogue.html").replace(
                "__DATA__",
                &serde_json::to_string(&data)?.replace('<', "\\u003c"),
            ),
        )?;
    }
    Ok(())
}
