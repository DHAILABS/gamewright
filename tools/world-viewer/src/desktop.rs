//! Window, scripted camera export and synchronized benchmarking shared by samples.
use crate::{drive::{Drive, Facts}, host::{DeviceEvent, WindowEvent}};
pub mod architecture;
pub mod bvh;
pub mod cloud;
pub mod effects;
pub mod level;
use crate::widgets::field::Edit;
mod controls;
mod play;
pub use play::{Game, Retention, Timeline, capture_game, check_game, play};
mod prepared;
pub use controls::{Button, Controls, Event, Phase};
pub mod touch;
use crate::renderer::{Display, FrameKind, Renderer, splash::Splash};
use anyhow::Result;
use clap::Parser;
pub use prepared::run_prepared;
use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};
#[derive(Debug, Copy, Clone, clap::ValueEnum, PartialEq)]
pub enum Quality {
    Low,
    High,
}
#[derive(Parser)]
struct Options {
    #[arg(long, value_enum, default_value = "high")]
    quality: Quality,
    /// Adapt resolution and expensive effects during live play only.
    #[arg(long, value_parser = clap::value_parser!(u32).range(15..=240))]
    target_fps: Option<u32>,
    /// Disable adaptive quality even on games that request a frame budget.
    #[arg(long, conflicts_with = "target_fps")]
    fixed_quality: bool,
    #[arg(long)]
    record: Option<PathBuf>,
    #[arg(long)]
    benchmark: bool,
    #[arg(long)]
    trace: Option<PathBuf>,
    #[arg(long)]
    exercise: bool,
    /// Present three frames on a hidden desktop surface and exit.
    #[arg(long,conflicts_with_all=["exercise","benchmark","record","trace"])]
    smoke_window: bool,
    /// Capture live fixed-tick input for --check on exit.
    #[arg(long,conflicts_with_all=["exercise","benchmark","record","trace"])]
    save_input: Option<PathBuf>,
    #[arg(long,default_value_t=180,value_parser=clap::value_parser!(u32).range(1..))]
    frames: u32,
    #[arg(long,default_value_t=24,value_parser=clap::value_parser!(u32).range(1..=240))]
    fps: u32,
    #[arg(long, default_value_t = 0)]
    start: u32,
}
#[derive(Clone)]
pub struct Input {
    pub controls: Controls,
    pub time: f32,
    pub dt: f32,
    pub scripted: bool,
    keys: HashSet<KeyCode>,
    pub edits: Vec<Edit>,
    pub touches: touch::Touches,
}
impl Input {
    /// Fixed-clock input for a repeatable integration run.
    pub fn replay(time: f32, dt: f32) -> Self {
        Self {
            time,
            dt,
            scripted: true,
            controls: Default::default(),
            keys: HashSet::new(),
            edits: Vec::new(),
            touches: Default::default(),
        }
    }

    pub fn down(&self, key: KeyCode) -> bool {
        self.keys.contains(&key)
    }
    pub fn axis(&self, positive: KeyCode, negative: KeyCode) -> f32 {
        self.down(positive) as i32 as f32 - self.down(negative) as i32 as f32
    }
}
/// A live desktop demo loads and warms on a worker. Override
/// [`Demo::load_with_progress`] to name steps or count work. The shell
/// animates even during a single long operation. Scripted runs call `load`.
pub trait Demo: Sized {
    fn default_fps() -> Option<u32> {
        None
    }
    const NAME: &'static str;
    fn load(r: &mut Renderer, quality: Quality) -> Result<Self>;
    fn load_with_progress(r: &mut Renderer, quality: Quality, _progress: &crate::waiting::Progress) -> Result<Self> {
        Self::load(r, quality)
    }
    /// Opt a rare, expensive interactive frame (e.g. a manual level reload)
    /// into running offscreen on the preparation worker.
    fn background_frame(&self, _input: &Input) -> bool {
        false
    }
    fn record_input(&mut self) -> Result<()> {
        anyhow::bail!("input capture requires a fixed-step Game")
    }
    fn finish(&mut self, _path: &std::path::Path) -> Result<()> {
        Ok(())
    }
    fn finished(&self) -> bool {
        false
    }
    fn editing(&self) -> bool {
        false
    }
    fn prewarm(&mut self, _r: &mut Renderer) -> Result<()> {
        Ok(())
    }
    fn trace_detail(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()>;
}
fn prepare(r: &mut Renderer, q: Quality) {
    let (w, h) = match q {
        Quality::Low => (640, 400),
        Quality::High => (1280, 800),
    };
    let (w, h) = std::env::var("GW_RECORD_SIZE").ok().and_then(|v| {
        let (a, b) = v.split_once('x')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    }).unwrap_or((w, h));
    r.resize_frame(w, h);
}
struct Live<D> {
    opening: Option<Splash>,
    win: Arc<Window>,
    display: Display,
    demo: D,
    last: Instant,
}
struct DemoFacts<'a, D>(&'a D);
impl<D: Demo> Facts for DemoFacts<'_, D> {
    fn facts(&self) -> serde_json::Value { self.0.trace_detail() }
}

