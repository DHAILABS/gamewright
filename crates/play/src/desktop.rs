use crate::{view::*, world::*};
use anyhow::{Context, Result};
use glam::Vec2;
use gw_cases::history::{History, Retention};
use std::{
    collections::HashSet,
    fs,
    num::NonZeroU32,
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{
        KeyCode::{self, *},
        PhysicalKey,
    },
    window::{Window, WindowId},
};

struct Playback {
    past: History<Vec<u8>>,
    files: std::collections::BTreeMap<String, String>,
    paused: bool,
    single: bool,
    backwards: bool,
}
impl Playback {
    fn new(game: &Game) -> Self {
        Self {
            past: History::new(Retention::default()),
            files: game.files.clone(),
            paused: false,
            single: false,
            backwards: false,
        }
    }
    fn remember(&mut self, game: &Game, yaw: f32) -> Result<()> {
        let data = serde_json::to_vec(&(&game.state, yaw))?;
        self.past.push(game.state.tick, data.capacity(), data);
        Ok(())
    }
    fn back(&mut self, game: &mut Game, cam: &mut Camera, count: u64) -> Result<()> {
        let Some(oldest) = self.past.oldest() else {
            return Ok(());
        };
        let tick = game.state.tick.saturating_sub(count).max(oldest);
        let Some(data) = self.past.at(tick) else {
            return Ok(());
        };
        let (state, yaw) = serde_json::from_slice(data)?;
        let before = std::mem::replace(&mut game.state, state);
        if let Err(e) = game.stream(true) {
            game.state = before;
            game.stream(true)?;
            return Err(e);
        }
        cam.yaw = yaw;
        self.past.truncate(tick);
        Ok(())
    }
}
struct App {
    observe: Box<dyn FnMut(&Game)>,
    time: Playback,
    #[cfg(feature = "cinema")]
    voice: Option<gw_audio::Output>,
    game: Game,
    cam: Camera,
    window: Option<Arc<Window>>,
    #[cfg(feature = "cinema")]
    gpu: Option<crate::cinema::Window>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    held: HashSet<KeyCode>,
    action: bool,
    last: Instant,
    watch: Instant,
    carry: f64,
    test: bool,
    frames: usize,
    err: Option<String>,
}
fn err(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("{e}")
}
impl App {
    fn reset(&mut self, save: bool) -> Result<()> {
        let root = self.game.root.clone();
        let next = if save {
            Game::load(
                root.clone(),
                self.game.config.clone(),
                Some(serde_json::from_slice(&fs::read(
                    data(&root).join("save.json"),
                )?)?),
            )?
        } else {
            Game::open(&root)?
        };
        #[cfg(feature = "cinema")]
        if let Some(gpu) = &mut self.gpu {
            gpu.reload(&next)?
        }
        self.time = Playback::new(&next);
        self.carry = 0.;
        self.silence();
        self.game = next;
        #[cfg(feature = "cinema")]
        if let Some(out) = &self.voice {
            self.game.cast.speak(&self.game.state, out)?;
        }
        self.action = false;
        self.held.clear();
        Ok(())
    }
    fn silence(&mut self) {
        #[cfg(feature = "cinema")]
        if let Some(out) = &self.voice {
            *out.mixer() = Default::default();
        }
    }
    fn feedback(&mut self, text: String) {
        eprintln!("{text}");
        self.game.state.message = text;
        self.game.state.until = self.game.state.tick + 180;
    }
    fn key(&mut self, k: KeyCode) -> Result<()> {
        match k {
            KeyE | Space => self.action = true,
            F6 => {
                self.time.paused = !self.time.paused;
                self.carry = 0.;
                self.silence();
            }
            F7 if self.time.paused => self.time.single = true,
            KeyR => self.reset(false)?,
            F5 => {
                let dir = data(&self.game.root);
                fs::create_dir_all(&dir)?;
                let tmp = dir.join("save.tmp");
                fs::write(&tmp, serde_json::to_vec(&self.game.state)?)?;
                fs::rename(tmp, dir.join("save.json"))?;
                self.feedback("Saved".into());
            }
            F9 => self.reset(true)?,
            _ => {}
        }
        Ok(())
    }
    fn render(&mut self) -> Result<()> {
        let now = Instant::now();
        #[cfg(feature = "cinema")]
        if !self.test
            && let Some(gpu) = &mut self.gpu
            && gpu.opening()?
        {
            self.last = now;
            return Ok(());
        }
        let check = now.duration_since(self.watch).as_secs_f32() > 0.5;
        if check {
            self.watch = now;
        }
        let mut refresh = || -> Result<()> {
            #[cfg(feature = "cinema")]
            if let Some(gpu) = &mut self.gpu {
                return gpu.watch(&mut self.game, check);
            }
            if check {
                self.game.refresh()?;
            }
            Ok(())
        };
        if let Err(e) = refresh() {
            self.feedback(format!("Edit rejected: {e:#}"));
        }
        self.carry += (now - self.last).as_secs_f64().min(0.15) * 60.;
        self.last = now;
        if self.game.files != self.time.files {
            self.time = Playback::new(&self.game);
            self.silence();
        }
        let back = self.held.contains(&Backspace);
        if back {
            self.action = false;
            if !self.time.backwards {
                self.silence();
            }
            let count = self.carry.floor();
            self.carry -= count;
            if count >= 1. {
                self.time
                    .back(&mut self.game, &mut self.cam, count as u64 * 2)?;
                #[cfg(feature = "cinema")]
                if let Some(gpu) = &mut self.gpu {
                    gpu.seek();
                }
            }
        } else if self.time.paused {
            self.carry = if self.time.single { 1. } else { 0. };
        }
        self.time.backwards = back;
        self.time.single = false;
        let axis =
            |a, b| self.held.contains(&a) as i32 as f32 - self.held.contains(&b) as i32 as f32;
        let stick = Vec2::new(axis(KeyD, KeyA), axis(KeyS, KeyW)).normalize_or_zero();
        let stick = if self.held.contains(&ShiftLeft) || self.held.contains(&ShiftRight) {
            stick * (1.12 / self.game.config.speed as f32).min(1.)
        } else {
            stick
        };
        while self.carry >= 1. {
            if self.game.state.hp > 0 {
                self.time.remember(&self.game, self.cam.yaw)?;
                self.cam.yaw += axis(KeyQ, KeyZ) * 0.027;
                self.game.step(stick, std::mem::take(&mut self.action))?;
                #[cfg(feature = "cinema")]
                if let Some(out) = &self.voice
                    && self
                        .game
                        .state
                        .speaking
                        .as_ref()
                        .is_some_and(|(_, t)| *t == self.game.state.tick)
                {
                    self.game.cast.speak(&self.game.state, out)?;
                }
            }
            self.carry -= 1.;
        }
        (self.observe)(&self.game);
        let size = self.window.as_ref().context("no window")?.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        #[cfg(feature = "cinema")]
        if let Some(gpu) = &mut self.gpu {
            self.frames += gpu.present(&self.game, self.cam.yaw)? as usize;
            return Ok(());
        }
        let img = draw(&self.game, self.cam)?;
        let surface = self.surface.as_mut().context("no surface")?;
        surface.resize(w, h).map_err(err)?;
        let mut buf = surface.buffer_mut().map_err(err)?;
        let (w, h) = (w.get() as usize, h.get() as usize);
        for (y, row) in buf.chunks_mut(w).enumerate() {
            for (x, p) in row.iter_mut().enumerate() {
                *p = img.pixels[(y * H / h) * W + x * W / w];
            }
        }
        buf.present().map_err(err)?;
        self.frames += 1;
        Ok(())
    }
    fn software(&mut self, w: Arc<Window>) -> Result<()> {
        let ctx = softbuffer::Context::new(w.clone()).map_err(err)?;
        self.surface = Some(softbuffer::Surface::new(&ctx, w).map_err(err)?);
        Ok(())
    }
    fn setup(&mut self, el: &ActiveEventLoop) -> Result<()> {
        let w = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_title(&self.game.config.title)
                    .with_visible(!self.test)
                    .with_inner_size(winit::dpi::LogicalSize::new(960., 540.)),
            )?,
        );
        #[cfg(feature = "cinema")]
        if crate::cinema::enabled(&self.game) {
            self.gpu = Some(crate::cinema::Window::new(w.clone(), &self.game)?);
        } else {
            self.software(w.clone())?;
        }
        #[cfg(not(feature = "cinema"))]
        self.software(w.clone())?;
        self.window = Some(w);
        if self.test {
            // A real presentation on each side of a cut, also exercising
            // camera, dialogue, scenery bindings and the defeated state.
            let start = serde_json::to_vec(&self.game.state)?;
            let yaw = self.cam.yaw;
            self.time.paused = true;
            self.time.single = true;
            self.held.insert(KeyQ);
            self.render()?;
            self.game.state.hp = 0;
            self.held.insert(Backspace);
            self.carry = 1.;
            self.render()?;
            anyhow::ensure!(
                start == serde_json::to_vec(&self.game.state)? && yaw == self.cam.yaw,
                "world playback diverged"
            );
            el.exit();
        }
        Ok(())
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Err(e) = self.setup(el) {
            self.err = Some(e.to_string());
            el.exit();
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Drain and release graphics objects before winit tears down the
        // Wayland/X11 connection backing this surface.
        #[cfg(feature = "cinema")]
        if let Some(gpu) = self.gpu.take() {
            gpu.drain();
        }
        self.surface.take();
        self.window.take();
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            let next = self.last + Duration::from_millis(16);
            if Instant::now() >= next {
                w.request_redraw();
            }
            el.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(next));
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        #[cfg(feature = "cinema")]
        if match &event {
            WindowEvent::KeyboardInput { event, .. } => event.state.is_pressed(),
            WindowEvent::MouseInput { state, .. } => state.is_pressed(),
            _ => false,
        } && let Some(gpu) = &mut self.gpu
            && gpu.skip()
        {
            self.last = Instant::now();
            return;
        }
        match event {
            #[cfg(feature = "cinema")]
            WindowEvent::Resized(size) => {
                if let Some(gpu) = &mut self.gpu
                    && let Err(e) = gpu.resize(size)
                {
                    self.err = Some(e.to_string());
                    el.exit()
                }
            }
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Focused(false) => {
                self.held.clear();
                self.action = false;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(k) = event.physical_key {
                    if event.state == ElementState::Pressed {
                        if k == Escape {
                            el.exit();
                        }
                        if self.held.insert(k)
                            && let Err(e) = self.key(k)
                        {
                            self.feedback(format!("{e:#}"));
                        }
                    } else {
                        self.held.remove(&k);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if !self.test
                    && let Err(e) = self.render()
                {
                    self.err = Some(format!("{e:#}"));
                    el.exit();
                }
            }
            _ => {}
        }
    }
}
pub fn run(game: Game, test: bool) -> Result<()> {
    observed(game, test, |_| {})
}

pub(crate) fn observed(game: Game, test: bool, observe: impl FnMut(&Game) + 'static) -> Result<()> {
    let mut app = App {
        observe: Box::new(observe),
        #[cfg(feature = "cinema")]
        voice: if !test && !game.cast.speech.is_empty() {
            gw_audio::Output::open("Gamewright dialogue").ok()
        } else {
            None
        },
        time: Playback::new(&game),
        game,
        window: None,
        #[cfg(feature = "cinema")]
        gpu: None,
        surface: None,
        held: HashSet::new(),
        action: false,
        last: Instant::now(),
        watch: Instant::now(),
        carry: 0.,
        test,
        frames: 0,
        err: None,
        cam: Default::default(),
    };
    EventLoop::new()?.run_app(&mut app)?;
    if let Some(e) = app.err {
        anyhow::bail!(e)
    }
    if test {
        println!("{}", serde_json::json!({"presented":app.frames}));
    }
    Ok(())
}
