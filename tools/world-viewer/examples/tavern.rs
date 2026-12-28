//! A playable host for the same character code used by headless qualification.
#[path = "../../../games/tavern/audit.rs"]
mod audit;
#[path = "../../../games/tavern/play.rs"]
mod play;
#[path = "../../../games/tavern/window.rs"]
mod window;
use anyhow::{Context, Result, ensure};
use clap::Parser;
use glam::{Mat4, Vec3, vec3};
use gw_scene::{
    camera::Shot,
    character::{Root, performer::Performer},
};
use play::{Assets, Game, Input, N, STEP, home};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use world_viewer::{
    cinema::{
        History, PipelineCache, Profiler, Scene,
        district::{Production, Runtime},
        world_effects,
    },
    materialx::Quality,
    renderer::Renderer,
    world::Transform,
};
#[derive(Clone, Parser)]
struct Options {
    #[arg(long, default_value = "captures/tavern")]
    root: PathBuf,
    #[arg(long, default_value = "captures/tavern/checks")]
    output: PathBuf,
    #[arg(long, default_value_t = 1280)]
    width: u32,
    #[arg(long, default_value_t = 720)]
    height: u32,
    #[arg(long)]
    audit: bool,
    #[arg(long)]
    frames: Option<u32>,
    #[arg(long)]
    benchmark: bool,
    /// Read back opaque rig IDs on an independent run of the benchmark.
    #[arg(long,requires="benchmark",conflicts_with_all=["record","replay","alternate","full"])]
    coverage: bool,
    #[arg(long)]
    record: bool,
    #[arg(long)]
    full: bool,
    #[arg(long, default_value_t = 0)]
    start: u32,
    #[arg(long, default_value_t = 2)]
    ticks: u32,
    #[arg(long)]
    window_test: bool,
    #[arg(long)]
    replay: Option<PathBuf>,
    #[arg(long)]
    alternate: bool,
    #[arg(long)]
    sound: bool,
}
#[derive(Default)]
struct Skin {
    joints: Vec<Mat4>,
    deltas: Vec<Vec3>,
    tick: u64,
}
struct Stage {
    world: Runtime,
    scene: Scene,
    history: History,
    performers: Vec<Performer>,
    skin: Vec<Skin>,
    size: [u32; 2],
    lod_height: u32,
    submitted: Instant,
    pending: bool,
    coverage: bool,
    wait_ms: f64,
    pass_ms: [f64; 7],
    game: Game,
    assets: Assets,
    last: u64,
    cut: u32,
}
impl Stage {
    fn load(r: &mut Renderer, o: &Options, assets: Assets) -> Result<Self> {
        let size = [o.width, o.height];
        r.resize_frame(size[0], size[1]);
        let world = Production::load(&o.root.join("production.json"))?;
        let hooks = world_effects(include_str!("../../../games/tavern/hart.wgsl"));
        let mut plan = world
            .recipe
            .compile_with_effects(
                if o.full {
                    Quality::Full
                } else {
                    Quality::Economy
                },
                &hooks,
            )?
            .0;
        if !o.full {
            plan.scale = 0.58;
            plan.compact_history = true;
        }
        plan.omit_debug_mirror();
        let scene = Scene::new(r, &mut PipelineCache::default(), &plan, &o.root)?;
        Ok(Self {
            world,
            scene,
            history: History::default(),
            size,
            submitted: Instant::now(),
            pending: false,
            coverage: o.coverage,
            wait_ms: 0.,
            pass_ms: [0.; 7],
            lod_height: if o.full { size[1] } else { size[1] / 3 },
            performers: vec![Performer::default(); N],
            skin: (0..N).map(|_| Skin::default()).collect(),
            game: Game::default(),
            assets,
            last: 0,
            cut: 0,
        })
    }
    fn step(&mut self, key: Input) -> Result<()> {
        self.game.step(&self.assets, key)
    }
    fn restore(&mut self, data: &[u8]) -> Result<()> {
        let (saved, people): (Game, Vec<Performer>) = serde_json::from_slice(data)?;
        ensure!(
            saved.roots.len() == N
                && people.len() == N
                && saved.jobs.residents.len() == N
                && saved.holder < 2
                && (0..N as u32).all(|i| saved.jobs.residents.contains_key(&i))
                && saved
                    .talk
                    .line()
                    .is_none_or(|i| (i as usize) < self.assets.lines.len()),
            "incompatible save"
        );
        self.game = saved;
        self.performers = people;
        self.last = self.game.tick;
        self.history = History::default();
        self.cut = 0;
        self.skin = (0..N).map(|_| Skin::default()).collect();
        Ok(())
    }
    fn place(&mut self, name: &str, t: Root) -> Result<()> {
        let h = self.world.graph.handle(name).context("missing object")?;
        self.world
            .graph
            .set_local(
                h,
                "mesh",
                Transform {
                    position: t.at,
                    yaw_deg: t.yaw.to_degrees(),
                    ..Default::default()
                },
            )
            .map_err(anyhow::Error::msg)
    }
    fn render(
        &mut self,
        r: &Renderer,
        target: Option<&wgpu::Texture>,
        prof: Option<&mut Profiler>,
    ) -> Result<f64> {
        let g = &self.game;
        let tick = g.tick;
        let camera = g.camera;
        let cut = g.cut;
        let reset = cut != self.cut || tick < self.last;
        self.cut = cut;
        let elapsed = tick.saturating_sub(self.last);
        self.world.advance(elapsed as u32, None, self.size)?;
        self.last = tick;
        let f = &mut self.world.frame;
        f.view = Mat4::look_at_lh(camera.eye, camera.target, Vec3::Y);
        f.projection = Mat4::perspective_lh(
            camera.fov.to_radians(),
            self.size[0] as f32 / self.size[1] as f32,
            0.032,
            65.,
        );
        f.time = tick as f32 * STEP;
        f.environment.toward_sun = vec3(-0.3, 0.65, 0.8).normalize();
        f.light_view_projection = Mat4::orthographic_lh(-10., 10., -6., 6., 0.01, 55.)
            * Mat4::look_at_lh(f.environment.toward_sun * 19., Vec3::ZERO, Vec3::Y);
        f.environment.sky = vec3(0.057, 0.123, 0.218);
        f.environment.sunlight = vec3(0.21, 0.36, 0.52);
        f.environment.exposure_ev = 0.06;
        f.environment.fog_density = 0.013;
        f.environment.bloom = 0.21;
        f.environment.vignette = 0.55;
        f.environment.shutter_seconds = 0.005;
        if self.coverage {
            f.environment.view = world_viewer::cinema::View::RigIds;
        }
        f.aperture = 0.001;
        for i in 0..N {
            self.place(&format!("guest{i}"), self.game.roots[i])?;
        }
        self.place(
            "door",
            Root {
                at: vec3(-0.94, 0., 5.66),
                yaw: self.game.door * 1.52,
            },
        )?;
        self.place(
            "chair",
            Root {
                at: home(7).at + Vec3::Z * if self.game.chair { 1.08 } else { 0. },
                yaw: home(7).yaw,
            },
        )?;
        self.place(
            "lute",
            Root {
                at: home(3).world(vec3(0., 1.1, 0.245)),
                yaw: home(3).yaw,
            },
        )?;
        self.place(
            "cup",
            Root {
                at: self.game.mug.at - Vec3::Y * 0.10,
                yaw: 0.,
            },
        )?;
        let mut packet = self.world.packet(self.lod_height, None, 0)?;
        for (i, skin) in self.skin.iter_mut().enumerate() {
            let distance = camera.eye.distance(self.game.roots[i].at);
            let period = if i < 6 || distance < 4. {
                1
            } else if distance < 8. {
                3
            } else {
                6
            };
            if reset || skin.joints.is_empty() || tick.saturating_sub(skin.tick) >= period {
                let delta = tick.saturating_sub(skin.tick).clamp(1, 6);
                let pose =
                    self.game
                        .solve(&self.assets, &mut self.performers, i, delta as f32 / 60.)?;
                let actor = &self.assets.rigs[i % 6];
                let deltas = if distance < 3.5 || i < 3 {
                    actor
                        .rig
                        .expression(&pose, &actor.deltas)
                        .context("face shape mismatch")?
                } else {
                    vec![]
                };
                let old = !reset && !skin.joints.is_empty();
                packet.morphed_pose(
                    &format!("guest{i}/mesh"),
                    &pose.bones,
                    old.then_some(skin.joints.as_slice()),
                    &deltas,
                    (old && deltas.len() == skin.deltas.len()).then_some(skin.deltas.as_slice()),
                )?;
                skin.tick = tick;
                skin.joints = pose.bones;
                skin.deltas = deltas;
            } else {
                packet.morphed_pose(
                    &format!("guest{i}/mesh"),
                    &skin.joints,
                    None,
                    &skin.deltas,
                    None,
                )?;
            }
        }
        self.scene.place_world(&packet)?;
        let data = self
            .history
            .encode(&self.world.frame, cut.into(), self.size);
        let mut enc = r.device().create_command_encoder(&Default::default());
        self.scene.encode(
            r.queue(),
            &mut enc,
            r.color_target(),
            &data,
            prof.as_ref().map(|p| p.query()),
        );
        if let Some(p) = &prof {
            p.resolve(&mut enc);
        }
        if let Some(dst) = target {
            r.present_frame(&mut enc, dst);
        }
        let commands = enc.finish();
        // Let CPU preparation overlap the preceding GPU frame. Collect its
        // query before reusing the staging buffer. Only one submission can
        // be outstanding. The caller drains the last query at end of stream.
        let wait = Instant::now();
        let gpu = if let Some(p) = prof {
            let ms = if self.pending {
                let sample = p.finish(r.device())?;
                self.pass_ms = sample.ms;
                sample.total()
            } else {
                0.
            };
            self.pending = true;
            ms
        } else {
            0.
        };
        self.wait_ms = wait.elapsed().as_secs_f64() * 1e3;
        r.queue().submit([commands]);
        self.submitted = Instant::now();
        Ok(gpu)
    }
}
fn main() -> Result<()> {
    let opts = Options::parse();
    ensure!(
        opts.width >= 128 && opts.height >= 72 && (1..=6).contains(&opts.ticks),
        "bad capture settings"
    );
    let assets = Assets::load(&opts.root)?;
    fs::create_dir_all(&opts.output)?;
    if opts.audit {
        return audit::run(&opts.output, &opts.root, &assets);
    }
    if opts.frames.is_some() {
        return capture(&opts, assets);
    }
    window::run(opts, assets)
}

