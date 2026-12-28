use super::*;
use gw_audio::{Bus, Clip, Output};
use std::{collections::HashSet, sync::Arc, time::Duration};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode as K, PhysicalKey},
    window::{Window, WindowId},
};
use world_viewer::{panel::Panel, renderer::Display};

pub struct Sounds {
    root: PathBuf,
    voices: Vec<Clip>,
    glass: Clip,
    music: Clip,
}
impl Sounds {
    pub fn load(root: &Path, count: usize) -> Result<Self> {
        Ok(Self {
            root: root.to_owned(),
            voices: (0..count)
                .map(|i| Clip::load(root.join(format!("voice{i}.pcm"))))
                .collect::<std::io::Result<_>>()?,
            glass: Clip::load(root.join("glass.pcm"))?,
            music: Clip::load(root.join("lute.pcm"))?,
        })
    }
    pub fn begin(&self, mixer: &mut gw_audio::Mixer) {
        mixer.crossfade(Bus::Music, Some(&self.music), 0.39, Duration::from_secs(1));
    }
    // Seek from the saved simulation tick. Read before locking the live mixer.
    fn resume(&self, game: &Game) -> Result<Option<Clip>> {
        let Some(id) = game.talk.line() else {
            return Ok(None);
        };
        let offset = game.talk.elapsed() as usize * 800 * 4;
        if offset / 4 >= self.voices[id as usize].frames() {
            return Ok(None);
        }
        let mut bytes = fs::read(self.root.join(format!("voice{id}.pcm")))?;
        ensure!(offset < bytes.len(), "incomplete saved voice");
        Ok(Some(Clip::pcm(bytes.split_off(offset))?))
    }
    pub fn update(&self, mixer: &mut gw_audio::Mixer, game: &Game, old: u64, drop: bool) {
        if drop {
            mixer.play(Bus::Effects, &self.glass, 0.7);
        }
        if game.talk.generation != old {
            mixer.stop(Bus::Voice, Duration::from_millis(19));
            if let Some(id) = game.talk.line() {
                mixer.play(Bus::Voice, &self.voices[id as usize], 0.95);
            }
        }
    }
}
struct Live {
    stage: Stage,
    screen: Display,
    win: Arc<Window>,
    held: HashSet<K>,
    pending: Input,
    save: PathBuf,
    test: bool,
    count: usize,
    elapsed: f32,
    clock: Instant,
    caption: String,
    strip: image::RgbaImage,
    output: Option<Output>,
    sounds: Sounds,
}
impl Live {
    fn open(el: &ActiveEventLoop, opts: Options, a: Assets) -> Result<Self> {
        let win = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_visible(!opts.window_test)
                    .with_title("The Copper Hart · Gamewright")
                    .with_inner_size(winit::dpi::PhysicalSize::new(opts.width, opts.height)),
            )?,
        );
        let mut screen = pollster::block_on(Display::synced(win.clone()))?;
        let stage = Stage::load(&mut screen.renderer, &opts, a)?;
        let output = if opts.window_test {
            None
        } else {
            Output::open("Copper Hart").ok()
        };
        let sounds = Sounds::load(&opts.root, stage.assets.lines.len())?;
        if let Some(o) = &output {
            sounds.begin(&mut o.mixer());
        }
        Ok(Self {
            win,
            screen,
            stage,
            held: HashSet::new(),
            pending: Input::default(),
            save: opts.output.join(if opts.window_test {
                "test-save.json"
            } else {
                "save.json"
            }),
            test: opts.window_test,
            count: 0,
            elapsed: STEP,
            clock: Instant::now(),
            caption: String::new(),
            strip: image::RgbaImage::new(0, 0),
            output,
            sounds,
        })
    }
    fn key(&mut self, key: K) -> Result<()> {
        match key {
            K::KeyE => self.pending.talk = true,
            K::KeyG => self.pending.serve = true,
            K::KeyF => self.pending.drop = true,
            K::KeyQ => self.pending.skip = true,
            K::KeyC => self.pending.direct = true,
            K::KeyR => self.pending.chair = true,
            K::KeyO => self.pending.door = true,
            K::Digit1 => self.pending.choice = Some(false),
            K::Digit2 => self.pending.choice = Some(true),
            K::F5 => {
                let tmp = self.save.with_extension("next");
                fs::write(
                    &tmp,
                    serde_json::to_vec(&(&self.stage.game, &self.stage.performers))?,
                )?;
                fs::rename(tmp, &self.save)?;
            }
            K::F9 if self.save.is_file() => {
                self.stage.restore(&fs::read(&self.save)?)?;
                let voice = self.sounds.resume(&self.stage.game)?;
                if let Some(o) = &self.output {
                    let mut mixer = o.mixer();
                    mixer.stop(Bus::Voice, Duration::from_millis(20));
                    if let Some(clip) = voice {
                        mixer.play(Bus::Voice, &clip, 0.95);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn frame(&mut self) -> Result<()> {
        let last = self.clock;
        self.clock = Instant::now();
        self.elapsed += if self.test {
            STEP * 2.
        } else {
            (self.clock - last).as_secs_f32().min(0.12)
        };
        while self.elapsed >= STEP {
            self.elapsed -= STEP;
            let press = |k| if self.held.contains(&k) { 1. } else { 0. };
            let mut key = std::mem::take(&mut self.pending);
            key.forward = press(K::KeyW) - press(K::KeyS);
            key.right = press(K::KeyD) - press(K::KeyA);
            key.turn = (press(K::ArrowLeft) - press(K::ArrowRight)) * STEP * 1.85;
            key.pitch = (press(K::ArrowUp) - press(K::ArrowDown)) * STEP * 1.26;
            let old = self.stage.game.talk.generation;
            self.stage.step(key)?;
            if let Some(o) = &self.output {
                self.sounds
                    .update(&mut o.mixer(), &self.stage.game, old, key.drop);
            }
        }
        if let Some(frame) = self.screen.acquire()? {
            let r = &self.screen.renderer;
            self.stage.render(r, None, None)?;
            let [w, h] = self.stage.size;
            let label = self.stage.game.caption(&self.stage.assets);
            if label != self.caption {
                let mut panel = Panel::<()>::new(
                    image::RgbaImage::from_pixel(w, 42, image::Rgba([16, 14, 16, 255])),
                    [0, 0],
                );
                panel.text(
                    [0, 0, w, 42],
                    &label,
                    (w as f32 / 63.).min(19.),
                    [255, 222, 165, 255],
                    true,
                );
                self.strip = panel.pixels;
                self.caption = label;
            }
            r.frame_strip(&self.strip, h - 42);
            let mut enc = r.device().create_command_encoder(&Default::default());
            r.present_frame(&mut enc, &frame.texture);
            r.queue().submit([enc.finish()]);
            frame.present();
        }
        self.count += 1;
        Ok(())
    }
}
struct App {
    init: Option<(Options, Assets)>,
    live: Option<Live>,
    error: Option<anyhow::Error>,
}
impl App {
    fn dispatch(&mut self, el: &ActiveEventLoop, event: WindowEvent) -> Result<()> {
        let Some(l) = &mut self.live else {
            return Ok(());
        };
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => l.screen.resize(s)?,
            WindowEvent::Focused(false) => {
                l.held.clear();
                l.pending = Input::default();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(k) = event.physical_key {
                    if event.state == ElementState::Pressed && l.held.insert(k) {
                        if k == K::Escape {
                            el.exit();
                        } else {
                            l.key(k)?;
                        }
                    } else if event.state == ElementState::Released {
                        l.held.remove(&k);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if !l.test {
                    l.frame()?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some((opts, a)) = self.init.take() {
            match Live::open(el, opts, a) {
                Ok(l) => self.live = Some(l),
                Err(e) => {
                    self.error = Some(e);
                    el.exit()
                }
            }
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        if let Err(e) = self.dispatch(el, e) {
            self.error = Some(e);
            el.exit()
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Drop GPU resources while the compositor connection is still live.
        if let Some(live) = self.live.take() {
            live.screen.renderer.device().poll(wgpu::Maintain::Wait);
            drop(live);
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(l) = &mut self.live {
            if !l.test {
                l.win.request_redraw();
                return;
            }
            let mut test = || -> Result<()> {
                for k in [
                    K::KeyE,
                    K::KeyC,
                    K::F5,
                    K::KeyF,
                    K::F9,
                    K::KeyQ,
                    K::KeyG,
                    K::KeyR,
                    K::KeyO,
                ] {
                    l.key(k)?;
                    l.frame()?;
                    if k == K::F9 {
                        let voice = l
                            .sounds
                            .resume(&l.stage.game)?
                            .context("missing resumed voice")?;
                        ensure!(
                            voice.frames() + l.stage.game.talk.elapsed() as usize * 800
                                == l.sounds.voices[0].frames(),
                            "voice seek"
                        );
                        ensure!(
                            l.stage.game.talk.line() == Some(0) && l.stage.game.strikes == 0,
                            "restore lost conversation"
                        );
                    }
                }
                ensure!(
                    l.stage.game.opened && l.stage.game.chair && l.stage.game.serving.is_some(),
                    "input routing"
                );
                Ok(())
            };
            self.error = test().err();
            el.exit();
        }
    }
}
pub fn run(opts: Options, a: Assets) -> Result<()> {
    let mut app = App {
        init: Some((opts, a)),
        live: None,
        error: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    if let Some(e) = app.error {
        return Err(e);
    }
    Ok(())
}
