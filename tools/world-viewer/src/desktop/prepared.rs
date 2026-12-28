//! The event loop owns the window. During setup the worker owns the display.
use crate::waiting::{Job, Progress};
use super::*;
use gamewright::loading::{Preparation, Status};
use std::time::Duration;
use winit::event_loop::ControlFlow;
enum Pending<D> {
    Opening(Preparation<Result<Display>>),
    Loading(Job<D>),
}
struct Boot<D, F> {
    app: App<D>,
    pending: Option<(Arc<Window>, Pending<D>)>,
    service: F,
    start: Instant,
    status: Arc<std::sync::Mutex<Status>>,
    started: bool,
    next: Instant,
}
impl<D: Demo + Send + 'static, F: FnMut(Status) -> Result<()>> Boot<D, F> {
    fn begin(&mut self, event: &ActiveEventLoop) -> Result<()> {
        let w = Arc::new(
            event.create_window(
                Window::default_attributes()
                    .with_title(&format!("{} · Loading", D::NAME))
                    .with_visible(!self.app.smoke && !self.app.hidden)
                    .with_inner_size(winit::dpi::LogicalSize::new(1120, 700)),
            )?,
        );
        *self.status.lock().unwrap() = Status { phase: "Display", percent: 0 };
        let window = w.clone();
        let open = Preparation::spawn(move |_| pollster::block_on(Display::synced(window)))?;
        self.pending = Some((w, Pending::Opening(open)));
        Ok(())
    }

    fn load(&self, display: Display) -> Job<D> {
        let q = self.app.q;
        let smoke = self.app.smoke;
        let status = self.status.clone();
        let progress = Progress::new();
        progress.title(&format!("Opening {}", D::NAME));
        progress.step("Preparing the scene");
        *status.lock().unwrap() = Status { phase: "Preparing scene", percent: 15 };
        Job::spawn(display, progress, move |display, p| {
            let r = &mut display.renderer;
            prepare(r, q);
            r.set_frame_kind(if smoke { FrameKind::Smoke } else { FrameKind::Live });
            let mut demo = D::load_with_progress(r, q, p)?;
            *status.lock().unwrap() = Status { phase: "Warming shaders", percent: 85 };
            p.step("Warming shaders");
            demo.prewarm(r)?;
            r.device().poll(wgpu::Maintain::Wait);
            r.reset_history();
            Ok(demo)
        })
    }

    fn background_frame(&mut self) -> Result<()> {
        let Live { win, display, mut demo, .. } = self.app.live.take().unwrap();
        let input = self.app.input.clone();
        // Key releases can arrive while the window is in the loading state.
        self.app.input.feed(Event::Cancel)?;
        self.app.input.finish_tick();
        let progress = Progress::new();
        progress.title(D::NAME);
        progress.step("Updating the view");
        let task = Job::spawn(display, progress, move |display, _| {
            demo.frame(&mut display.renderer, &input, None)?;
            Ok(demo)
        });
        self.pending = Some((win, Pending::Loading(task)));
        Ok(())
    }

    fn drive_frame(&mut self, el: &ActiveEventLoop) {
        if !self.app.drive.enabled() || self.pending.is_some() || el.exiting() { return; }
        let Some(live) = &self.app.live else { return; };
        let now = Instant::now();
        if now >= self.next {
            self.next = now + Duration::from_millis(16);
            for input in self.app.drive.poll(&DemoFacts(&live.demo)) {
                match input {
                    crate::host::Event::Window(e) => self.dispatch(el, e),
                    crate::host::Event::Device(e) => self.app.device_event(e),
                }
            }
            if !el.exiting() { self.dispatch(el, WindowEvent::RedrawRequested); }
        }
        if self.pending.is_none() {
            el.set_control_flow(ControlFlow::WaitUntil(self.next));
        }
    }

    fn service(&mut self, el: &ActiveEventLoop) -> Result<()> {
        let Some((window, task)) = &self.pending else {
            return Ok(());
        };
        let status = *self.status.lock().unwrap();
        (self.service)(status)?;
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(10)));
        let job = match task {
            Pending::Opening(open) => {
                if let Some(display) = open.poll(|_| {})? {
                    self.pending = Some((window.clone(), Pending::Loading(self.load(display?))));
                }
                return Ok(());
            }
            Pending::Loading(job) => job,
        };
        if let Some((mut display, result)) = job.poll() {
            let demo = result?;
            if !self.started && self.app.target_fps.is_some() { display.renderer.set_target_fps(self.app.target_fps); }
            let win = window.clone();
            if (win.inner_size().width, win.inner_size().height)
                != (display.config.width, display.config.height)
            {
                display.resize(win.inner_size())?;
            }
            win.set_title(D::NAME);
            win.request_redraw();
            let opening = if self.started || self.app.smoke || self.app.drive.enabled() { None } else {
                Splash::asked(&display.renderer, display.config.format)
            };
            let mut live = Live {
                opening,
                win,
                display,
                demo,
                last: Instant::now(),
            };
            self.pending = None;
            if !self.started && self.app.save.is_some() {
                live.demo.record_input()?;
            }
            if self.app.smoke {
                self.app.input.key(KeyCode::KeyW, true)?;
                self.app.input.click((crate::renderer::DESIGN_SIZE * 0.5).to_array())?;
                for _ in 0..3 {
                    live.last = Instant::now() - Duration::from_millis(17);
                    anyhow::ensure!(live.draw(&mut self.app.input, &mut Drive::default(), false)?, "surface unavailable")
                }
                live.display.renderer.device().poll(wgpu::Maintain::Wait);
                let info = &live.display.renderer.info;
                println!(
                    "{}",
                    serde_json::json!({
                        "sample": D::NAME, "backend": format!("{:?}", info.backend),
                        "adapter": info.name, "driver": info.driver_info, "device_type": format!("{:?}", info.device_type),
                        "presented": 3, "launch_ms": self.start.elapsed().as_secs_f64()*1000.
                    })
                );
                el.exit();
            }
            if self.app.drive.enabled() {
                self.app.drive.allow_window_event(&WindowEvent::Focused(live.win.has_focus()));
                self.app.drive.allow_window_event(&WindowEvent::Resized(live.size()));
            }
            self.started = true;
            self.app.live = Some(live);
            el.set_control_flow(ControlFlow::Wait);
        }
        Ok(())
    }
}
impl<D: Demo + Send + 'static, F: FnMut(Status) -> Result<()>> ApplicationHandler for Boot<D, F> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.pending.is_none() && self.app.live.is_none() {
            if let Err(err) = self.begin(el) {
                self.app.error = Some(err);
                el.exit()
            }
        }
    }
    fn exiting(&mut self, el: &ActiveEventLoop) {
        self.app.exiting(el);
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if !el.exiting() {
            if let Err(err) = self.service(el) {
                self.app.error = Some(err);
                el.exit()
            }
        }
        self.drive_frame(el);
        // On Windows winit can enter the requested wait before it checks
        // the exit flag. A hidden window may receive no further messages.
        if el.exiting() {
            el.set_control_flow(ControlFlow::Poll);
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: winit::event::DeviceId, e: DeviceEvent) {
        self.app.device_event(e);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: winit::event::WindowEvent) {
        let event = WindowEvent::from(event);
        if let WindowEvent::Occluded(hidden) = &event { self.app.occluded = *hidden; }
        if self.app.drive.allow_window_event(&event)
            && !(self.app.drive.enabled() && matches!(event, WindowEvent::RedrawRequested))
        {
            self.dispatch(el, event);
        }
    }
}