struct App<D> {
    drive: Drive,
    hidden: bool,
    occluded: bool,
    live: Option<Live<D>>,
    input: Input,
    q: Quality,
    error: Option<anyhow::Error>,
    smoke: bool,
    target_fps: Option<u32>,
    save: Option<PathBuf>,
}
impl<D: Demo> Live<D> {
    fn size(&self) -> winit::dpi::PhysicalSize<u32> {
        let size = self.win.inner_size();
        if size.width == 0 || size.height == 0 {
            winit::dpi::PhysicalSize::new(self.display.config.width, self.display.config.height)
        } else { size }
    }

    /// One frame of the opening page. The game starts from rest after it.
    fn open(&mut self, skip: bool) -> Result<()> {
        let Some(page) = &mut self.opening else { return Ok(()); };
        let mut done = skip;
        if !skip && let Some(frame) = self.display.acquire()? {
            done = !page.draw(&self.display.renderer, &frame.texture);
            if !done {
                self.win.pre_present_notify();
                frame.present();
            }
        }
        if done { self.opening = None; }
        self.last = Instant::now();
        self.win.request_redraw();
        Ok(())
    }

    fn draw(&mut self, input: &mut Input, drive: &mut Drive, hidden: bool) -> Result<bool> {
        let now = Instant::now();
        let elapsed = (now - self.last).as_secs_f32();
        input.dt = elapsed.min(0.1);
        input.time += input.dt;
        self.last = now;
        let frame = if hidden { None } else { self.display.acquire()? };
        let presented = frame.is_some();
        if presented || drive.enabled() {
            self.display.renderer.adapt_frame_time(elapsed);
            self.demo.frame(&mut self.display.renderer, input, frame.as_ref().map(|f| &f.texture))?;
            input.finish_tick();
            self.win.set_ime_allowed(self.demo.editing());
            if let Some(frame) = frame {
                self.win.pre_present_notify();
                frame.present();
            }
            if drive.enabled() { drive.after_frame(&self.display.renderer, self.size()); }
        }
        if !drive.enabled() { self.win.request_redraw(); }
        Ok(presented)
    }
}
impl<D: Demo> App<D> {
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(mut live) = self.live.take() {
            if let Some(path) = &self.save
                && let Err(e) = live.demo.finish(path)
            {
                self.error = Some(e)
            }
            live.display.renderer.device().poll(wgpu::Maintain::Wait);
        }
    }
    fn device_event(&mut self, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event {
            self.input.controls.raw_motion += glam::vec2(x as f32, y as f32);
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, event: WindowEvent) {
        let Some(l) = self.live.as_mut() else {
            return;
        };
        if let Err(e) = self.input.device(&event, l.size()) {
            self.error = Some(e);
            el.exit();
            return;
        }
        if l.opening.is_some() {
            let skip = match &event {
                WindowEvent::KeyboardInput { event, .. } => event.state.is_pressed(),
                WindowEvent::MouseInput { state, .. } => state.is_pressed(),
                WindowEvent::Touch(t) => t.phase == winit::event::TouchPhase::Started,
                _ => false,
            };
            if skip || matches!(event, WindowEvent::RedrawRequested) {
                if let Err(e) = l.open(skip) {
                    self.error = Some(e);
                    el.exit();
                }
                self.input.finish_tick();
                return;
            }
        }
        let result = match event {
            WindowEvent::CloseRequested => {
                el.exit();
                Ok(())
            }
            WindowEvent::Focused(false) => {
                self.input.keys.clear();
                self.input.edits.clear();
                if l.demo.editing() {
                    self.input.edits.push(Edit::Cancel);
                }
                self.input.touches.clear();
                Ok(())
            }
            WindowEvent::Touch(t) => {
                let size = l.win.inner_size();
                let at = glam::vec2(
                    (t.location.x / size.width.max(1) as f64) as f32,
                    (t.location.y / size.height.max(1) as f64) as f32,
                );
                self.input.touches.update(t.id, t.phase, at, t.force);
                Ok(())
            }
            WindowEvent::Ime(ime) if l.demo.editing() => {
                if self.input.edits.len() < 256 {
                    match ime {
                        winit::event::Ime::Commit(s) => self.input.edits.push(Edit::Insert(s)),
                        winit::event::Ime::Preedit(s, _) => self.input.edits.push(Edit::Preedit(s)),
                        _ => {}
                    }
                }
                Ok(())
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let editing = l.demo.editing();
                if editing && self.input.edits.len() < 256 {
                    use KeyCode::*;
                    let shift = self.input.down(ShiftLeft) || self.input.down(ShiftRight);
                    let command = [ControlLeft, ControlRight, SuperLeft, SuperRight]
                        .iter()
                        .any(|k| self.input.down(*k));
                    if let Some(op) = Edit::key(&event, shift, command) {
                        self.input.edits.push(op)
                    }
                }
                if let PhysicalKey::Code(k) = event.physical_key {
                    if k == KeyCode::Escape && event.state.is_pressed() && !editing {
                        el.exit();
                    }
                    if let Err(e) = self.input.key(k, event.state.is_pressed()) {
                        self.error = Some(e);
                        el.exit();
                        return;
                    }
                }
                Ok(())
            }
            WindowEvent::Resized(s) => l.display.resize(s),
            WindowEvent::RedrawRequested => {
                let hidden = self.drive.enabled() && (self.hidden || self.occluded
                    || l.win.is_minimized() == Some(true) || l.win.inner_size().width == 0
                    || l.win.inner_size().height == 0);
                l.draw(&mut self.input, &mut self.drive, hidden).map(|_| ())
            }
            _ => Ok(()),
        };
        if l.demo.finished() {
            el.exit();
        }
        if let Err(e) = result {
            self.error = Some(e);
            el.exit();
        }
    }
}
pub fn run<D: Demo + Send + 'static>() -> Result<()> {
    run_with::<D>(Options::parse(), |_| Ok(()))
}
/// As `run`, for a program that takes its own leading arguments. The first
/// item is the program name, as in `std::env::args`.
pub fn run_args<D: Demo + Send + 'static>(args: impl IntoIterator<Item = String>) -> Result<()> {
    run_with::<D>(Options::try_parse_from(args)?, |_| Ok(()))
}
fn run_with<D: Demo + Send + 'static>(opt: Options, service: impl FnMut(gamewright::loading::Status) -> Result<()>) -> Result<()> {
    crate::diagnostics::install_from_env(D::NAME, env!("CARGO_PKG_VERSION"))?;
    use std::io::Write;
    let mut log = opt.trace.as_ref().map(std::fs::File::create).transpose()?;
    let mut input = Input {
        controls: Default::default(),
        keys: HashSet::new(),
        edits: Vec::new(),
        touches: Default::default(),
        time: 0.,
        dt: 1. / opt.fps as f32,
        scripted: opt.record.is_some() || opt.benchmark || opt.exercise || log.is_some(),
    };
    if !input.scripted {
        anyhow::ensure!(
            !opt.save_input.as_ref().is_some_and(|p| p.exists()),
            "recording already exists"
        );
        input.scripted = opt.smoke_window;
        let drive = Drive::from_env()?;
        let app = App::<D> {
            hidden: drive.enabled() && std::env::var_os("GW_DRIVE_HIDDEN").is_some_and(|v| v == "1"),
            drive,
            occluded: false,
            live: None,
            input,
            q: opt.quality,
            error: None,
            smoke: opt.smoke_window,
            target_fps: if opt.fixed_quality {
                None
            } else {
                opt.target_fps.or_else(D::default_fps)
            },
            save: opt.save_input,
        };
        return prepared::launch(app, service);
    }
    input.scripted = !opt.exercise;
    let mut r = Renderer::headless()?;
    r.set_frame_kind(if opt.record.is_some() { FrameKind::Record }
        else if opt.benchmark { FrameKind::Benchmark }
        else if opt.exercise { FrameKind::Exercise }
        else { FrameKind::Trace });
    let gpu_timing = log.is_some()
        && std::env::var("GW_GPU_TRACE").as_deref() != Ok("0")
        && r.enable_capture_timing();
    if let Some(file) = &mut log {
        writeln!(
            file,
            "{}",
            serde_json::json!({
                "sample": D::NAME, "adapter": r.info.name, "driver": r.info.driver_info,
                "device_type": format!("{:?}", r.info.device_type),
                "backend": format!("{:?}", r.info.backend),
                "exercise": opt.exercise, "gpu_timing": gpu_timing
            })
        )?;
    }
    prepare(&mut r, opt.quality);
    let mut game = D::load(&mut r, opt.quality)?;
    if let Some(path) = &opt.record {
        std::fs::create_dir_all(path)?;
    }
    let mut costs = vec![];
    let mut cold = 0.;
    for i in 0..opt.frames {
        let index = opt
            .start
            .checked_add(i)
            .ok_or_else(|| anyhow::anyhow!("frame overflow"))?;
        input.time = index as f32 / opt.fps as f32;
        if opt.exercise {
            use KeyCode::*;
            input.feed(Event::Cancel)?;
            input.key(
                [KeyW, ArrowRight, KeyA, KeyS, Digit2, Space, KeyE, Digit3]
                    [(index as usize * 4 / opt.fps as usize) % 8],
                true,
            )?;
        }
        let begin = Instant::now();
        game.frame(&mut r, &input, None)?;
        input.finish_tick();
        let submit_ms = 1000. * begin.elapsed().as_secs_f64();
        let gpu = r.finish_capture();
        let elapsed = 1000. * begin.elapsed().as_secs_f64();
        if let Some(file) = &mut log {
            let mut detail = game.trace_detail();
            if let (Some(g), Some(fields)) = (&gpu, detail.as_object_mut()) {
                for (key, value) in [("visibility",g.visibility_ms),("terrain",g.terrain_ms),("models",g.models_ms),("water",g.water_ms),
                    ("shadow",g.shadow_ms),("cascades",g.cascades_ms),("local_shadows",g.local_shadows_ms),("post",g.post_ms)] {
                    fields.insert(format!("gpu_{key}_ms"), serde_json::json!(value));
                }
            }
            writeln!(
                file,
                "{}",
                serde_json::json!({"frame":index,"ms":elapsed,"submit_ms":submit_ms,"wait_ms":elapsed-submit_ms,"gpu":gpu,"detail":detail,"peak_rss_kib":crate::timing::peak_rss_kib()})
            )?;
        }
        if i == 0 {
            cold = elapsed;
        }
        if i > 0 || opt.frames == 1 {
            costs.push(elapsed);
        }
        if let Some(path) = &opt.record {
            r.readback()?.save(path.join(format!("{index:05}.png")))?;
        }
    }
    costs.sort_by(f64::total_cmp);
    let sample = |percent: usize| costs[((costs.len() - 1) * percent + 50) / 100];
    println!(
        "{}",
        serde_json::json!({
            "sample": D::NAME, "gpu": r.info.name, "driver": r.info.driver_info,
            "device_type": format!("{:?}", r.info.device_type),
            "backend": format!("{:?}", r.info.backend), "gpu_timing": gpu_timing,
            "peak_rss_kib": crate::timing::peak_rss_kib(), "quality": format!("{:?}", opt.quality),
            "frames": opt.frames, "fps": opt.fps, "start": opt.start, "cold_ms": cold,
            "median_ms": sample(50), "p95_ms": sample(95), "p99_ms": sample(99), "max_ms": sample(100)
        })
    );
    Ok(())
}

