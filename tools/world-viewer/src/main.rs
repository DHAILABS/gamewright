use world_viewer::{renderer, scene, timing};

use anyhow::{Context, Result};
use clap::Parser;
use glam::{Quat, Vec3};
use renderer::{Display, SIZE};
use scene::{Camera, Capture, Counts, Key, Stream};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    io::{BufWriter, Write},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};
use timing::Frame;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

#[derive(Parser)]
#[command(about = "Play back a captured scene")]
struct Options {
    /// Directory containing scene.json and its sidecars.
    #[arg(long)]
    scene: PathBuf,
    /// Play the recorded route once after loading. Omit for free flight.
    #[arg(long)]
    replay: bool,
    /// Render the first fully loaded camera pose without opening a window.
    #[arg(long, conflicts_with = "replay")]
    offscreen: bool,
    /// Write metrics.json and screenshot.png here.
    #[arg(long)]
    output: PathBuf,
}

fn fly(camera: &mut Camera, keys: &HashSet<KeyCode>, dt: f32) {
    use KeyCode::*;
    let axis = |plus, minus| (keys.contains(&plus) as i32 - keys.contains(&minus) as i32) as f32;
    let turn = dt * 1.5;
    camera.rotation = (Quat::from_rotation_y(axis(ArrowLeft, ArrowRight) * turn)
        * camera.rotation
        * Quat::from_rotation_x(axis(ArrowUp, ArrowDown) * turn))
    .normalize();
    let local = Vec3::new(axis(KeyD, KeyA), 0., axis(KeyS, KeyW));
    let movement = camera.rotation * local + Vec3::Y * axis(KeyE, KeyQ);
    let speed = if keys.contains(&ShiftLeft) { 36. } else { 6. };
    camera.eye += movement.normalize_or_zero() * speed * dt;
}

struct Run {
    window: Arc<Window>,
    display: Display,
    stream: Stream,
    counts: Counts,
    route: Vec<Key>,
    camera: Camera,
    keys: HashSet<KeyCode>,
    started: Instant,
    last_present: Instant,
    last_input: Instant,
    ready: Option<Instant>,
    route_start: Option<Instant>,
    first_ground_ms: Option<f64>,
    frames: Vec<Frame>,
}

fn ms(start: Instant, end: Instant) -> f64 {
    end.duration_since(start).as_secs_f64() * 1000.
}

impl Run {
    fn open(event_loop: &ActiveEventLoop, options: &Options) -> Result<Self> {
        let started = Instant::now();
        let capture = Capture::open(&options.scene)?;
        let attrs = Window::default_attributes()
            .with_title("Gamewright scene viewer")
            .with_inner_size(PhysicalSize::new(1440, 900))
            .with_resizable(false);
        let window = Arc::new(event_loop.create_window(attrs)?);
        let display = pollster::block_on(Display::new(window.clone()))?;
        let (route, counts, stream) = capture.start();
        let camera = Camera::sample(&route, 0.);
        let now = Instant::now();
        window.request_redraw();
        Ok(Self {
            window,
            display,
            stream,
            counts,
            camera,
            route,
            keys: HashSet::new(),
            started,
            last_present: now,
            last_input: now,
            ready: None,
            route_start: None,
            first_ground_ms: None,
            frames: vec![],
        })
    }

    fn duration(&self) -> f64 {
        self.route.last().unwrap().t - self.route[0].t
    }

    fn frame(&mut self, replay: bool) -> Result<bool> {
        self.display.renderer.collect(&mut self.frames, false);
        let acquire = Instant::now();
        let Some(target) = self.display.acquire()? else {
            return Ok(false);
        };
        let begin = Instant::now();
        let loading = self.ready.is_none();
        let elapsed = if loading {
            0.
        } else {
            begin
                .duration_since(*self.route_start.get_or_insert(begin))
                .as_secs_f64()
        };
        let route_s = if replay {
            elapsed.min(self.duration())
        } else {
            elapsed
        };
        if replay {
            self.camera = Camera::sample(&self.route, route_s);
        } else {
            fly(
                &mut self.camera,
                &self.keys,
                begin.duration_since(self.last_input).as_secs_f32().min(0.1),
            );
            self.last_input = begin;
        }
        let (visible, submitted) = self.display.renderer.render(
            &target.texture,
            self.camera,
            &self.stream,
            self.counts.instances,
            self.frames.len(),
        )?;
        // On Wayland pre_present_notify schedules a throttled frame callback.
        if self.display.config.present_mode == wgpu::PresentMode::Fifo {
            self.window.pre_present_notify();
        }
        target.present();
        let end = Instant::now();
        if visible.terrain {
            self.first_ground_ms.get_or_insert(ms(self.started, end));
        }
        let loaded_instances = self.display.renderer.world.loaded;
        self.frames.push(Frame {
            loading,
            route_s,
            wall_ms: ms(self.last_present, end),
            cpu_submit_ms: ms(begin, submitted),
            acquire_ms: ms(acquire, begin),
            gpu_ms: None,
            loaded_instances,
            visible,
        });
        self.last_present = end;
        if loading && loaded_instances == self.counts.instances {
            // Keep outstanding copies and queued cold draws out of the replay.
            self.display.renderer.collect(&mut self.frames, true);
            self.last_present = Instant::now();
            self.ready = Some(self.last_present);
        }
        Ok(replay && !loading && route_s >= self.duration())
    }

