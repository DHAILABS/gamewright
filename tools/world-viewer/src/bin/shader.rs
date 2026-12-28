//! MaterialX tools for agents and human authors.
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use std::{fs, path::PathBuf};
use world_viewer::{
    materialx::{
        Graph, PORTS,
        studio::{Shape, Studio},
    },
    renderer::Renderer,
};

#[derive(Parser)]
#[command(about = "Inspect, compile or render a Gamewright MaterialX graph")]
struct Args {
    #[command(subcommand)]
    cmd: Cmd,
    /// Preview a particular node instead of the material.
    #[arg(long, global = true)]
    output: Option<String>,
    #[arg(long, global = true, default_value = "full")]
    quality: world_viewer::materialx::Quality,
}
#[derive(Subcommand)]
enum Cmd {
    /// Print machine-readable node signatures.
    Nodes,
    /// Replay raw frame uniforms for both quality tiers and report GPU timings as JSON.
    Profile {
        file: PathBuf,
        #[arg(long)]
        frames: PathBuf,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 720)]
        height: u32,
        #[arg(long, default_value_t = 60.0)]
        fps: f64,
    },
    /// Inspect all materials and look assignments, or emit one graph as package-relative JSON.
    Import {
        #[arg(long)]
        root: PathBuf,
        file: PathBuf,
        #[arg(long)]
        material: Option<String>,
    },
    /// Validate a shared material package, report its resource costs and optionally write the reflected WebGPU plan.
    Package {
        file: PathBuf,
        #[arg(long)]
        plan: Option<PathBuf>,
        /// Pack indexed geometry, both WebGPU plans and shared RGBA8 maps into one file.
        #[arg(long)]
        web: Option<PathBuf>,
        /// Compile native pipelines, warm the in-memory cache and report build time.
        #[arg(long)]
        gpu: bool,
        #[arg(long, requires = "gpu")]
        cache: Option<PathBuf>,
    },
    Validate {
        file: PathBuf,
    },
    Inspect {
        file: PathBuf,
    },
    /// Write canonical MaterialX XML to stdout.
    Export {
        file: PathBuf,
    },
    /// Apply a JSON merge patch from a file or stdin (-), validate and print MaterialX.
    Edit {
        file: PathBuf,
        changes: PathBuf,
    },
    /// Print the validated WGSL material function and helper library.
    Compile {
        file: PathBuf,
    },
    /// Bake base color with alpha, normal, packed occlusion/roughness/metallic and emission.
    Bake {
        file: PathBuf,
        #[arg(long)]
        dest: PathBuf,
        #[arg(long, default_value_t = 1024)]
        size: u32,
        #[arg(long, default_value_t = 0.)]
        time: f32,
        #[arg(long)]
        set: Vec<String>,
    },
    /// Save a PNG or a sequence of numbered frames into a directory.
    Preview {
        file: PathBuf,
        #[arg(short, long = "save")]
        save: PathBuf,
        #[arg(long, default_value = "sphere")]
        shape: Shape,
        #[arg(long, default_value_t = 960)]
        width: u32,
        #[arg(long, default_value_t = 960)]
        height: u32,
        #[arg(long, default_value_t = 0.)]
        time: f32,
        #[arg(long, default_value_t = 0.)]
        angle: f32,
        #[arg(long, default_value_t = 1.)]
        zoom: f32,
        #[arg(long, default_value_t = 1)]
        frames: u32,
        #[arg(long, default_value_t = 30.)]
        fps: f32,
        #[arg(long, default_value_t = 1.)]
        turns: f32,
        #[arg(long)]
        set: Vec<String>,
    },
}
fn main() -> Result<()> {
    let args = Args::parse();
    let file = match &args.cmd {
        Cmd::Profile {
            file,
            frames,
            width,
            height,
            fps,
        } => {
            use world_viewer::cinema::{PipelineCache, Recipe, benchmark};
            let recipe = Recipe::load(file)?;
            let root = file.parent().context("package root")?;
            ensure!(
                fs::metadata(frames)?.len() <= 256 << 20,
                "limit recordings to 256 MiB"
            );
            let bytes = fs::read(frames)?;
            ensure!(bytes.len() % 4 == 0, "trailing bytes in frame stream");
            let floats = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| f32::from_le_bytes(*v))
                .collect::<Vec<_>>();
            let mut r = Renderer::headless()?;
            let limit = r.device().limits().max_texture_dimension_2d.min(4096);
            ensure!(
                (8..=limit).contains(width) && (8..=limit).contains(height),
                "invalid profile dimensions"
            );
            r.resize_frame(*width, *height);
            let mut cache = PipelineCache::persistent(r.device());
            let result = benchmark(&r, &mut cache, &recipe, root, &floats, *fps)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }
        Cmd::Import {
            root,
            file,
            material,
        } => {
            let doc = world_viewer::materialx::Document::load(root, file)?;
            let reports = doc.inspect(args.quality)?;
            if let Some(id) = material {
                println!(
                    "{}",
                    serde_json::to_string_pretty(doc.graphs.get(id).context("unknown material")?)?
                );
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({"materials":reports,"assignments":doc.assignments})
                    )?
                );
            }
            return Ok(());
        }
        Cmd::Package {
            file,
            plan,
            web,
            gpu,
            cache,
        } => {
            use world_viewer::cinema::{PipelineCache, Recipe};
            let recipe = Recipe::load(file)?;
            let (linked, report) = recipe.compile(args.quality)?;
            let mut info = serde_json::to_value(&report)?;
            let root = file.parent().context("package root")?;
            let textures = report.textures(root)?;
            info["texture_bytes"] = textures.into();
            if let Some(out) = web {
                ensure!(
                    out != file && plan.as_ref() != Some(out),
                    "choose a separate WebGPU destination"
                );
                let bytes = recipe.web_bundle(root)?;
                info["web_bytes"] = bytes.len().into();
                fs::write(out, bytes)?;
            }
            if *gpu {
                let r = Renderer::headless()?;
                let pipelines = PipelineCache::persistent(r.device());
                let start = std::time::Instant::now();
                pipelines.prewarm(r.device(), &linked)?;
                let cold = start.elapsed().as_secs_f64() * 1000.;
                pipelines.prewarm(r.device(), &linked)?;
                let saved = cache
                    .as_ref()
                    .map(|dir| pipelines.save(dir, &r.info))
                    .transpose()?
                    .flatten();
                info["gpu"] = serde_json::json!({"adapter":r.info.name,"driver":r.info.driver,"backend":format!("{:?}",r.info.backend),
                    "first_build_ms":cold,"cache_hits":pipelines.hits_and_misses().0,"saved":saved});
            }
            if let Some(out) = plan {
                ensure!(out != file, "choose a separate destination");
                fs::write(out, serde_json::to_vec(&linked)?)?;
            }
            println!("{}", serde_json::to_string_pretty(&info)?);
            return Ok(());
        }
        Cmd::Nodes => {
            print!("{PORTS}");
            return Ok(());
        }
        Cmd::Validate { file }
        | Cmd::Inspect { file }
        | Cmd::Export { file }
        | Cmd::Compile { file }
        | Cmd::Bake { file, .. }
        | Cmd::Preview { file, .. }
        | Cmd::Edit { file, .. } => file,
    };
    let g = Graph::parse(&fs::read_to_string(file).context("read material")?)?;
    let mat = g.compile_quality(args.output.as_deref(), args.quality)?;
    match &args.cmd {
        Cmd::Validate { .. } => println!("OK · {} nodes · {}", mat.report.nodes, file.display()),
        Cmd::Inspect { .. } => println!("{}", serde_json::to_string_pretty(&mat.report)?),
        Cmd::Export { .. } => print!("{}", g.to_mtlx()?),
        Cmd::Edit { changes, .. } => {
            use std::io::Read;
            let patch = if changes.as_os_str() == "-" {
                let mut s = String::new();
                std::io::stdin()
                    .take(1024 * 1024 + 1)
                    .read_to_string(&mut s)?;
                s
            } else {
                fs::read_to_string(changes)?
            };
            print!("{}", g.edited(&patch)?.to_mtlx()?);
        }
        Cmd::Compile { .. } => print!("{}", mat.source()),
        Cmd::Nodes | Cmd::Profile { .. } | Cmd::Import { .. } | Cmd::Package { .. } => {
            unreachable!()
        }
        Cmd::Bake {
            dest,
            size,
            time,
            set,
            ..
        } => {
            ensure!((1..=2520).contains(size), "invalid bake size");
            let mut params = mat.defaults();
            for arg in set {
                let (k, v) = arg.split_once('=').context("--set NAME=NUMBER")?;
                mat.set(&mut params, k, v.parse()?)?;
            }
            let mut r = Renderer::headless()?;
            r.resize_frame(*size, *size);
            let studio = Studio::new(&r, &mat, file.canonicalize()?.parent().unwrap())?;
            studio.bake(&r, dest, *time, params)?;
        }
        Cmd::Preview {
            save,
            shape,
            width,
            height,
            time,
            angle,
            zoom,
            frames,
            fps,
            turns,
            set,
            ..
        } => {
            ensure!(
                (1..=4032).contains(width) && (1..=2520).contains(height),
                "preview size outside 1..4032 × 1..2520"
            );
            ensure!(
                (1..=3600).contains(frames) && *fps > 0. && fps.is_finite(),
                "invalid sequence"
            );
            let mut params = mat.defaults();
            for arg in set {
                let (k, v) = arg.split_once('=').context("--set NAME=NUMBER")?;
                mat.set(&mut params, k, v.parse()?)?;
            }
            let mut r = Renderer::headless()?;
            r.resize_frame(*width, *height);
            let studio = Studio::new(&r, &mat, file.canonicalize()?.parent().unwrap())?;
            if *frames > 1 {
                fs::create_dir_all(save)?;
            }
            for i in 0..*frames {
                let turn =
                    angle.to_radians() + std::f32::consts::TAU * turns * i as f32 / *frames as f32;
                let image =
                    studio.render(&r, *shape, time + i as f32 / fps, turn, *zoom, params)?;
                image.save(if *frames == 1 {
                    save.clone()
                } else {
                    save.join(format!("{i:04}.png"))
                })?;
            }
        }
    }
    Ok(())
}
