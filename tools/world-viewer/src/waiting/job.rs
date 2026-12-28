use super::{Display, Hud, Progress, Result, TICK};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, OnceLock, mpsc},
    thread,
};

/// A single in-flight display attachment. Keep pumping events, but do not
/// acquire, configure or present the surface until poll returns ownership.
pub struct Job<T> {
    ready: mpsc::Receiver<(Display, Result<T>)>,
    // Dropping a job wakes and stops the presenter without joining either
    // worker on the window thread.
    _stop: Stop,
    screen: Arc<OnceLock<(Hud, Progress, Arc<winit::window::Window>)>>,
}

struct Stop(mpsc::Sender<()>);
impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

impl<T: Send + 'static> Job<T> {
    /// Move the display and load data to a worker. Use the renderer and
    /// offscreen targets there. Leave surface acquisition and resizing to
    /// the job until it returns the display.
    pub fn spawn(
        display: Display,
        progress: Progress,
        work: impl FnOnce(&mut Display, &Progress) -> Result<T> + Send + 'static,
    ) -> Self {
        let (stop, rx) = mpsc::channel();
        let finished = Stop(stop.clone());
        // Here, where the window changes hands, a frame its owner fetched and did not draw goes back.
        let surface = display.surface();
        let screen = Arc::new(OnceLock::new());
        let shown = screen.clone();
        let ready = worker(display, move |d| {
            let hud = Hud::get(&d.renderer, d.config.format)?;
            let _ = shown.set((hud.clone(), progress.clone(), d.window.clone()));
            #[cfg(feature = "drive")]
            if progress.0.manual {
                return work(d, &progress);
            }
            let window = d.window.clone();
            let config = d.config.clone();
            let report = progress.clone();
            progress.tick(d)?;
            let outcome = thread::scope(|scope| {
                // Sending on drop also handles a panic.
                let done = finished;
                let presenter = scope.spawn(move || -> Result<()> {
                    loop {
                        // Schedule from the last actual tick, including any
                        // explicit tick in the loading closure.
                        let delay = report.0.last.lock().unwrap()
                            .map_or(TICK, |at| TICK.saturating_sub(at.elapsed()));
                        match rx.recv_timeout(delay) {
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            _ => return Ok(()),
                        }
                        report.present(&hud, &surface, &window, &config)?;
                    }
                });
                let result = work(d, &progress);
                drop(done);
                presenter.join().map_err(|_| anyhow::anyhow!("loading HUD stopped"))??;
                result
            });
            let resize = d.resize(d.window.inner_size());
            outcome.and_then(|value| resize.map(|_| value))
        });
        Self { ready, _stop: Stop(stop), screen }
    }

    /// While the worker owns the display, paint the same loading page into a
    /// private texture. No access to its surface or the scene under construction.
    pub fn picture(&self) -> Option<impl FnOnce() -> Result<image::RgbaImage> + Send + 'static + use<T>> {
        let (hud, progress, window) = self.screen.get()?;
        let size = window.inner_size();
        let snapshot = progress.snapshot();
        let hud = hud.clone();
        Some(move || {
            let texture = hud.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Loading picture"),
                size: wgpu::Extent3d { width: size.width.max(1), height: size.height.max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: hud.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            hud.draw(&texture, &snapshot);
            let image = crate::renderer::read_rgba(&hud.device, &texture, |cmd| { hud.queue.submit([cmd]); })?;
            Ok(crate::renderer::drive_frame::display_pixels(image, hud.format))
        })
    }

    /// Nonblocking, one-shot handoff. An error or unwinding panic in the
    /// closure still returns the display, so the menu can show the error.
    pub fn poll(&self) -> Option<(Display, Result<T>)> {
        self.ready.try_recv().ok()
    }
}

fn worker<D: Send + 'static, T: Send + 'static>(
    mut display: D, work: impl FnOnce(&mut D) -> Result<T> + Send + 'static,
) -> mpsc::Receiver<(D, Result<T>)> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(|| work(&mut display)))
            .unwrap_or_else(|panic| {
                let message = panic.downcast_ref::<String>().map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied())
                    .unwrap_or("unknown panic");
                Err(anyhow::anyhow!("Loading stopped: {message}"))
            });
        let _ = tx.send((display, result));
    });
    rx
}

const _: () = {
    fn send<T: Send>() {}
    let _ = send::<Display>;
    let _ = send::<crate::renderer::Renderer>;
    let _ = send::<crate::landscape::Landscape>;
    let _ = send::<crate::desktop::level::LevelStage>;
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn worker_is_nonblocking_and_returns_ownership_once() {
        let (release, blocked) = mpsc::channel();
        let rx = worker(String::from("display"), move |d| {
            blocked.recv()?;
            d.push('!');
            Ok(42)
        });
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        release.send(()).unwrap();
        let (d, result) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(d, "display!");
        assert_eq!(result.unwrap(), 42);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn errors_and_panics_return_the_display() {
        for panic in [false, true] {
            let rx = worker(7, move |_| -> Result<()> {
                if panic { panic!("terrain failed"); }
                anyhow::bail!("terrain failed")
            });
            let (d, result) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(d, 7);
            assert!(result.unwrap_err().to_string().contains("terrain failed"));
        }
    }
}