fn capture(opts: &Options, assets: Assets) -> Result<()> {
    let mut renderer = Renderer::headless()?;
    let mut s = Stage::load(&mut renderer, opts, assets)?;
    let mut profile = Profiler::new(renderer.device(), renderer.queue());
    let mut stats: Vec<[f64; 3]> = vec![];
    let n = opts.frames.unwrap();
    let mut camera_samples = vec![];
    let mut counts = vec![];
    let mut passes = vec![];
    let inputs: Option<Vec<Input>> = opts
        .replay
        .as_ref()
        .map(|path| -> Result<_> { Ok(serde_json::from_slice(&fs::read(path)?)?) })
        .transpose()?;
    ensure!(
        inputs
            .as_ref()
            .is_none_or(|v| v.len() >= (n as usize + opts.start as usize) * opts.ticks as usize),
        "incomplete input recording"
    );
    let mut audio = if opts.sound {
        let sounds = window::Sounds::load(&opts.root, s.assets.lines.len())?;
        let mut mixer = gw_audio::Mixer::default();
        sounds.begin(&mut mixer);
        Some((
            sounds,
            mixer,
            std::io::BufWriter::new(fs::File::create(opts.output.join("audio.pcm"))?),
        ))
    } else {
        None
    };
    let mut previous = Instant::now();
    for k in 0..n + opts.start {
        let start = Instant::now();
        for _ in 0..opts.ticks {
            let t = s.game.tick;
            let key = inputs.as_ref().map(|v| v[t as usize]).unwrap_or(Input {
                talk: t == 40,
                choice: (t == 232).then_some(false),
                serve: t == 352,
                drop: t == 488,
                door: t == 12,
                chair: t == 987,
                ..Default::default()
            });
            let old = s.game.talk.generation;
            s.step(key)?;
            if let Some((sounds, mixer, file)) = audio.as_mut() {
                use std::io::Write;
                sounds.update(mixer, &s.game, old, key.drop);
                let mut samples = [[0i16; 2]; 800];
                mixer.render(&mut samples);
                if k >= opts.start {
                    file.write_all(bytemuck::cast_slice(&samples))?;
                }
            }
        }
        if k < opts.start {
            continue;
        }
        let t = s.game.tick as f32 * STEP;
        let (eye, target, fov, cut) = if inputs.is_some() {
            let shot = s.game.camera;
            (shot.eye, shot.target, shot.fov, s.game.cut)
        } else if opts.alternate {
            let i = if t < 5. {
                0
            } else if t < 8. {
                1
            } else if t < 11. {
                2
            } else if t < 15. {
                3
            } else {
                4
            };
            let a = t * 0.23;
            let focus = s.game.roots[i].at + Vec3::Y * (if i == 2 { 1.43 } else { 1.07 });
            let eye = if t < 8. {
                vec3(1.12, 1.97, -1.45 + 0.44 * a.cos())
            } else if i == 4 {
                focus + vec3(-1.08 + 0.28 * (a * 2.).sin(), 0.74, -1.49)
            } else {
                focus + vec3(1.9 * a.cos(), 0.46, 1.94 * a.sin())
            };
            (
                eye,
                if t < 8. { vec3(0., 1.37, -1.62) } else { focus },
                60.,
                10 + i as u32,
            )
        } else if opts.benchmark {
            (
                vec3(0.41 * (t * 0.3).sin(), 3.91 + 0.055 * (t * 0.4).sin(), 5.55),
                vec3(0., 0.45, 1.58),
                124.,
                2,
            )
        } else if t < 2. {
            (
                vec3(0.13, 1.72, 5.28 - t * 0.82),
                vec3(0., 1.55, -2.),
                67.,
                2,
            )
        } else if t < 5. {
            (
                vec3(0.70 - 0.06 * (t - 2.), 1.66, -1.09),
                vec3(0., 1.57, -2.),
                39.,
                3,
            )
        } else if t < 8. {
            (vec3(-1.41, 1.54, -1.42), vec3(0., 1.19, -1.52), 47., 4)
        } else if t < 11. {
            (vec3(0.42, 1.81, 1.28), vec3(1.25, 1.94, -0.29), 38., 5)
        } else if t < 15. {
            (vec3(-1.96, 1.53, 1.34), vec3(-2.12, 1.34, -0.26), 43., 6)
        } else {
            (
                s.game.roots[4].at + vec3(1.12, 1.18, 1.44),
                s.game.roots[4].at + Vec3::Y * 0.94,
                56.,
                7,
            )
        };
        // Camera rails also have to respect live characters. Pull inward
        // along the same viewing axis when someone crosses the lens.
        let mut eye = eye;
        if inputs.is_none() && !opts.benchmark && s.game.camera_inside(&s.assets, eye, None) {
            let delta = eye - target;
            eye = (1..60)
                .rev()
                .map(|j| target + delta * (j as f32 / 60.))
                .find(|&p| !s.game.camera_inside(&s.assets, p, None))
                .context("blocked camera rail")?;
        }
        ensure!(
            !s.game.camera_inside(&s.assets, eye, None),
            "camera intersects actor at frame {k}"
        );
        s.game.camera = Shot { eye, target, fov };
        s.game.cut = cut;
        let gpu = s.render(&renderer, None, profile.as_mut())?;
        if let Some(prev) = stats.last_mut() {
            prev[1] = gpu;
            passes.push(s.pass_ms);
        }
        stats.push([
            s.submitted.duration_since(previous).as_secs_f64() * 1e3,
            0.,
            s.submitted.duration_since(start).as_secs_f64() * 1e3 - s.wait_ms,
        ]);
        previous = s.submitted;
        let vp = s.world.frame.projection * s.world.frame.view;
        let visible = s
            .game
            .roots
            .iter()
            .enumerate()
            .filter(|(i, root)| {
                let mid = root.world(s.assets.rigs[i % 6].rig.pivots[1]);
                let p = vp.project_point3(mid);
                p.x.abs() < 1. && p.y.abs() < 1. && (0.0..=1.).contains(&p.z)
            })
            .count();
        camera_samples.push((
            s.game.tick,
            eye,
            target,
            visible,
            s.game.deliveries,
            s.skin
                .iter()
                .map(|sk| sk.joints[33].w_axis.truncate())
                .collect::<Vec<_>>(),
        ));
        if opts.coverage
            || opts.record
            || k == opts.start
            || k + 1 == opts.start + n
            || (!opts.benchmark && k % 30 == 0)
        {
            let image = renderer.readback()?;
            if opts.coverage {
                let mut labels = std::collections::HashMap::<[u8; 3], u32>::with_capacity(N);
                for pixel in image.pixels() {
                    let [r, g, b, _] = pixel.0;
                    if r | g | b != 0 {
                        *labels.entry([r, g, b]).or_default() += 1;
                    }
                }
                ensure!(labels.len() <= N, "invalid diagnostic render");
                let mut sorted = labels.into_iter().collect::<Vec<_>>();
                sorted.sort_unstable();
                counts.push(sorted);
            }
            if opts.record {
                use std::io::Write;
                std::io::stdout().lock().write_all(image.as_raw())?;
            }
            if k == opts.start
                || k + 1 == opts.start + n
                || (!opts.coverage && k % if inputs.is_some() { 900 } else { 30 } == 0)
            {
                image.save(opts.output.join(format!("frame-{k:04}.png")))?;
            }
        }
    }
    if opts.coverage {
        fs::write(
            opts.output.join("coverage.json"),
            serde_json::to_vec(&counts)?,
        )?;
    }
    if let Some((_, _, file)) = audio.as_mut() {
        use std::io::Write;
        file.flush()?;
    }
    if let (Some(p), Some(last)) = (profile.as_mut(), stats.last_mut()) {
        let sample = p.finish(renderer.device())?;
        last[1] = sample.total();
        passes.push(sample.ms);
    }
    fs::write(
        opts.output.join("camera.trace"),
        serde_json::to_vec(&camera_samples)?,
    )?;
    fs::write(
        opts.output.join("passes.json"),
        serde_json::to_vec(&passes)?,
    )?;
    fs::write(opts.output.join("timing.json"), serde_json::to_vec(&stats)?)?;
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let peak = status
        .lines()
        .find(|line| line.starts_with("VmHWM:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<usize>().ok());
    fs::write(
        opts.output.join("device.json"),
        serde_json::to_vec(
            &serde_json::json!({"adapter":renderer.info.name,"peak_kib":peak,"output":s.size,"profiled":profile.is_some()}),
        )?,
    )?;
    eprintln!("{} rendered frames, deliveries {}", n, s.game.deliveries);
    Ok(())
}
