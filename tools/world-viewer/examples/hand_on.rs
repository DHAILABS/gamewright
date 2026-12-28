//! The window changes hands, its size and its pace while a frame is held for the next picture.
//! Ends with an error where a card refuses the next frame or makes it wait, else with "ok".
use anyhow::{Context, Result, bail, ensure};
use std::{sync::Arc, time::{Duration, Instant}};
use winit::{
    application::ApplicationHandler, dpi::PhysicalSize, event::WindowEvent, event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowId},
};
use world_viewer::{renderer::Display, waiting::{Job, Progress}};

const ROUNDS: usize = 3;

#[derive(Default)]
struct Trial {
    window: Option<Arc<Window>>,
    display: Option<Display>,
    job: Option<Job<()>>,
    round: usize,
    result: Option<Result<()>>,
}

/// One picture. False when the screen took none.
fn draw(d: &mut Display) -> Result<bool> {
    let Some(frame) = d.acquire()? else { return Ok(false) };
    d.renderer.present_image(&frame.texture, &image::RgbaImage::from_pixel(64, 64, image::Rgba([90, 110, 160, 255])));
    frame.present();
    Ok(true)
}

/// `count` pictures one after the other, each fetched first as in play. None may wait for its limit.
fn draw_all(d: &mut Display, count: usize, after: &str) -> Result<()> {
    let from = Instant::now();
    let mut drawn = 0;
    for _ in 0..2 * count {
        d.wait_for_screen()?;
        drawn += usize::from(draw(d)?);
        if drawn == count {
            break;
        }
    }
    let each = from.elapsed() / count as u32;
    println!("after {after}: {drawn} pictures, {:.1} ms each", each.as_secs_f64() * 1000.);
    ensure!(drawn == count && each < Duration::from_millis(400), "after {after} the screen does not answer");
    Ok(())
}

impl Trial {
    fn step(&mut self) -> Result<bool> {
        if let Some(job) = &self.job {
            let Some((mut display, loaded)) = job.poll() else { return Ok(false) };
            loaded.context("the loader")?;
            draw_all(&mut display, 10, "a loader")?;
            (self.job, self.display) = (None, Some(display));
            self.round += 1;
        }
        if self.round == ROUNDS {
            return Ok(true);
        }
        let mut d = self.display.take().context("no display")?;
        let size = self.window.as_ref().context("no window")?.inner_size();
        ensure!(d.wait_for_screen()?, "a wait stood already");
        ensure!(!d.wait_for_screen()?, "waited twice for one picture");
        d.resize(size)?;
        draw_all(&mut d, 5, "a new size")?;
        for ahead in [1, 2] {
            d.wait_for_screen()?;
            d.set_pace(true, ahead)?;
            draw_all(&mut d, 5, "another pace")?;
        }
        d.wait_for_screen()?;
        let progress = Progress::new();
        progress.title("Hand on");
        self.job = Some(Job::spawn(d, progress, |_, p| {
            p.step("Loading");
            std::thread::sleep(Duration::from_millis(400));
            Ok(())
        }));
        Ok(false)
    }
}

impl ApplicationHandler for Trial {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let open = || -> Result<_> {
            let window = Arc::new(events.create_window(Window::default_attributes().with_title("Hand on")
                .with_inner_size(PhysicalSize::new(640, 400)))?);
            Ok((window.clone(), pollster::block_on(Display::synced(window))?))
        };
        match open() {
            Ok((window, display)) => (self.window, self.display) = (Some(window), Some(display)),
            Err(e) => {
                self.result = Some(Err(e));
                events.exit();
            }
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.result.is_some() || self.window.is_none() {
            return;
        }
        match self.step() {
            Ok(false) => std::thread::sleep(Duration::from_millis(5)),
            Ok(true) => self.result = Some(Ok(())),
            Err(e) => self.result = Some(Err(e)),
        }
        if self.result.is_some() {
            events.exit();
        }
    }
}

fn main() -> Result<()> {
    let mut trial = Trial::default();
    let events = EventLoop::new()?;
    events.set_control_flow(winit::event_loop::ControlFlow::Poll);
    events.run_app(&mut trial)?;
    match trial.result {
        Some(result) => result?,
        None => bail!("the window was closed"),
    }
    println!("ok");
    Ok(())
}