    fn save(&mut self, options: &Options, finished: bool) -> Result<()> {
        self.display.renderer.collect(&mut self.frames, true);
        let r = &self.display.renderer;
        let info = &r.info;
        let report = json!({
            "version": 1, "replay": options.replay, "replay_completed": finished,
            "debug_assertions": cfg!(debug_assertions),
            "adapter": info.name, "device_type": format!("{:?}", info.device_type),
            "driver": info.driver, "driver_info": info.driver_info, "backend": format!("{:?}",info.backend),
            "present_mode": format!("{:?}",self.display.config.present_mode),
            "window_px": [self.display.config.width,self.display.config.height], "offscreen_px": [SIZE.width,SIZE.height],
            "timestamp_queries": r.timer.is_some(), "peak_rss_kib": timing::peak_rss_kib(),
            "scene": self.counts, "camera_keys": self.route.len(), "first_key_s": self.route[0].t,
            "route_duration_s": self.duration(), "screenshot_elapsed_s": self.frames.last().map(|f| f.route_s),
            "first_terrain_draw_ms": self.first_ground_ms,
            "ready_ms": self.ready.map(|end| ms(self.started,end)),
            "loaded_instances": r.world.loaded, "loaded_kinds": r.world.kinds,
            "allocated_meshes": r.world.mesh_count(), "uploaded_bytes": r.world.bytes,
            "frame_count": self.frames.len(), "loading": timing::summary(&self.frames,true),
            "steady": timing::summary(&self.frames,false),
        });
        let mut file = BufWriter::new(fs::File::create(options.output.join("metrics.json"))?);
        // Keep the frame array out of the JSON value tree on long runs.
        #[derive(serde::Serialize)]
        struct Report<'a> {
            #[serde(flatten)]
            header: serde_json::Value,
            frames: &'a [Frame],
        }
        serde_json::to_writer(
            &mut file,
            &Report {
                header: report,
                frames: &self.frames,
            },
        )?;
        file.flush()?;
        if !self.frames.is_empty() {
            r.readback()?.save(options.output.join("screenshot.png"))?;
        }
        Ok(())
    }
}

struct App {
    options: Options,
    run: Option<Run>,
    error: Option<anyhow::Error>,
}

enum Action {
    Continue,
    Close,
    RouteComplete,
}

impl App {
    fn handle(&mut self, event: WindowEvent) -> Result<Action> {
        let Some(run) = self.run.as_mut() else {
            return Ok(Action::Continue);
        };
        match event {
            WindowEvent::CloseRequested => return Ok(Action::Close),
            WindowEvent::Resized(size) => run.display.resize(size)?,
            WindowEvent::Focused(false) => run.keys.clear(),
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    if event.state == ElementState::Pressed {
                        if key == KeyCode::Escape {
                            return Ok(Action::Close);
                        }
                        run.keys.insert(key);
                    } else {
                        run.keys.remove(&key);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if run.frame(self.options.replay)? {
                    return Ok(Action::RouteComplete);
                }
                run.window.request_redraw();
            }
            _ => {}
        }
        Ok(Action::Continue)
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.run.is_none() {
            match Run::open(event_loop, &self.options) {
                Ok(run) => self.run = Some(run),
                Err(e) => {
                    self.error = Some(e);
                    event_loop.exit();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match self.handle(event) {
            Ok(Action::Continue) => {}
            Ok(action) => {
                let finished = matches!(action, Action::RouteComplete);
                if let Some(mut run) = self.run.take() {
                    self.error = run.save(&self.options, finished).err();
                }
                event_loop.exit();
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }
}

fn main() -> Result<()> {
    let options = Options::parse();
    fs::create_dir_all(&options.output).context("create output directory")?;
    if options.offscreen {
        let (image, visible) = renderer::offscreen(Capture::open(&options.scene)?, 0.)?;
        image.save(options.output.join("screenshot.png"))?;
        fs::write(
            options.output.join("metrics.json"),
            serde_json::to_vec_pretty(&json!({
                "offscreen": true, "visible": visible
            }))?,
        )?;
        return Ok(());
    }
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        options,
        run: None,
        error: None,
    };
    event_loop.run_app(&mut app)?;
    if let Some(e) = app.error {
        return Err(e);
    }
    Ok(())
}