impl<D: Demo + Send + 'static, F: FnMut(Status) -> Result<()>> Boot<D, F> {
    fn dispatch(&mut self, el: &ActiveEventLoop, event: WindowEvent) {
        if self.pending.is_some() {
            if matches!(event, WindowEvent::CloseRequested)
                || matches!(&event,WindowEvent::KeyboardInput{event,..} if event.physical_key==PhysicalKey::Code(KeyCode::Escape))
            {
                self.pending = None;
                el.exit()
            }
        } else if matches!(event, WindowEvent::RedrawRequested)
            && self.app.live.as_ref().is_some_and(|l| l.opening.is_none() && l.demo.background_frame(&self.app.input))
        {
            if let Err(error) = self.background_frame() {
                self.app.error = Some(error);
                el.exit();
            }
        } else {
            self.app.window_event(el, event)
        }
    }
}
/// Keep the connection and window events alive while building the scene and warming pipelines.
pub fn run_prepared<D: Demo + Send + 'static>(
    service: impl FnMut(Status) -> Result<()>,
) -> Result<()> {
    run_with::<D>(Options::parse(), service)
}

pub(super) fn launch<D: Demo + Send + 'static>(
    app: App<D>, service: impl FnMut(Status) -> Result<()>,
) -> Result<()> {
    let mut boot = Boot::<D, _> {
        app,
        pending: None,
        service,
        start: Instant::now(),
        status: Default::default(),
        started: false,
        next: Instant::now(),
    };
    EventLoop::new()?.run_app(&mut boot)?;
    boot.app.error.map_or(Ok(()), Err)
}
