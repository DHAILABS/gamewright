//! Native, deterministic capture of the same game loop as the WebGPU build.
#[path = "../../../games/solstice/src/lib.rs"]
mod game;
use anyhow::{Result, ensure};
use clap::Parser;
use game::{Game, mesh};
use std::{io::Write, path::PathBuf};
use wgpu::{self as w, util::DeviceExt};
use world_viewer::{
    materialx::{Domain, Library, Quality},
    renderer::{COLOR, Renderer},
};

#[derive(Parser)]
struct Options {
    #[arg(long, default_value_t = 1280)]
    width: u32,
    #[arg(long, default_value_t = 720)]
    height: u32,
    #[arg(long, default_value_t = 30)]
    fps: u32,
    #[arg(long, default_value = "full")]
    quality: Quality,
    /// Output folder for selected stills, compiled shaders and the route log.
    #[arg(long)]
    dest: PathBuf,
    #[arg(long, value_delimiter = ',')]
    shots: Vec<f32>,
    /// Stream tightly packed RGBA8 frames to stdout.
    #[arg(long)]
    film: bool,
    /// Turn to view the entrance from the garden after crossing.
    #[arg(long)]
    look_back: bool,
    /// Save the procedurally generated flowering grove as an interchange .splat.
    #[arg(long)]
    export_grove: Option<PathBuf>,
}
const HDR: w::TextureFormat = w::TextureFormat::Rgba16Float;
const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;
struct Pass(w::RenderPipeline, w::BindGroup);
impl Pass {
    fn draw<'a>(&'a self, pass: &mut w::RenderPass<'a>, mesh: Option<&'a w::Buffer>, count: u32) {
        pass.set_pipeline(&self.0);
        pass.set_bind_group(0, &self.1, &[]);
        if let Some(data) = mesh {
            pass.set_vertex_buffer(0, data.slice(..));
        }
        pass.draw(0..count, 0..1);
    }
}
fn attachment(v: &w::TextureView) -> w::RenderPassColorAttachment<'_> {
    w::RenderPassColorAttachment {
        view: v,
        resolve_target: None,
        ops: w::Operations {
            load: w::LoadOp::Clear(w::Color::TRANSPARENT),
            store: w::StoreOp::Store,
        },
    }
}
fn z_attachment(v: &w::TextureView) -> w::RenderPassDepthStencilAttachment<'_> {
    w::RenderPassDepthStencilAttachment {
        view: v,
        depth_ops: Some(w::Operations {
            load: w::LoadOp::Clear(1.),
            store: w::StoreOp::Store,
        }),
        stencil_ops: None,
    }
}
pub fn assemble(quality: Quality) -> Result<String> {
    use Domain::*;
    let docs: serde_json::Value =
        serde_json::from_str(include_str!("../../../games/solstice/graphs.json"))?;
    let items = [
        ("sway", Vertex),
        ("wave", Vertex),
        ("soil", Surface),
        ("ward", Surface),
        ("patina", Surface),
        ("seal", Surface),
        ("ember", Particle),
        ("mist", Volume),
        ("grade", Post),
    ];
    let docs = items.map(|(name, _)| docs[name].to_string());
    let entries = items
        .iter()
        .zip(docs.iter())
        .map(|(&(key, stage), s)| (key, stage, s.as_str()))
        .collect::<Vec<_>>();
    Library::default().link(
        &entries,
        quality,
        &format!(
            "{}\n{}",
            include_str!("../../../games/solstice/world.wgsl"),
            world_viewer::splats::SHADER
        ),
    )
}
fn main() -> Result<()> {
    let opt = Options::parse();
    ensure!(opt.fps > 0 && 60 % opt.fps == 0, "fps must divide 60");
    std::fs::create_dir_all(&opt.dest)?;
    let src = assemble(opt.quality)?;
    std::fs::write(opt.dest.join("world.wgsl"), &src)?;
    let mut r = Renderer::headless()?;
    r.resize_frame(opt.width, opt.height);
    let d = r.device();
    let shader = d.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("Solstice"),
        source: w::ShaderSource::Wgsl(src.into()),
    });
    let buf = |v: &[f32], usage| {
        d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(v),
            usage,
        })
    };
    let texture = |format, size| {
        d.create_texture(&w::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
    };
    let shadow = texture(
        DEPTH,
        w::Extent3d {
            width: 2048,
            height: 2048,
            depth_or_array_layers: 1,
        },
    );
    let scene = texture(HDR, r.extent());
    let depth = texture(DEPTH, r.extent());
    let water = texture(HDR, r.extent());
    let remote = texture(HDR, r.extent());
    let remote_depth = texture(DEPTH, r.extent());
    let sampler = d.create_sampler(&w::SamplerDescriptor {
        mag_filter: w::FilterMode::Linear,
        min_filter: w::FilterMode::Linear,
        ..Default::default()
    });
    let mut game = Game::default();
    let aspect = opt.width as f32 / opt.height as f32;
    let uni = buf(
        &game.uniform(true, aspect),
        w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
    );
    let resources = [
        uni.as_entire_binding(),
        w::BindingResource::TextureView(&shadow),
        w::BindingResource::Sampler(&sampler),
        w::BindingResource::TextureView(&scene),
        w::BindingResource::TextureView(&depth),
        w::BindingResource::TextureView(&water),
        w::BindingResource::TextureView(&remote),
        w::BindingResource::TextureView(&remote_depth),
    ];
    let make = |vs: &str, fs: &str, bind: &[usize]| {
        let arrays = [w::VertexBufferLayout {
            array_stride: 40,
            step_mode: w::VertexStepMode::Vertex,
            attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32],
        }];
        let additive = w::BlendComponent {
            src_factor: w::BlendFactor::One,
            dst_factor: w::BlendFactor::One,
            operation: w::BlendOperation::Add,
        };
        let targets = [Some(w::ColorTargetState {
            format: if fs == "finish" { COLOR } else { HDR },
            blend: (fs == "fx").then_some(w::BlendState {
                color: additive,
                alpha: additive,
            }),
            write_mask: w::ColorWrites::ALL,
        })];
        let empty = [Some(w::ColorTargetState {
            format: HDR,
            blend: None,
            write_mask: w::ColorWrites::empty(),
        })];
        let pipeline = d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some(fs),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some(vs),
                buffers: if matches!(vs, "full" | "flakes") {
                    &[]
                } else {
                    &arrays
                },
                compilation_options: Default::default(),
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some(fs),
                targets: if vs == "shadow" {
                    &[]
                } else if fs == "cast_shadow" {
                    &empty
                } else {
                    &targets
                },
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: matches!(
                fs,
                "horizon" | "paint" | "cast_shadow" | "garden_fs" | "garden_sky"
            )
            .then_some(w::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: matches!(fs, "cast_shadow" | "garden_fs"),
                depth_compare: if fs == "paint" {
                    w::CompareFunction::Equal
                } else {
                    w::CompareFunction::LessEqual
                },
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let entries = bind
            .iter()
            .map(|&i| w::BindGroupEntry {
                binding: i as u32,
                resource: resources[i].clone(),
            })
            .collect::<Vec<_>>();
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some(fs),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Pass(pipeline, group)
    };
    let sun = make("shadow", "cast_shadow", &[0]);
    let prepass = make("solid", "cast_shadow", &[0]);
    let sky = make("full", "horizon", &[0]);
    let solids = make("solid", "paint", &[0, 1]);
    let pool = make("sea", "water", &[0, 1, 2, 3, 4]);
    let fx = make("flakes", "fx", &[0, 4]);
    let post = make("full", "finish", &[0, 1, 2, 3, 4, 5, 6, 7]);
    let distant = make("garden_vs", "garden_fs", &[0]);
    let remote_actor = make("traveler_vs", "garden_fs", &[0]);
    let sunset = make("full", "garden_sky", &[0]);
    let garden = mesh::Garden::new();
    if let Some(path) = &opt.export_grove {
        std::fs::write(
            path,
            world_viewer::splats::to_splat(&garden.blossoms).map_err(anyhow::Error::msg)?,
        )?;
    }
    let bridge = buf(&garden.scenery.0, w::BufferUsages::VERTEX);
    let mut flowers = world_viewer::splats::Projected::default();
    let mut blossoms = world_viewer::splats::SplatPass::new(d, HDR, Some(DEPTH));
    let city = buf(&mesh::valley().0, w::BufferUsages::VERTEX);
    let plane = buf(&mesh::lake().0, w::BufferUsages::VERTEX);
    let body = buf(
        &mesh::traveler(&game).0,
        w::BufferUsages::VERTEX | w::BufferUsages::COPY_DST,
    );
    let timed = d.features().contains(w::Features::TIMESTAMP_QUERY);
    let queries = timed.then(|| {
        d.create_query_set(&w::QuerySetDescriptor {
            label: None,
            ty: w::QueryType::Timestamp,
            count: 10,
        })
    });
    let stamps = |i: u32| {
        queries
            .as_ref()
            .map(|query_set| w::RenderPassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: Some(i * 2),
                end_of_pass_write_index: Some(i * 2 + 1),
            })
    };
    let staging = |usage| {
        d.create_buffer(&w::BufferDescriptor {
            label: None,
            size: 80,
            usage,
            mapped_at_creation: false,
        })
    };
    let resolve = staging(w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC);
    let times = staging(w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST);
    let mut stats = Vec::new();
    let mut stdout = std::io::stdout().lock();
    let shots = opt
        .shots
        .iter()
        .map(|x| (x * 60.).round() as u32)
        .collect::<Vec<_>>();
    let started = std::time::Instant::now();
    let mut frames = 0;
    for tick in 0..(game::DURATION * 60.) as u32 {
        let keep = shots.contains(&tick);
        let record = opt.film && tick % (60 / opt.fps) == 0;
        if keep || record {
            let reverse = opt.look_back && game.finished >= 0.;
            let yaw = game.yaw;
            if reverse {
                game.yaw = std::f32::consts::PI;
            }
            let data = game.uniform(!reverse, aspect);
            r.queue().write_buffer(&uni, 0, bytemuck::cast_slice(&data));
            r.queue()
                .write_buffer(&body, 0, bytemuck::cast_slice(&mesh::traveler(&game).0));
            game.yaw = yaw;
            let mut enc = d.create_command_encoder(&Default::default());
            let visible = game.age(3) > 0.;
            if visible {
                Game::project(
                    &data,
                    &garden.blossoms,
                    [opt.width, opt.height],
                    &mut flowers,
                );
                blossoms.upload(d, r.queue(), &flowers);
                let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                    label: Some("Portal exit"),
                    timestamp_writes: stamps(4),
                    color_attachments: &[Some(attachment(&remote))],
                    depth_stencil_attachment: Some(z_attachment(&remote_depth)),
                    ..Default::default()
                });
                distant.draw(&mut pass, Some(&bridge), (bridge.size() / 40) as u32);
                remote_actor.draw(&mut pass, Some(&body), (body.size() / 40) as u32);
                sunset.draw(&mut pass, None, 3);
                blossoms.draw(&mut pass);
            }
            for (i, z, depth_view) in [(0, &sun, &shadow), (1, &solids, &depth)] {
                let targets = [Some(attachment(&scene))];
                let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                    label: None,
                    color_attachments: if i == 0 { &[] } else { &targets },
                    depth_stencil_attachment: Some(z_attachment(depth_view)),
                    timestamp_writes: stamps(i),
                    occlusion_query_set: None,
                });
                if i == 1 {
                    for buffer in [&city, &body] {
                        prepass.draw(&mut pass, Some(buffer), (buffer.size() / 40) as u32);
                    }
                }
                for buffer in [&city, &body] {
                    z.draw(&mut pass, Some(buffer), (buffer.size() / 40) as u32);
                }
                if i == 1 {
                    sky.draw(&mut pass, None, 3);
                }
            }
            {
                let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                    color_attachments: &[Some(attachment(&water))],
                    timestamp_writes: stamps(2),
                    ..Default::default()
                });
                pool.draw(&mut pass, Some(&plane), (plane.size() / 40) as u32);
                fx.draw(&mut pass, None, 4900 * 6);
            }
            {
                let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                    color_attachments: &[Some(attachment(r.color_target()))],
                    timestamp_writes: stamps(3),
                    ..Default::default()
                });
                post.draw(&mut pass, None, 3);
            }
            if let Some(q) = &queries {
                let count = if visible { 10 } else { 8 };
                enc.resolve_query_set(q, 0..count, &resolve, 0);
                enc.copy_buffer_to_buffer(&resolve, 0, &times, 0, u64::from(count) * 8);
            }
            r.queue().submit([enc.finish()]);
            let frame = r.readback()?;
            if keep {
                frame.save(opt.dest.join(format!("frame-{tick:04}.png")))?;
            }
            if record {
                stdout.write_all(frame.as_raw())?;
            }
            if timed {
                let (tx, rx) = std::sync::mpsc::channel();
                times.slice(..).map_async(w::MapMode::Read, move |v| {
                    let _ = tx.send(v);
                });
                d.poll(w::Maintain::Wait);
                rx.recv()??;
                let mut row = bytemuck::cast_slice::<u8, u64>(&times.slice(..).get_mapped_range())
                    .chunks_exact(2)
                    .map(|p| {
                        p[1].saturating_sub(p[0]) as f64
                            * r.queue().get_timestamp_period() as f64
                            * 1.0e-6
                    })
                    .collect::<Vec<_>>();
                if !visible {
                    row[4] = 0.;
                }
                times.unmap();
                stats.push(row);
            }
            frames += 1;
            if frames % 120 == 0 {
                eprintln!(
                    "{frames} frames in {:0.1}s",
                    started.elapsed().as_secs_f32()
                );
            }
        }
        game.step(game.guide());
    }
    ensure!(game.finished > 0., "route unfinished");
    let log = serde_json::json!({"seconds":game::DURATION,"finish":game.finished,"events":game.events,"frames":frames,"grove_splats":garden.blossoms.len(),"garden_triangles":bridge.size()/120,"triangles":(city.size()+body.size()+plane.size())/120,"passes":["shadows","surfaces","water_particles","post","garden_and_splats"],"gpu_ms":stats});
    std::fs::write(
        opt.dest.join("route.json"),
        serde_json::to_vec_pretty(&log)?,
    )?;
    eprintln!(
        "{} frames in {:0.2}s, finished at {:0.2}s",
        frames,
        started.elapsed().as_secs_f32(),
        game.finished
    );
    Ok(())
}