pub fn maps() -> Result<[[Vec<u8>; 3]; 6]> {
    let encode = |f: &dyn std::ops::Fn(u32, u32) -> [u8; 4]| -> Result<Vec<u8>> {
        let mut bytes = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_fn(512, 512, |x, y| image::Rgba(f(x, y)))
            .write_to(&mut bytes, image::ImageFormat::Png)?;
        Ok(bytes.into_inner())
    };
    let noise = |x: u32, y: u32| {
        let v = x.wrapping_mul(1735613) ^ y.wrapping_mul(2143127);
        (v.wrapping_mul(25634851) >> 26) as i16 - 32
    };
    let normal = encode(&|x, y| {
        [
            (128 + noise(x, y)) as u8,
            (128 + noise(y, x)) as u8,
            252,
            255,
        ]
    })?;
    let packed = encode(&|x, y| [(218 + noise(x, y)) as u8, 202, 0, 255])?;
    let mut result = vec![];
    for rgb in [
        [94, 108, 54],
        [124, 124, 75],
        [144, 128, 93],
        [74, 80, 63],
        [116, 113, 107],
        [140, 105, 67],
    ] {
        let color = encode(&|x, y| {
            let shade = noise(x, y) + noise(x / 12, y / 12) / 3 + noise(x / 4, y / 4) / 2;
            let [r, g, b] = rgb.map(|v: i16| (v + shade).clamp(1, 255) as u8);
            [r, g, b, 255]
        })?;
        result.push([color, normal.clone(), packed.clone()]);
    }
    Ok(result.try_into().unwrap())
}
